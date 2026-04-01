# Claude Code Prompt: hu-sync-helper (husync)

## Project Overview

Build a cross-platform CLI tool called **hu-sync-helper** (binary name: `husync`) in **Rust**. It provides a convenient, guided workflow for transferring files between a local machine and a remote server over SSH. It leverages [yazi](https://github.com/sxyazi/yazi) (a terminal file manager) for interactive file/folder selection on both ends, then constructs and executes the appropriate transfer command (`scp`, `rsync`, or `tar | ssh`).

The tool is **English-only**. It runs in the terminal and emphasizes **user guidance and interactive experience**. It must work on **Windows, Linux, and macOS**.

---

## Architecture & Module Design

Organize the project with clear module separation:

```
husync/
├── Cargo.toml
├── src/
│   ├── main.rs              # Entry point, orchestrates the workflow
│   ├── config/
│   │   ├── mod.rs
│   │   └── storage.rs       # Server history: load/save/add/list
│   ├── checks/
│   │   ├── mod.rs
│   │   └── yazi.rs          # Check yazi installation (local & remote)
│   ├── ssh/
│   │   ├── mod.rs
│   │   └── connection.rs    # SSH connection handling (invoke system ssh)
│   ├── selection/
│   │   ├── mod.rs
│   │   ├── local.rs         # Local yazi file selection
│   │   └── remote.rs        # Remote yazi file selection (over SSH)
│   ├── transfer/
│   │   ├── mod.rs
│   │   ├── direction.rs     # Analyze & determine transfer direction
│   │   ├── router.rs        # Pick transfer method (scp/rsync/tar+ssh)
│   │   ├── executor.rs      # Execute the transfer command with live output
│   │   └── verify.rs        # Post-transfer verification
│   └── ui/
│       ├── mod.rs
│       ├── prompts.rs       # Interactive prompts (server selection, confirmations)
│       └── preview.rs       # Transfer preview display (src/dst visualization)
```

### Recommended Crates

- **`dialoguer`** — interactive prompts (Select, Input, Password, Confirm)
- **`console`** — terminal colors, styles, terminal size
- **`dirs`** — cross-platform config directory resolution
- **`serde` + `serde_json`** — config serialization
- **`which`** — check if a binary exists in PATH
- **`std::process::Command`** — execute system commands (ssh, scp, rsync, tar)

---

## Detailed Workflow & Requirements

### Step 1: Check Local Yazi Installation

On startup, check if `yazi` is available in the system PATH.

- **If found:** proceed to Step 2.
- **If not found:** print a friendly message with installation instructions for all platforms, then exit with a non-zero code.

```
husync requires 'yazi' to be installed.

Install yazi:
  macOS:      brew install yazi
  Linux:
    apt:      sudo apt install yazi
    dnf:      sudo dnf install yazi
    pacman:   sudo pacman -S yazi
  Windows:    scoop install yazi  OR  winget install yazi

  [GREEN] If you're on Ubuntu, just run: sudo apt install yazi [/GREEN]

  For more options, see: https://yazi-rs.github.io/docs/installation

After installing, run 'husync' again.
```

> **Implementation note:** The green-highlighted Ubuntu hint line should be printed using the `console` crate's green color styling (e.g., `style("...").green()`). The `[GREEN]...[/GREEN]` markers above are placeholders indicating color — do not print them literally.

### Step 2: Server Selection

Load the saved server list from the config file. Display a menu:

```
Recent servers:
  1. user@192.168.1.100:22
  2. deploy@myserver.com:2222

  +  Add a new server

Select a server [1-2, +]:
```

- If the list is empty, go directly to "Add new server."
- **Add new server flow:**
  1. Prompt: `Server address (hostname or IP):`
  2. Prompt: `SSH port [22]:` (default 22)
  3. Prompt: `Username:`
  4. Save `{username, host, port}` to config. **Do NOT save passwords.**

### Step 3: SSH Connection

> **Design principle:** We do NOT use an SSH library. We invoke the system `ssh` binary directly. This keeps Host Key Checking, agent forwarding, and interactive prompts working naturally.

#### 3a: Collect password & create askpass helper

Prompt the user for the password (using `dialoguer::Password`, hidden input). The user enters the password **exactly once** for the entire session. Immediately after collecting it, create the askpass helper:

**Linux / macOS:**
Create a temp file at `<temp_dir>/husync_askpass_<random>.sh`:
```sh
#!/bin/sh
echo '<password>'
```
- `chmod 0700` the file (owner-only, no group/world access).
- The `<random>` suffix (e.g., PID or UUID) prevents collisions if multiple husync instances run.

**Windows:**
Windows OpenSSH does **not** support shell scripts as `SSH_ASKPASS`. Instead, create a **small executable wrapper**. The recommended approach:
1. Create a temp file at `<temp_dir>\husync_askpass_<random>.exe` by writing a minimal PE binary that prints the password to stdout. **Alternatively**, use a simpler approach: create a PowerShell script `husync_askpass_<random>.ps1` with content `Write-Host '<password>'`, then set `SSH_ASKPASS` to `powershell -ExecutionPolicy Bypass -File <path_to_ps1>`. 
2. **Fallback if SSH_ASKPASS doesn't work on Windows**: If the Windows OpenSSH build does not honor `SSH_ASKPASS` at all (some older builds don't), fall back to using `sshpass` if available, or pipe the password via stdin where possible. As a last resort, prompt the user again with a message: *"Windows SSH requires re-entering the password for this operation."*

> **Implementation note for Windows:** Test the SSH_ASKPASS mechanism during the initial connection. If it fails but the password is correct (verified by a stdin-based fallback), set an internal flag `askpass_supported = false` and use stdin piping for all subsequent commands on that session.

#### 3b: Environment variables for SSH_ASKPASS

For commands that use the askpass helper, set these env vars on the `Command`:

| Env Var | Value | Notes |
|---|---|---|
| `SSH_ASKPASS` | Path to the askpass script/exe | Full absolute path |
| `SSH_ASKPASS_REQUIRE` | `force` | **Critical:** tells OpenSSH 8.4+ to use ASKPASS even with a TTY present |
| `DISPLAY` | `:0` | Needed on some Linux systems to trigger ASKPASS; harmless elsewhere |

On Windows, if using the PowerShell approach, set `SSH_ASKPASS` to the full command string: `powershell -ExecutionPolicy Bypass -File C:\Users\...\husync_askpass_xxx.ps1`.

#### 3c: Initial connection test

Run the first SSH command to verify credentials and handle Host Key Checking:

```
ssh -o StrictHostKeyChecking=ask -p <port> <user>@<host> echo "husync-connected"
```

**For this first command specifically**, handle it in two phases:

1. **Phase 1 — Host Key Checking:** Run with `inherit` on stdin/stdout/stderr and WITHOUT SSH_ASKPASS, so the user can see and respond to the host key prompt interactively. If this is a known host (no prompt appears), it will proceed to ask for the password — at which point it will fail or hang. To handle this cleanly:
   - First, run `ssh -o BatchMode=yes -o StrictHostKeyChecking=ask -p <port> <user>@<host> echo "husync-hostcheck"` with inherited stdio. This will either:
     - Succeed (host already known, key-based auth works) → great, proceed.
     - Show a host key prompt → user accepts/rejects → command completes.
     - Fail with "Permission denied" → host key is fine, but auth failed (expected without password).
   
2. **Phase 2 — Authenticated connection:** Now run with SSH_ASKPASS env vars set:
   ```
   ssh -p <port> <user>@<host> echo "husync-connected"
   ```
   With `SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force`, this should authenticate using the password from the helper script without any interactive prompt.

If the output does not contain `husync-connected`, print an error and exit.

#### 3d: SSH command helper function

Create a reusable helper in the `ssh` module that wraps all SSH command invocations:

```rust
/// Execute an SSH command with the askpass environment configured.
/// `interactive_tty`: if true, allocates a TTY (-t) and inherits stdio
///                    (used for remote yazi). ASKPASS is still set.
/// `capture_output`: if true, captures stdout/stderr instead of inheriting.
fn ssh_command(
    server: &ServerConfig,
    remote_cmd: &str,
    interactive_tty: bool,
    capture_output: bool,
    askpass: &AskpassHelper,
) -> Result<CommandOutput>
```

This helper must:
- Always set `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE`, and `DISPLAY` env vars (from the `AskpassHelper` struct).
- Add `-t` flag when `interactive_tty` is true.
- Add `-p <port>` always.
- On Windows, apply the Windows-specific fallback if `askpass_supported == false`.

**All SSH invocations in the entire program (Steps 4, 5b, 6, 8, 9) MUST go through this helper.** This ensures consistent password handling across all platforms.

#### 3e: Cleanup

On program exit (including Ctrl+C / SIGINT), **always delete the askpass temp file**. 

- Use `ctrlc` crate or `std::panic::set_hook` + `Drop` trait on a cleanup struct to ensure this runs.
- On Unix, also register a `SIGTERM` handler.
- The askpass helper path should be stored in a global or passed through the app context so the cleanup handler can find it.

> **Security note:** The askpass script contains the password in plaintext on disk temporarily. This is acceptable for the session lifetime since `sshpass` does the same thing. The file is created with restrictive permissions (0700 on Unix) and deleted on exit.

### Step 4: Check Remote Yazi Installation

Once connected, check if yazi exists on the remote server. **Use the `ssh_command` helper from Step 3d** (with `interactive_tty: false`, `capture_output: true`):

```
ssh -p <port> <user>@<host> "which yazi"
```

- **If found:** proceed.
- **If not found:** print installation instructions (same as Step 1 but framed for the server), then exit.

### Step 5: File Selection with Yazi

#### 5a: Local Selection

Run yazi locally with `--chooser-file`:

```
yazi --chooser-file /tmp/husync_local_choice
```

After yazi exits, read the chooser file to get the list of selected paths (one per line). If the file is empty or missing, the user cancelled — ask if they want to retry or exit.

#### 5b: Remote Selection

**Use the `ssh_command` helper from Step 3d** with `interactive_tty: true` (for yazi's TUI) and `capture_output: false` (inherit stdio). The SSH_ASKPASS env vars are still set, so the password is provided automatically even though we're allocating a TTY:

```
ssh -t -p <port> <user>@<host> "yazi --chooser-file /tmp/husync_remote_choice"
```

The `-t` flag forces a pseudo-TTY so yazi's TUI renders locally. `SSH_ASKPASS_REQUIRE=force` ensures the password is supplied via ASKPASS even with the TTY — the user does NOT need to type the password again.

After yazi exits, retrieve the selection (**again via `ssh_command` helper**, `capture_output: true`):

```
ssh -p <port> <user>@<host> "cat /tmp/husync_remote_choice"
```

Parse the output the same way as local.

### Step 6: Determine Transfer Direction

Analyze what was selected on each side:

Define:
- **"has files"** = the selection contains at least one file (not a directory), or contains multiple items.
- **"single folder"** = the selection is exactly one item and it is a directory.

**Rules:**

| Local Selection | Remote Selection | Action |
|---|---|---|
| has files | single folder | Auto: Local → Remote. Show message: *"Auto-detected: local files will be sent to the remote folder. Re-select? [y/N]"* |
| single folder | has files | Auto: Remote → Local. Show message: *"Auto-detected: remote files will be downloaded to the local folder. Re-select? [y/N]"* |
| single folder | single folder | Ask user to choose direction manually. |
| has files | has files | Error: *"Both sides have files selected but neither is a single destination folder. Please re-select."* → Go back to Step 5. |

To determine if a remote path is a file or directory (**use the `ssh_command` helper from Step 3d**, `capture_output: true`):

```
ssh -p <port> <user>@<host> "test -d '<path>' && echo DIR || echo FILE"
```

For local paths, use Rust's `std::fs::metadata`.

### Step 7: Transfer Preview

Display a visual preview of what will happen. Use `console` crate for colors.

**Layout concept (side by side):**

```
╔══════════════════════════════════════════════════════════════╗
║                    Transfer Preview                          ║
╠════════════════════════════╦═════════════════════════════════╣
║  SOURCE (Local)            ║  DESTINATION (Remote)           ║
║                            ║                                 ║
║  ~/projects/myapp/         ║  /home/deploy/releases/         ║
║    src/                    ║    src/              [NEW]       ║
║      main.rs  ──────────►  ║      main.rs         [NEW]      ║
║      lib.rs   ──────────►  ║      lib.rs          [NEW]      ║
║    config.toml ─────────►  ║    config.toml       [NEW]      ║
║                            ║                                 ║
╚════════════════════════════╩═════════════════════════════════╝
```

- Show the destination folder and the files that will appear in it.
- Mark new files in **green** with `[NEW]` tag.
- Show the arrow `──────────►` or `◄──────────` depending on direction.
- Only show files and up to **2 levels of parent directories** for readability.
- If the terminal is too narrow for side-by-side, fall back to a vertical layout (src block on top, dst block below).

After the preview, prompt:

```
Proceed with transfer? [Y/n]:
```

### Step 8: Execute Transfer

#### Route the transfer method:

| Condition | Platform | Method |
|---|---|---|
| Single file | All | `scp` |
| Directory or multiple files | Linux/macOS (rsync available) | `rsync` |
| Directory or multiple files | Windows (no rsync) | `tar \| ssh` |

**Check for rsync availability** at runtime using `which`. If on Linux/macOS but rsync is missing, fall back to `tar | ssh`.

#### Command construction:

**scp (single file):**
```
scp -P <port> <src_path> <user>@<host>:<dst_path>
# or reverse for download
scp -P <port> <user>@<host>:<src_path> <dst_path>
```

**rsync (directory/multiple files):**
```
rsync -avz --progress -e "ssh -p <port>" <src_path> <user>@<host>:<dst_path>
# or reverse for download
rsync -avz --progress -e "ssh -p <port>" <user>@<host>:<src_path> <dst_path>
```

**tar | ssh (directory/multiple files, Windows fallback):**

On **Linux/macOS**, use `Command` with `sh -c` to run the pipeline:
```
sh -c 'tar cf - -C <src_parent> <src_name> | ssh -p <port> <user>@<host> "tar xf - -C <dst_path>"'
```

On **Windows**, `std::process::Command` does not natively support the pipe operator `|`. Always wrap the entire pipeline in a `powershell -Command "..."` invocation:
```
powershell -Command "tar cf - -C <src_parent> <src_name> | ssh -p <port> <user>@<host> 'tar xf - -C <dst_path>'"
```

> **Implementation note:** Create a helper function (e.g., `run_piped_command(cmd_string: &str)`) in the transfer module that detects the OS and wraps the command in `sh -c` or `powershell -Command` accordingly. All pipe-based commands (tar|ssh upload AND download) MUST go through this helper.

Upload:
```
tar cf - -C <src_parent> <src_name> | ssh -p <port> <user>@<host> "tar xf - -C <dst_path>"
```

Download:
```
ssh -p <port> <user>@<host> "tar cf - -C <src_parent> <src_name>" | tar xf - -C <dst_path>
```

#### Display before execution:

```
Transfer method: rsync
Command to execute:
  rsync -avz --progress -e "ssh -p 22" ./myapp/ user@server:/home/deploy/releases/

Execute? [Y/n]:
```

#### During execution:

- **All `scp`, `rsync`, and `ssh` (for tar pipe) commands MUST have the SSH_ASKPASS env vars set** (from the `AskpassHelper`). For `scp` and `rsync`, set `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE=force`, and `DISPLAY=:0` on the `Command` directly. For `rsync`, also propagate these vars into the `-e` ssh sub-command via env inheritance.
- Use `Command::new(...).stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit())` to show live output from `scp`/`rsync`/`tar` so the user sees real-time progress.
- On Windows, if `askpass_supported == false` (detected in Step 3c), the transfer executor must handle password piping via stdin or prompt the user once more.

### Step 9: Post-Transfer Verification

After the transfer completes successfully (exit code 0):

**For single files:**
- Compare file size: local `fs::metadata` vs remote (via `ssh_command` helper): `stat -c %s <path>` (Linux) or `stat -f %z <path>` (macOS remote). Detect remote OS via `uname`.
- Print: `✓ Verification passed: file size matches (1,234,567 bytes)`

**For directories/multiple files:**
- Compare file count and total size on both sides.
- Remote (via `ssh_command` helper): `find <path> -type f | wc -l` and `du -sb <path>` (or platform-appropriate equivalent).
- Local: walk directory with Rust `std::fs`.
- Print: `✓ Verification passed: 42 files, 12.3 MB total`

**On mismatch:** print a warning in **yellow**:
```
⚠ Verification warning: size mismatch.
  Source: 42 files, 12,345,678 bytes
  Dest:   42 files, 12,345,000 bytes
  This may indicate an incomplete transfer. Please check manually.
```

### Step 10: Exit

Print a summary and exit:

```
✓ Transfer complete!
  From: ~/projects/myapp/ (local)
  To:   /home/deploy/releases/ (user@server)
  Method: rsync
  Files: 42, Size: 12.3 MB
```

---

## Config File

**Location** (use `dirs` crate for cross-platform resolution):
- Linux: `~/.config/husync/servers.json`
- macOS: `~/Library/Application Support/husync/servers.json`
- Windows: `%APPDATA%\husync\servers.json`

**Schema:**
```json
{
  "servers": [
    {
      "username": "deploy",
      "host": "myserver.com",
      "port": 2222,
      "last_used": "2025-06-15T10:30:00Z"
    }
  ]
}
```

Sort by `last_used` descending when displaying.

---

## Cross-Platform Considerations

### Windows: PowerShell Only

**husync only supports PowerShell on Windows.** On startup (Windows only), detect the parent shell. If the user is NOT running PowerShell (e.g., they launched from `cmd.exe`, Git Bash, or MSYS2), print a message and exit:

```
husync requires PowerShell on Windows.

Please open PowerShell and run 'husync' again.
  - Search "PowerShell" in the Start menu, or
  - Run 'pwsh' from your current terminal.
```

Detection: check the `PSModulePath` environment variable (present in PowerShell) or inspect the parent process name. Keep it simple — if `PSModulePath` is set, assume PowerShell.

### Remote Path Escaping (CRITICAL)

Paths obtained from yazi may contain spaces, parentheses, quotes, or other special characters. Since we build SSH commands as strings passed to `std::process::Command`, **remote paths must be properly escaped to survive two layers of shell interpretation** (local shell → remote shell).

**Rules:**
1. **All remote paths in SSH command strings MUST be wrapped in single quotes**, with any literal single quotes inside the path escaped as `'\''`.
   - Example: path `/home/user/my folder/file.txt` → `'/home/user/my folder/file.txt'`
   - Example: path `/home/user/it's a file` → `'/home/user/it'\''s a file'`
2. **Create a `shell_escape_remote(path: &str) -> String` utility function** in a shared utils module. Every place in the codebase that inserts a remote path into an SSH command string MUST use this function. No exceptions.
3. **For `scp` remote paths**, the format is `user@host:<path>`. The `<path>` portion must also be escaped. Use: `user@host:'<escaped_path>'`.
4. **For `rsync` remote paths**, same escaping applies within the `user@host:<path>` argument.
5. **Local paths** passed to `Command::arg()` directly (not inside a shell string) do NOT need shell escaping — Rust's `Command` handles them correctly as separate arguments. But local paths passed within a shell string (e.g., in `tar ... | ssh ...` pipelines) DO need escaping.
6. **Test cases to keep in mind during implementation:**
   - Path with spaces: `/home/user/my documents/report.pdf`
   - Path with single quote: `/home/user/it's complicated/file`
   - Path with parentheses: `/home/user/project (copy)/src`
   - Path with dollar sign: `/home/user/$HOME_backup/file`
   - CJK characters: `/home/user/文档/file.txt`

### General Platform Notes

1. **Temp file paths:** Use `std::env::temp_dir()` instead of hardcoding `/tmp/`.
2. **SSH binary:** Assume `ssh` is in PATH. On Windows 10+, OpenSSH is available by default. If not found, print an error with instructions to enable it.
3. **`rsync` availability:** Check at runtime. Absent on Windows by default — use `tar | ssh` fallback.
4. **`stat` command differences:** Linux uses `stat -c %s`, macOS uses `stat -f %z`. Detect remote OS via `ssh ... "uname"` and use the appropriate flag. On Windows local side, use Rust's `std::fs::metadata` (no system `stat` needed).
5. **`tar` on Windows:** Windows 10+ includes `tar`. If missing, print an error.
6. **Path separators:** Normalize paths. Remote paths always use `/`. Local Windows paths may use `\` — convert when constructing commands.
7. **Terminal width detection:** Use `console::Term::stdout().size()` for responsive preview layout.

---

## Error Handling

- Use `anyhow` for error propagation with context.
- Every external command execution should check the exit code.
- On SSH failure: suggest checking the hostname, port, and credentials.
- On transfer failure: show the failing command and its stderr output.
- All errors should be user-friendly, not raw Rust panics.

---

## UX Polish

- Use colored output: **green** for success, **yellow** for warnings, **red** for errors, **cyan** for informational highlights.
- Show a brief startup banner: `husync v0.1.0 — File transfer helper`
- Use `dialoguer` spinners or progress indicators where appropriate (e.g., "Connecting to server...").
- When waiting for yazi to finish, print a hint: `"Select files in yazi, then press 'q' to confirm and exit."`
- Handle Ctrl+C gracefully — clean up temp files before exiting.

---

## Build & Distribution

- The binary name should be `husync` (set in `Cargo.toml` under `[[bin]]`).
- Package name: `hu-sync-helper`.
- Minimum Supported Rust Version (MSRV): latest stable.
- Include a basic `README.md` with usage instructions.

---

## Out of Scope (Future Work)

These are explicitly **NOT** needed for v0.1.0:
- SSH key authentication
- Saved/encrypted passwords
- Bookmarked paths
- Bidirectional sync
- Configuration for custom SSH options
- GUI or web interface
