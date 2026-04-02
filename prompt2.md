# husync Fix & Enhancement Prompt (Patch v0.2)

This prompt describes fixes and enhancements to the existing `husync` (hu-sync-helper) Rust CLI tool. Apply these changes to the existing codebase. Do not rewrite from scratch — modify the relevant modules.

---

## Fix 1: Server List — Cap at 5, Prune Old Entries

**Module:** `config/storage.rs`

When loading the server list, keep only the **5 most recently used** servers (sorted by `last_used` descending). On every save, prune entries beyond 5. This keeps the config file clean.

```
Recent servers:
  1. root@server1.com:22          12ms [GREEN]
  2. deploy@server2.com:2222      89ms [YELLOW]
  3. admin@server3.com:22          ×   [RED]
  4. root@server4.com:443         203ms [RED]
  5. user@server5.com:22           45ms [GREEN]

  +  Add a new server

Select a server [1-5, +]:
```

---

## Fix 2: Server List — Connectivity Check with Latency Display

**Module:** `ui/prompts.rs`, `ssh/connection.rs`

When displaying the server list, run a **parallel** TCP connectivity check against each server's `host:port` (NOT a full SSH handshake — just a TCP connect + measure round-trip time). Use `std::net::TcpStream::connect_timeout` with a 3-second timeout.

### Display format:

Each line has three columns, aligned to fixed positions:

```
  1. root@js2.blockelite.cn:24732     12ms
  2. deploy@myserver.com:2222         89ms
  3. admin@dead-server.example:22       ×
```

**Rules:**

1. **Server label:** Format as `user@host:port`. If the total label exceeds **35 characters**, truncate the host portion with `...` to fit. Examples:
   - `root@js2.blockelite.cn:24732` (29 chars, fits)
   - `deploy@very-long-hostname.subdomain.example.com:2222` → `deploy@very-long-hostname.sub...:2222` (truncated to 35)
2. **Latency column:** Right-aligned at a **fixed column position** (e.g., column 45). Pad with spaces between the label and the latency.
3. **Color coding:**
   - **Green** (`< 100ms`): good connection
   - **Yellow** (`100ms – 300ms`): usable but slow
   - **Red** (`> 300ms`): poor connection
   - **Red `×`**: connection failed / timed out
4. Run all checks in parallel using `std::thread::spawn` (one thread per server, max 5). Collect results before rendering.
5. While checking, show a brief message: `Checking server connectivity...` then replace it with the full list once done.

---

## Fix 3: SSH Authentication Failure — Immediate Fallback

**Module:** `ssh/connection.rs`, `main.rs`

**Bug:** Currently, when `Permission denied` occurs during the host key check phase, the code proceeds to attempt authentication anyway, which is wrong.

**Fix:** After the host key check + authentication attempt, inspect the exit code and stderr output:

- If stderr contains `Permission denied`, **immediately** print:
  ```
  ✗ Authentication failed: Permission denied.
    Please check your password and try again.
  ```
  Then **loop back to the server selection menu** (Step 2). Do NOT proceed to any subsequent step. The user can either:
  - Re-select the same server (will be prompted for password again)
  - Select a different server
  - Add a new server
  - Press Ctrl+C to exit

- If stderr contains `Connection refused`, `Connection timed out`, or `No route to host`, print the specific error and also loop back to server selection.

- Only proceed past Step 3 if the connection test returns exit code 0 AND stdout contains `husync-connected`.

**The overall main flow should be a loop:**
```rust
loop {
    let server = select_server()?;        // Step 2
    let password = prompt_password()?;
    match try_connect(&server, &password) {
        Ok(session) => {
            // proceed to step 4+
            run_transfer_workflow(session)?;
            break;
        }
        Err(e) => {
            print_error(&e);
            println!("Returning to server selection...\n");
            continue;  // loop back to server selection
        }
    }
}
```

---

## Fix 4: Full-Screen Transfer Dashboard (Major Enhancement)

**Module:** `ui/dashboard.rs` (NEW), `selection/`, `transfer/direction.rs`

**Replace the old sequential flow** (launch yazi → show preview → confirm) with a **full-screen interactive dashboard**. Use the `crossterm` crate for raw terminal control, or `ratatui` if a TUI framework is preferred (recommend `ratatui` for layout management).

### Dashboard Layout:

```
┌─────────────────────────────────────────────────────────────────────┐
│  husync v0.1.0                                    root@server:22   │
├──────────────────────────────┬──────────────────────────────────────┤
│  LOCAL                       │  REMOTE                             │
│  ───────                     │  ──────                             │
│  [Press Enter to select]     │  [Press Enter to select]            │
│                              │                                     │
│  Selected (0 files):         │  Selected (0 files):                │
│  (none)                      │  (none)                             │
│                              │                                     │
│                              │                                     │
│                              │                                     │
├──────────────────────────────┴──────────────────────────────────────┤
│  DIRECTION                                                         │
│  ──────────                                                        │
│  (Select files on both sides to determine direction)               │
│                                                                    │
├─────────────────────────────────────────────────────────────────────┤
│  TIPS                                                              │
│  • Press ← → to switch between LOCAL and REMOTE panels             │
│  • Press Enter on the active panel to open yazi for file selection  │
│  • In yazi: ↑↓ to navigate, Space to select multiple files,        │
│    Enter to confirm current item, q to quit and confirm selection   │
│  • Press T to proceed with transfer, Q to quit husync              │
│                                                                    │
└─────────────────────────────────────────────────────────────────────┘
```

### Behavior:

1. **Two panels (LOCAL / REMOTE):** The user presses `←` `→` (or Tab) to highlight one panel. The active panel has a highlighted border (e.g., cyan border vs dim border).

2. **Press Enter** on the active panel → launches yazi:
   - If LOCAL is active: run `yazi --chooser-file <tmpfile>` locally.
   - If REMOTE is active: run `ssh -t ... "yazi --chooser-file <tmpfile>"` on the remote.
   - After yazi exits, the dashboard **re-renders** with the selected files shown.

3. **Selection display** in each panel:
   ```
   Selected (3 files):
     ~/projects/myapp/src/main.rs
     ~/projects/myapp/src/lib.rs
     ~/projects/myapp/config.toml
   ```
   Or for a single folder:
   ```
   Selected (1 folder):
     /home/deploy/releases/
   ```
   If more than 6 items, show the first 5 and `... and 3 more`.

4. **Direction area** updates automatically as selections change:

   | Local | Remote | Direction display |
   |---|---|---|
   | nothing | nothing | `(Select files on both sides to determine direction)` |
   | files | nothing | `(Now select a destination folder on REMOTE)` |
   | nothing | files | `(Now select a destination folder on LOCAL)` |
   | files | single folder | `AUTO: Local ──────► Remote` (green text) + `(auto-detected, press R to re-select)` |
   | single folder | files | `AUTO: Local ◄────── Remote` (green text) + `(auto-detected, press R to re-select)` |
   | single folder | single folder | `Choose direction: press → for Local-to-Remote, ← for Remote-to-Local` |
   | files | files | `✗ Cannot transfer: both sides have files. One side must be a single folder.` (red) |

5. **Keyboard shortcuts** (shown in TIPS area):
   - `←` `→` or `Tab`: switch active panel
   - `Enter`: open yazi for the active panel
   - `R`: re-select (clear both selections, start over)
   - `T`: proceed to transfer (only enabled when direction is determined, otherwise show a flash message)
   - `Q` or `Ctrl+C`: quit husync

6. **Re-entering yazi:** The user can press Enter on a panel that already has a selection. This re-launches yazi and **replaces** the previous selection with the new one.

### Implementation notes:

- Use `ratatui` with `crossterm` backend for the dashboard.
- The dashboard runs in an event loop (`crossterm::event::read()`).
- Before launching yazi, **leave raw mode** and **restore the terminal** so yazi gets a clean terminal. After yazi exits, **re-enter raw mode** and re-render the dashboard.
- Store selections in a shared state struct:
  ```rust
  struct DashboardState {
      active_panel: Panel,       // Local or Remote
      local_selection: Vec<PathBuf>,
      remote_selection: Vec<String>,
      direction: Option<TransferDirection>,
      direction_auto: bool,      // true if auto-detected
  }
  ```

---

## Fix 5: Transfer Preview — Alignment and Content Fix

**Module:** `ui/preview.rs`

### Alignment fix:

The preview box must calculate column widths dynamically based on the actual content. Steps:

1. Measure the longest path string on each side.
2. Set each column width to `max(longest_path + 4, 30)` (minimum 30 chars per column).
3. If `left_col + right_col + 3` (for border + divider) exceeds terminal width, switch to vertical layout.
4. Pad all lines within a column to the column width with spaces before drawing the right border `║`.
5. Use `console::Term::stdout().size()` to get terminal dimensions.

### Content fix — what to show:

**SOURCE column:** Show the selected files/folders as-is (what the user selected in yazi). Group by parent directory, show up to 2 levels of directory context:

```
SOURCE (Local)

  ~/projects/myapp/
    src/
      main.rs
      lib.rs
    config.toml
```

**DESTINATION column:** Show the target folder, and beneath it, show what will appear after transfer. For each incoming file/folder:
- Check if it already exists at the destination (for remote: use `ssh_command` helper to `test -e <path>`).
- If it does NOT exist: mark as `[NEW]` in **green**.
- If it DOES exist: mark as `[SYNC]` in **yellow** (indicating it will be overwritten/synced).

```
DESTINATION (Remote)

  /home/deploy/releases/
    src/                    [NEW]
      main.rs               [NEW]
      lib.rs                [NEW]
    config.toml             [SYNC]
```

**Arrow display** between the two columns:

```
║  src/                    ║              ║    src/           [NEW]  ║
║    main.rs  ───────────► ║              ║      main.rs     [NEW]  ║
```

The arrow should be drawn in the divider area between the two columns. Use `──────►` for local-to-remote, `◄──────` for remote-to-local.

### Existence check optimization:

For a directory transfer with many files, don't check each file individually. Instead:
1. Get a listing of the destination directory: `ssh ... "ls -1a <dst_path>"` (or `find <dst_path> -maxdepth 2`).
2. Compare against the source file list locally.
3. This is a single SSH command instead of N commands.

---

## Fix 6: Yazi Usage Tips in Dashboard

The TIPS section at the bottom of the dashboard should always be visible and contain these hints:

```
TIPS
  Navigation:  ← → or Tab to switch panels, Enter to open file browser
  In yazi:     ↑ ↓ to navigate files and folders
               Enter to open a folder / confirm selection
               Space to select/deselect multiple files
               q to quit yazi and confirm your selection
  Actions:     T to start transfer, R to re-select, Q to quit husync
```

These tips help first-time yazi users understand how to select files. The tips should be rendered in a **dimmer color** (e.g., dark gray / bright black) so they don't distract from the main content but are always available.

---

## Summary of Module Changes

| Module | Action | Description |
|---|---|---|
| `config/storage.rs` | Modify | Cap server list at 5, prune on save |
| `ssh/connection.rs` | Modify | Add TCP latency check, fix auth failure flow |
| `ui/prompts.rs` | Modify | Display latency in server list, aligned columns |
| `ui/dashboard.rs` | **NEW** | Full-screen ratatui dashboard with two panels |
| `ui/preview.rs` | Modify | Fix alignment, add [NEW]/[SYNC] tags, existence check |
| `selection/local.rs` | Modify | Integrate with dashboard state |
| `selection/remote.rs` | Modify | Integrate with dashboard state |
| `transfer/direction.rs` | Modify | Expose direction logic for dashboard auto-update |
| `main.rs` | Modify | Wrap server selection in retry loop, add dashboard step |
| `Cargo.toml` | Modify | Add `ratatui` and `crossterm` dependencies |

### New dependencies:

```toml
[dependencies]
ratatui = "0.28"
crossterm = "0.28"
```

These replace `dialoguer` for the dashboard portion. Keep `dialoguer` for the server selection and password prompts (which happen before the dashboard).
