use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Terminal,
};
use std::io;

use crate::config::ServerConfig;
use crate::selection;
use crate::ssh::{AskpassHelper, SshRunner};
use crate::transfer::direction::TransferDirection;
use crate::utils::shell_escape_remote;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Panel {
    Local,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Focus {
    Panel(Panel),
    Direction,
}

struct DashboardState {
    focus: Focus,
    last_panel: Panel,
    local_selection: Vec<String>,
    remote_selection: Vec<String>,
    // Direction radio-button state
    dir_cursor: usize,            // 0=upload, 1=download — which option cursor is on
    selected_dir: Option<usize>,  // 0=upload, 1=download — confirmed choice (●)
    upload_enabled: bool,
    download_enabled: bool,
    has_conflict: bool,
    incomplete: bool,             // one or both sides empty
    flash_message: Option<String>,
}

impl DashboardState {
    fn new() -> Self {
        Self {
            focus: Focus::Panel(Panel::Local),
            last_panel: Panel::Local,
            local_selection: Vec::new(),
            remote_selection: Vec::new(),
            dir_cursor: 0,
            selected_dir: None,
            upload_enabled: false,
            download_enabled: false,
            has_conflict: false,
            incomplete: true,
            flash_message: None,
        }
    }

    fn active_panel(&self) -> Panel {
        match self.focus {
            Focus::Panel(p) => p,
            Focus::Direction => self.last_panel,
        }
    }

    fn update_direction(&mut self, server: &ServerConfig, askpass: &AskpassHelper) {
        self.has_conflict = false;
        self.incomplete = false;
        self.selected_dir = None;

        if self.local_selection.is_empty() || self.remote_selection.is_empty() {
            self.upload_enabled = false;
            self.download_enabled = false;
            self.incomplete = true;
            return;
        }

        // Classify selections
        let local_is_folder = self.local_selection.len() == 1
            && std::fs::metadata(&self.local_selection[0])
                .map(|m| m.is_dir())
                .unwrap_or(false);

        let remote_is_folder = self.remote_selection.len() == 1 && {
            let runner = SshRunner::new(server, askpass);
            let cmd = format!(
                "test -d {} && echo DIR || echo FILE",
                shell_escape_remote(&self.remote_selection[0])
            );
            runner
                .run(&cmd, false, true)
                .map(|o| o.stdout.trim() == "DIR")
                .unwrap_or(false)
        };

        let local_has_files = !local_is_folder || self.local_selection.len() > 1;
        let remote_has_files = !remote_is_folder || self.remote_selection.len() > 1;

        if local_has_files && remote_is_folder {
            // Auto: upload
            self.upload_enabled = true;
            self.download_enabled = false;
            self.selected_dir = Some(0);
            self.dir_cursor = 0;
        } else if local_is_folder && remote_has_files {
            // Auto: download
            self.upload_enabled = false;
            self.download_enabled = true;
            self.selected_dir = Some(1);
            self.dir_cursor = 1;
        } else if local_is_folder && remote_is_folder {
            // Both folders: user must choose
            self.upload_enabled = true;
            self.download_enabled = true;
            self.dir_cursor = 0;
            // Auto-switch focus to direction area
            self.focus = Focus::Direction;
        } else {
            // Both have files: conflict
            self.upload_enabled = false;
            self.download_enabled = false;
            self.has_conflict = true;
        }
    }

    fn build_transfer_direction(&self) -> Option<TransferDirection> {
        match self.selected_dir? {
            0 => {
                // Upload: local → remote. Remote side must have a destination.
                if self.remote_selection.is_empty() {
                    return None;
                }
                Some(TransferDirection::Upload {
                    local_paths: self.local_selection.clone(),
                    remote_dest: self.remote_selection[0].clone(),
                })
            }
            1 => {
                // Download: remote → local. Local side must have a destination.
                if self.local_selection.is_empty() {
                    return None;
                }
                Some(TransferDirection::Download {
                    remote_paths: self.remote_selection.clone(),
                    local_dest: self.local_selection[0].clone(),
                })
            }
            _ => None,
        }
    }
}

/// Run the full-screen dashboard. Returns the chosen TransferDirection.
pub fn run_dashboard(
    server: &ServerConfig,
    askpass: &AskpassHelper,
) -> Result<Option<TransferDirection>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut state = DashboardState::new();
    let result;

    loop {
        terminal.draw(|f| draw_dashboard(f, &state, server))?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            state.flash_message = None;

            match key.code {
                KeyCode::Char('q') | KeyCode::Char('Q') => {
                    result = None;
                    break;
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    state.local_selection.clear();
                    state.remote_selection.clear();
                    state.upload_enabled = false;
                    state.download_enabled = false;
                    state.has_conflict = false;
                    state.incomplete = true;
                    state.selected_dir = None;
                    state.dir_cursor = 0;
                    state.focus = Focus::Panel(Panel::Local);
                    state.flash_message = Some("Selections cleared.".to_string());
                }
                KeyCode::Char('t') | KeyCode::Char('T') => {
                    if let Some(dir) = state.build_transfer_direction() {
                        result = Some(dir);
                        break;
                    } else if state.incomplete {
                        state.flash_message =
                            Some("Select files on both sides first.".to_string());
                    } else if state.has_conflict {
                        state.flash_message = Some(
                            "Both sides have files. Re-select so one side is a folder."
                                .to_string(),
                        );
                    } else {
                        state.flash_message =
                            Some("Choose a direction first (Enter to select).".to_string());
                    }
                }

                // Navigation
                KeyCode::Tab => match state.focus {
                    Focus::Panel(Panel::Local) => {
                        state.focus = Focus::Panel(Panel::Remote);
                        state.last_panel = Panel::Remote;
                    }
                    Focus::Panel(Panel::Remote) => {
                        if state.upload_enabled || state.download_enabled {
                            state.focus = Focus::Direction;
                        } else {
                            state.focus = Focus::Panel(Panel::Local);
                            state.last_panel = Panel::Local;
                        }
                    }
                    Focus::Direction => {
                        state.focus = Focus::Panel(Panel::Local);
                        state.last_panel = Panel::Local;
                    }
                },
                KeyCode::BackTab => match state.focus {
                    Focus::Panel(Panel::Local) => {
                        if state.upload_enabled || state.download_enabled {
                            state.focus = Focus::Direction;
                        } else {
                            state.focus = Focus::Panel(Panel::Remote);
                            state.last_panel = Panel::Remote;
                        }
                    }
                    Focus::Panel(Panel::Remote) => {
                        state.focus = Focus::Panel(Panel::Local);
                        state.last_panel = Panel::Local;
                    }
                    Focus::Direction => {
                        state.focus = Focus::Panel(Panel::Remote);
                        state.last_panel = Panel::Remote;
                    }
                },
                KeyCode::Left | KeyCode::Char('h') => {
                    if let Focus::Panel(_) = state.focus {
                        state.focus = Focus::Panel(Panel::Local);
                        state.last_panel = Panel::Local;
                    }
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    if let Focus::Panel(_) = state.focus {
                        state.focus = Focus::Panel(Panel::Remote);
                        state.last_panel = Panel::Remote;
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Focus::Direction = state.focus {
                        if state.dir_cursor > 0 {
                            state.dir_cursor = 0;
                        } else {
                            // Move back to panel
                            state.focus = Focus::Panel(state.last_panel);
                        }
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => match state.focus {
                    Focus::Panel(_) => {
                        if state.upload_enabled || state.download_enabled {
                            state.focus = Focus::Direction;
                        }
                    }
                    Focus::Direction => {
                        if state.dir_cursor < 1 {
                            state.dir_cursor = 1;
                        }
                    }
                },

                KeyCode::Enter => match state.focus {
                    Focus::Panel(panel) => {
                        // Launch yazi
                        disable_raw_mode()?;
                        execute!(terminal.backend_mut(), LeaveAlternateScreen)?;

                        match panel {
                            Panel::Local => {
                                if let Ok(paths) = selection::select_local_files() {
                                    state.local_selection = paths;
                                }
                            }
                            Panel::Remote => {
                                if let Ok(paths) =
                                    selection::select_remote_files(server, askpass)
                                {
                                    state.remote_selection = paths;
                                }
                            }
                        }

                        state.update_direction(server, askpass);

                        enable_raw_mode()?;
                        execute!(terminal.backend_mut(), EnterAlternateScreen)?;
                        terminal.clear()?;
                    }
                    Focus::Direction => {
                        // Select direction at cursor
                        let enabled = match state.dir_cursor {
                            0 => state.upload_enabled,
                            1 => state.download_enabled,
                            _ => false,
                        };
                        if enabled {
                            state.selected_dir = Some(state.dir_cursor);
                        } else {
                            state.flash_message =
                                Some("This direction is not available.".to_string());
                        }
                    }
                },

                _ => {}
            }
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;

    Ok(result)
}

fn draw_dashboard(f: &mut ratatui::Frame, state: &DashboardState, server: &ServerConfig) {
    let size = f.area();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),  // header
            Constraint::Min(8),    // panels
            Constraint::Length(6), // direction (radio buttons + message)
            Constraint::Length(7), // tips
        ])
        .split(size);

    draw_header(f, chunks[0], server);

    let panel_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(chunks[1]);

    let active_panel = state.active_panel();
    draw_panel(
        f,
        panel_chunks[0],
        "LOCAL",
        &state.local_selection,
        active_panel == Panel::Local && matches!(state.focus, Focus::Panel(_)),
    );
    draw_panel(
        f,
        panel_chunks[1],
        "REMOTE",
        &state.remote_selection,
        active_panel == Panel::Remote && matches!(state.focus, Focus::Panel(_)),
    );

    draw_direction(f, chunks[2], state);
    draw_tips(f, chunks[3]);
}

fn draw_header(f: &mut ratatui::Frame, area: Rect, server: &ServerConfig) {
    let server_str = server.display_string();
    let pad_len = (area.width as usize).saturating_sub(20 + server_str.len());
    let header_text = Line::from(vec![
        Span::styled(
            "  husync v0.1.0",
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(pad_len)),
        Span::styled(server_str, Style::default().fg(Color::Yellow)),
        Span::raw("  "),
    ]);
    let block = Block::default().borders(Borders::ALL);
    let paragraph = Paragraph::new(header_text).block(block);
    f.render_widget(paragraph, area);
}

fn draw_panel(
    f: &mut ratatui::Frame,
    area: Rect,
    title: &str,
    selection: &[String],
    active: bool,
) {
    let border_style = if active {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let block = Block::default()
        .title(format!(" {} ", title))
        .borders(Borders::ALL)
        .border_style(border_style);

    let mut lines: Vec<Line> = Vec::new();

    if selection.is_empty() {
        lines.push(Line::from(Span::styled(
            "  [Press Enter to select]",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Selected (0 files):",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(Span::styled(
            "  (none)",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let is_folder = selection.len() == 1
            && (std::fs::metadata(&selection[0])
                .map(|m| m.is_dir())
                .unwrap_or(false)
                || selection[0].ends_with('/'));

        let kind = if is_folder { "folder" } else { "files" };
        let count = selection.len();

        lines.push(Line::from(Span::styled(
            format!("  Selected ({} {}):", count, kind),
            Style::default().fg(Color::Green).add_modifier(Modifier::BOLD),
        )));

        let max_show = 5;
        for (i, path) in selection.iter().enumerate() {
            if i >= max_show {
                lines.push(Line::from(Span::styled(
                    format!("  ... and {} more", count - max_show),
                    Style::default().fg(Color::DarkGray),
                )));
                break;
            }
            let display = shorten_display_path(path, area.width as usize - 6);
            lines.push(Line::from(Span::styled(
                format!("    {}", display),
                Style::default().fg(Color::White),
            )));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  [Press Enter to re-select]",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let paragraph = Paragraph::new(lines).block(block).wrap(Wrap { trim: false });
    f.render_widget(paragraph, area);
}

fn draw_direction(f: &mut ratatui::Frame, area: Rect, state: &DashboardState) {
    let focused = matches!(state.focus, Focus::Direction);
    let border_style = if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let block = Block::default()
        .title(" DIRECTION ")
        .borders(Borders::ALL)
        .border_style(border_style);

    let mut lines: Vec<Line> = Vec::new();

    // Option 0: Upload
    let upload_line = build_option_line(
        0,
        "Upload:   Local \u{2500}\u{2500}\u{2500}\u{2500}\u{25ba} Remote",
        state.upload_enabled,
        state.selected_dir == Some(0),
        focused && state.dir_cursor == 0,
    );
    lines.push(upload_line);

    // Option 1: Download
    let download_line = build_option_line(
        1,
        "Download: Local \u{25c4}\u{2500}\u{2500}\u{2500}\u{2500} Remote",
        state.download_enabled,
        state.selected_dir == Some(1),
        focused && state.dir_cursor == 1,
    );
    lines.push(download_line);

    // Status / hint message
    if state.has_conflict {
        lines.push(Line::from(Span::styled(
            "  \u{2717} Both sides have files. One side must be a single folder. Press R to re-select.",
            Style::default().fg(Color::Red),
        )));
    } else if state.incomplete {
        lines.push(Line::from(Span::styled(
            "  Select files on both sides to determine direction.",
            Style::default().fg(Color::DarkGray),
        )));
    } else if state.selected_dir.is_some() {
        lines.push(Line::from(Span::styled(
            "  Press T to start transfer, R to re-select.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            "  Use \u{2191}\u{2193} and Enter to choose direction.",
            Style::default().fg(Color::Yellow),
        )));
    }

    if let Some(ref msg) = state.flash_message {
        lines.push(Line::from(Span::styled(
            format!("  {}", msg),
            Style::default().fg(Color::Yellow),
        )));
    }

    let paragraph = Paragraph::new(lines).block(block);
    f.render_widget(paragraph, area);
}

/// Build a single radio-button option line.
fn build_option_line(
    _index: usize,
    label: &str,
    enabled: bool,
    selected: bool,
    cursor_here: bool,
) -> Line<'static> {
    let (circle, circle_color) = if selected {
        ("\u{25cf}", Color::Green) // ● filled circle
    } else {
        ("\u{25cb}", if enabled { Color::White } else { Color::DarkGray }) // ○ hollow circle
    };

    let text_style = if selected {
        Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else if enabled {
        if cursor_here {
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        }
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let pointer = if cursor_here { "\u{25b8} " } else { "  " }; // ▸ or spaces

    Line::from(vec![
        Span::styled(format!("  {}", pointer), text_style),
        Span::styled(format!("{} ", circle), Style::default().fg(circle_color)),
        Span::styled(label.to_string(), text_style),
    ])
}

fn draw_tips(f: &mut ratatui::Frame, area: Rect) {
    let block = Block::default()
        .title(" TIPS ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let dim = Style::default().fg(Color::DarkGray);
    let lines = vec![
        Line::from(Span::styled(
            "  Navigation:  \u{2190}\u{2192}/hl or Tab to switch panels, \u{2191}\u{2193}/jk to direction area",
            dim,
        )),
        Line::from(Span::styled(
            "  Selection:   Enter on panel = open yazi, Enter on direction = confirm choice",
            dim,
        )),
        Line::from(Span::styled(
            "  In yazi:     \u{2191}\u{2193} navigate, Enter open/confirm, Space multi-select, q quit",
            dim,
        )),
        Line::from(Span::styled(
            "  Actions:     T start transfer, R re-select all, Q quit husync",
            dim,
        )),
    ];

    let paragraph = Paragraph::new(lines).block(block);
    f.render_widget(paragraph, area);
}

fn shorten_display_path(path: &str, max_len: usize) -> String {
    if path.len() <= max_len {
        return path.to_string();
    }
    let start = path.len() - (max_len.saturating_sub(3));
    format!("...{}", &path[start..])
}
