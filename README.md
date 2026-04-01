# hu-sync-helper (husync)

A cross-platform CLI tool for transferring files between a local machine and a remote server over SSH, using [yazi](https://github.com/sxyazi/yazi) for interactive file selection.

## Prerequisites

- [yazi](https://yazi-rs.github.io/docs/installation) installed locally and on the remote server
- SSH client available in PATH
- `rsync` (optional, for directory transfers on Linux/macOS; falls back to `tar | ssh`)

## Installation

```bash
cargo install --path .
```

## Usage

```bash
husync
```

The tool guides you through:

1. Selecting (or adding) a remote server
2. Entering your SSH password (used for the entire session)
3. Selecting files/folders locally using yazi
4. Selecting files/folders on the remote server using yazi
5. Auto-detecting transfer direction (upload/download)
6. Previewing and confirming the transfer
7. Executing the transfer with live progress output
8. Verifying the transfer completed correctly

## Transfer Methods

| Scenario | Method |
|---|---|
| Single file | `scp` |
| Directory/multiple files (rsync available) | `rsync` |
| Directory/multiple files (no rsync) | `tar \| ssh` |

## Platform Support

- **macOS** - fully supported
- **Linux** - fully supported
- **Windows** - requires PowerShell; uses `tar | ssh` fallback (no rsync by default)

## Config

Server history is stored at:
- Linux: `~/.config/husync/servers.json`
- macOS: `~/Library/Application Support/husync/servers.json`
- Windows: `%APPDATA%\husync\servers.json`
