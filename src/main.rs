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

    let config_store = config::ConfigStore::new()?;

    // Steps 2-3: Server selection + auth in a retry loop
    let (server, mut askpass) = loop {
        // Step 2: Server selection
        let server = ui::select_server(&config_store)?;
        println!("Selected server: {}", style(server.display_string()).cyan());

        // Step 3a: Collect password
        let password = ui::prompt_password()?;
        let askpass = AskpassHelper::new(&password)?;

        // Step 3c: Test connection
        match ssh::test_connection(&server, &askpass) {
            Ok(()) => break (server, askpass),
            Err(e) => {
                eprintln!("{}", style(format!("{:#}", e)).red());
                println!("Returning to server selection...");
                println!();
                continue;
            }
        }
    };

    // Enable SSH connection multiplexing (single connection reused for all commands)
    askpass.enable_multiplexing(&server);

    // Register Ctrl+C handler to clean up askpass + control socket
    let askpass_path = askpass.path.clone();
    let control_path = askpass.control_path().cloned();
    let cleanup_done = Arc::new(Mutex::new(false));
    let cleanup_done_clone = cleanup_done.clone();
    ctrlc::set_handler(move || {
        let mut done = cleanup_done_clone.lock().unwrap();
        if !*done {
            let _ = std::fs::remove_file(&askpass_path);
            if let Some(ref cp) = control_path {
                let _ = std::fs::remove_file(cp);
            }
            *done = true;
        }
        std::process::exit(130);
    })?;

    // Step 4: Check remote yazi
    checks::check_remote_yazi(&server, &askpass)?;

    // Steps 5-8: Dashboard → Preview → Execute loop
    let (direction, method, is_single_file) = loop {
        // Step 5-6: File selection + direction via dashboard
        let dir = match ui::run_dashboard(&server, &askpass)? {
            Some(d) => d,
            None => {
                println!("Cancelled.");
                return Ok(());
            }
        };

        // Compute transfer method and command before showing preview
        let single = match &dir {
            transfer::TransferDirection::Upload { local_paths, .. } => {
                transfer::router::is_single_local_file(local_paths)
            }
            transfer::TransferDirection::Download { remote_paths, .. } => {
                if remote_paths.len() == 1 {
                    let runner = ssh::SshRunner::new(&server, &askpass);
                    let cmd = format!(
                        "test -f {} && echo FILE || echo DIR",
                        utils::shell_escape_remote(&remote_paths[0])
                    );
                    runner.run(&cmd, false, true)
                        .map(|o| o.stdout.trim() == "FILE")
                        .unwrap_or(false)
                } else {
                    false
                }
            }
        };

        let src_paths = match &dir {
            transfer::TransferDirection::Upload { local_paths, .. } => local_paths,
            transfer::TransferDirection::Download { remote_paths, .. } => remote_paths,
        };
        let meth = transfer::router::pick_method(src_paths, single);
        let cmd_display =
            transfer::executor::build_command_display(&dir, &meth, &server);

        // Step 7: Transfer preview with Enter/Esc
        match ui::show_preview(&dir, &server, &askpass, &meth.to_string(), &cmd_display)? {
            ui::PreviewAction::Confirm => break (dir, meth, single),
            ui::PreviewAction::Cancel => continue,
        }
    };

    // Step 8: Execute transfer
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

    let mut done = cleanup_done.lock().unwrap();
    *done = true;

    Ok(())
}
