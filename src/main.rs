mod config;
mod checks;
mod ssh;
mod selection;
mod transfer;
mod ui;
mod utils;

use anyhow::Result;
use console::style;
use std::sync::{Arc, Mutex};

use ssh::AskpassHelper;

fn main() {
    // Print banner
    println!(
        "{}",
        style("husync v0.1.0 \u{2014} File transfer helper").bold()
    );
    println!();

    if let Err(e) = run() {
        eprintln!("{} {:#}", style("Error:").red().bold(), e);
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    // Windows: check PowerShell
    #[cfg(windows)]
    {
        if std::env::var("PSModulePath").is_err() {
            eprintln!("husync requires PowerShell on Windows.");
            eprintln!();
            eprintln!("Please open PowerShell and run 'husync' again.");
            eprintln!("  - Search \"PowerShell\" in the Start menu, or");
            eprintln!("  - Run 'pwsh' from your current terminal.");
            std::process::exit(1);
        }
    }

    // Step 1: Check local yazi
    checks::check_local_yazi()?;

    // Step 2: Server selection
    let config_store = config::ConfigStore::new()?;
    let server = ui::select_server(&config_store)?;
    println!("Selected server: {}", style(server.display_string()).cyan());

    // Step 3a: Collect password & create askpass helper
    let password = ui::prompt_password()?;
    let askpass = AskpassHelper::new(&password)?;

    // Register Ctrl+C handler to clean up askpass file
    let askpass_path = askpass.path.clone();
    let cleanup_done = Arc::new(Mutex::new(false));
    let cleanup_done_clone = cleanup_done.clone();
    ctrlc::set_handler(move || {
        let mut done = cleanup_done_clone.lock().unwrap();
        if !*done {
            let _ = std::fs::remove_file(&askpass_path);
            *done = true;
        }
        std::process::exit(130);
    })?;

    // Step 3c: Test connection
    ssh::test_connection(&server, &askpass)?;

    // Step 4: Check remote yazi
    checks::check_remote_yazi(&server, &askpass)?;

    // Step 5 & 6: File selection and direction determination (loop if needed)
    let direction = loop {
        // Step 5a: Local selection
        println!();
        println!("{}", style("--- Local File Selection ---").bold());
        let local_paths = selection::select_local_files()?;
        println!(
            "Selected {} local item(s).",
            style(local_paths.len()).cyan()
        );

        // Step 5b: Remote selection
        println!();
        println!("{}", style("--- Remote File Selection ---").bold());
        let remote_paths = selection::select_remote_files(&server, &askpass)?;
        println!(
            "Selected {} remote item(s).",
            style(remote_paths.len()).cyan()
        );

        // Step 6: Determine direction
        match transfer::determine_direction(&local_paths, &remote_paths, &server, &askpass)? {
            Some(dir) => break dir,
            None => {
                println!("Let's re-select files...");
                continue;
            }
        }
    };

    // Step 7: Transfer preview
    ui::show_preview(&direction, &server);

    let proceed = dialoguer::Confirm::new()
        .with_prompt("Proceed with transfer?")
        .default(true)
        .interact()
        .unwrap_or(false);

    if !proceed {
        println!("Transfer cancelled.");
        return Ok(());
    }

    // Step 8: Determine transfer method and execute
    let is_single_file = match &direction {
        transfer::TransferDirection::Upload { local_paths, .. } => {
            transfer::router::is_single_local_file(local_paths)
        }
        transfer::TransferDirection::Download { remote_paths, .. } => {
            // For remote, check via SSH
            if remote_paths.len() == 1 {
                let runner = ssh::SshRunner::new(&server, &askpass);
                let cmd = format!(
                    "test -f {} && echo FILE || echo DIR",
                    utils::shell_escape_remote(&remote_paths[0])
                );
                let output = runner.run(&cmd, false, true)?;
                output.stdout.trim() == "FILE"
            } else {
                false
            }
        }
    };

    let src_paths = match &direction {
        transfer::TransferDirection::Upload { local_paths, .. } => local_paths,
        transfer::TransferDirection::Download { remote_paths, .. } => remote_paths,
    };

    let method = transfer::router::pick_method(src_paths, is_single_file);

    // Show command preview
    let cmd_display =
        transfer::executor::build_command_display(&direction, &method, &server);
    println!();
    println!("Transfer method: {}", style(&method).cyan());
    println!("Command to execute:");
    println!("  {}", style(&cmd_display).dim());
    println!();

    let execute = dialoguer::Confirm::new()
        .with_prompt("Execute?")
        .default(true)
        .interact()
        .unwrap_or(false);

    if !execute {
        println!("Transfer cancelled.");
        return Ok(());
    }

    // Execute
    transfer::execute_transfer(&direction, &method, &server, &askpass)?;

    // Step 9: Verify
    println!();
    transfer::verify_transfer(&direction, &server, &askpass, is_single_file)?;

    // Step 10: Summary
    println!();
    let (from_str, to_str, file_info) = match &direction {
        transfer::TransferDirection::Upload {
            local_paths,
            remote_dest,
        } => (
            format!("{} (local)", &local_paths[0]),
            format!("{} ({})", remote_dest, server.display_string()),
            local_paths.len(),
        ),
        transfer::TransferDirection::Download {
            remote_paths,
            local_dest,
        } => (
            format!("{} ({})", &remote_paths[0], server.display_string()),
            format!("{} (local)", local_dest),
            remote_paths.len(),
        ),
    };

    println!("{}", style("\u{2713} Transfer complete!").green().bold());
    println!("  From:   {}", from_str);
    println!("  To:     {}", to_str);
    println!("  Method: {}", method);
    println!("  Items:  {}", file_info);

    // Cleanup is handled by Drop on askpass
    let mut done = cleanup_done.lock().unwrap();
    *done = true;

    Ok(())
}
