use std::borrow::Cow;
use std::time::Instant;

use kewb::Color as CubeColor;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};

use crate::cube::{CubeState, Face};
use crate::scramble::Scramble;
use crate::timer::{Timer, TimerPhase, format_time_ms};

/// Panel border style for the TUI.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    Rounded,
    Plain,
    Double,
    Thick,
}

impl From<BorderStyle> for BorderType {
    fn from(style: BorderStyle) -> Self {
        match style {
            BorderStyle::Rounded => BorderType::Rounded,
            BorderStyle::Plain => BorderType::Plain,
            BorderStyle::Double => BorderType::Double,
            BorderStyle::Thick => BorderType::Thick,
        }
    }
}

/// Foreground and background colors for keycap buttons in the status bar.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonStyle {
    pub fg: Color,
    pub bg: Color,
}

impl ButtonStyle {
    /// Warm Gruvbox Dark keycap palette (`fg1` `#ebdbb2` on `bg2` `#504945`).
    pub const fn gruvbox() -> Self {
        Self {
            fg: Color::Rgb(235, 219, 178),
            bg: Color::Rgb(80, 73, 69),
        }
    }
}

impl Default for ButtonStyle {
    fn default() -> Self {
        Self::gruvbox()
    }
}

/// Rendering options exposed as an API for future configuration support.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UiOptions {
    pub border_style: BorderStyle,
    pub button_style: ButtonStyle,
}

/// Renders the entire full-screen csTimer-inspired TUI.
pub fn draw(
    frame: &mut Frame,
    timer: &Timer,
    scramble: &Scramble,
    now: Instant,
    options: &UiOptions,
) {
    let area = frame.area();

    // Distraction-free mode while solving (just like csTimer's `ui.setAutoShow`).
    if timer.is_running() {
        render_timer_center(frame, area, timer, now, true);
        return;
    }

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Top scramble bar (compact 1-line text + border)
            Constraint::Min(12),   // Main workspace
            Constraint::Length(1), // Bottom keybind bar
        ])
        .split(area);

    render_scramble_bar(frame, root[0], scramble, options);
    render_workspace(frame, root[1], timer, scramble, now, options);
    render_status_bar(frame, root[2], timer, options);
}

fn panel_block<'a>(
    title: impl Into<Cow<'a, str>>,
    title_color: Color,
    border_style: BorderStyle,
) -> Block<'a> {
    Block::default()
        .title(Span::styled(
            title.into(),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(border_style.into())
        .border_style(Style::default().fg(Color::DarkGray))
}

fn render_scramble_bar(frame: &mut Frame, area: Rect, scramble: &Scramble, options: &UiOptions) {
    let title = if scramble.is_random_state {
        " 3x3x3 WCA Random-State Scramble "
    } else {
        " 3x3x3 Scramble (warming up Kociemba solver...) "
    };

    let block = panel_block(title, Color::Cyan, options.border_style);

    let text = Paragraph::new(Line::from(Span::styled(
        scramble.text.as_str(),
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )))
    .alignment(Alignment::Center)
    .wrap(Wrap { trim: true })
    .block(block);

    frame.render_widget(text, area);
}

fn render_workspace(
    frame: &mut Frame,
    area: Rect,
    timer: &Timer,
    scramble: &Scramble,
    now: Instant,
    options: &UiOptions,
) {
    // Compact layout with cube preview on the left, timer centered, and statistics on the right.
    if area.width >= 90 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(32), // Left: Compact unwrapped 3x3 cube net
                Constraint::Min(34),    // Center: Main timer
                Constraint::Length(24), // Right: Session times & stats
            ])
            .split(area);

        render_cube_panel(frame, cols[0], &scramble.cube, options);
        render_timer_center(frame, cols[1], timer, now, false);
        render_session_panel(frame, cols[2], timer, options);
    } else if area.width >= 60 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(36),    // Left: Timer + Cube net
                Constraint::Length(24), // Right: Session times & stats
            ])
            .split(area);

        let left_rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(13)])
            .split(cols[0]);

        render_timer_center(frame, left_rows[0], timer, now, false);
        render_cube_panel(frame, left_rows[1], &scramble.cube, options);
        render_session_panel(frame, cols[1], timer, options);
    } else {
        // Very narrow terminal: stack timer above cube net.
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(13)])
            .split(area);

        render_timer_center(frame, rows[0], timer, now, false);
        render_cube_panel(frame, rows[1], &scramble.cube, options);
    }
}

fn render_session_panel(frame: &mut Frame, area: Rect, timer: &Timer, options: &UiOptions) {
    let block = panel_block(
        format!(" Session ({}) ", timer.solves.len()),
        Color::Yellow,
        options.border_style,
    );

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(5), Constraint::Min(1)])
        .split(inner);

    let best_str = timer
        .best()
        .map(format_time_ms)
        .unwrap_or_else(|| "-".into());
    let mean_str = timer
        .mean()
        .map(format_time_ms)
        .unwrap_or_else(|| "-".into());
    let ao5_str = format_ao(timer.current_ao(5));
    let ao12_str = format_ao(timer.current_ao(12));

    let stats_lines = vec![
        stat_line("Best ", &best_str, Color::Green),
        stat_line("Mean ", &mean_str, Color::White),
        stat_line("Ao5  ", &ao5_str, Color::Cyan),
        stat_line("Ao12 ", &ao12_str, Color::Cyan),
        Line::from(Span::styled(
            "──────────────────────",
            Style::default().fg(Color::DarkGray),
        )),
    ];
    frame.render_widget(Paragraph::new(stats_lines), sections[0]);

    // Recent solves (newest first)
    let max_rows = sections[1].height as usize;
    let mut solve_lines = Vec::with_capacity(max_rows);
    for (idx, solve) in timer.solves.iter().enumerate().rev().take(max_rows) {
        let num = idx + 1;
        let time_str = solve.display_string();
        solve_lines.push(Line::from(vec![
            Span::styled(format!("{num:>3}. "), Style::default().fg(Color::DarkGray)),
            Span::styled(time_str, Style::default().fg(Color::White)),
        ]));
    }
    frame.render_widget(Paragraph::new(solve_lines), sections[1]);
}

fn stat_line<'a>(label: &'a str, val: &'a str, color: Color) -> Line<'a> {
    Line::from(vec![
        Span::styled(label, Style::default().fg(Color::Gray)),
        Span::styled(
            val.to_string(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ])
}

fn format_ao(ao: Option<Option<u64>>) -> String {
    match ao {
        None => "-".to_string(),
        Some(None) => "DNF".to_string(),
        Some(Some(ms)) => format_time_ms(ms),
    }
}

fn render_timer_center(frame: &mut Frame, area: Rect, timer: &Timer, now: Instant, running: bool) {
    let time_str = timer.display_text(now);

    // csTimer color feedback:
    // - Holding (before freeze): Red (#f00)
    // - Ready (green light, release to start): Green (#0d0)
    // - StoppedHoldingSpace: Red
    // - Idle / Running: White
    let timer_color = match timer.phase {
        TimerPhase::Holding { .. } | TimerPhase::StoppedHoldingSpace => Color::Rgb(255, 64, 64),
        TimerPhase::Ready => Color::Rgb(0, 220, 80),
        TimerPhase::Idle | TimerPhase::Running { .. } => Color::White,
    };

    let big_lines = render_big_text(&time_str, timer_color);
    let big_height = big_lines.len() as u16;
    let extra_height = if running { 1 } else { 4 };
    let total_height = big_height + extra_height;

    let top_pad = area.height.saturating_sub(total_height) / 2;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_pad),
            Constraint::Length(big_height),
            Constraint::Length(1),
            Constraint::Length(if running { 1 } else { 3 }),
            Constraint::Min(0),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(big_lines).alignment(Alignment::Center),
        chunks[1],
    );

    if running {
        let hint = Paragraph::new(Line::from(Span::styled(
            "Press any key to stop  •  Esc for DNF",
            Style::default().fg(Color::DarkGray),
        )))
        .alignment(Alignment::Center);
        frame.render_widget(hint, chunks[3]);
    } else {
        let (status_msg, status_color) = match timer.phase {
            TimerPhase::Holding { .. } => ("Keep holding SPACE...", Color::Rgb(255, 90, 90)),
            TimerPhase::Ready => ("RELEASE SPACE TO START!", Color::Rgb(0, 220, 80)),
            TimerPhase::StoppedHoldingSpace => ("Release SPACE", Color::DarkGray),
            TimerPhase::Idle => ("Hold SPACE to ready  •  Release to start", Color::DarkGray),
            TimerPhase::Running { .. } => ("", Color::DarkGray),
        };

        let ao5 = format_ao(timer.current_ao(5));
        let ao12 = format_ao(timer.current_ao(12));

        let info_lines = vec![
            Line::from(Span::styled(
                format!("ao5: {ao5}    ao12: {ao12}"),
                Style::default().fg(Color::Gray),
            )),
            Line::from(""),
            Line::from(Span::styled(status_msg, Style::default().fg(status_color))),
        ];
        frame.render_widget(
            Paragraph::new(info_lines).alignment(Alignment::Center),
            chunks[3],
        );
    }
}

/// Renders the unwrapped 2D Rubik's cube net matching csTimer's `nnnImage` layout:
///
/// ```text
///        [ U ]
/// [ L ]  [ F ]  [ R ]  [ B ]
///        [ D ]
/// ```
///
/// WCA standard color scheme (`colcube` in `image.js`):
/// U = White, R = Red, F = Green, D = Yellow, L = Orange, B = Blue.
fn render_cube_panel(frame: &mut Frame, area: Rect, cube: &CubeState, options: &UiOptions) {
    let block = panel_block(" Scramble Preview ", Color::Magenta, options.border_style);

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let net_lines = build_cube_net_lines(cube);
    let net_height = net_lines.len() as u16;
    let top_pad = inner.height.saturating_sub(net_height) / 2;

    let v = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_pad),
            Constraint::Length(net_height),
            Constraint::Min(0),
        ])
        .split(inner);

    frame.render_widget(Paragraph::new(net_lines).alignment(Alignment::Center), v[1]);
}

fn build_cube_net_lines(cube: &CubeState) -> Vec<Line<'static>> {
    // Each sticker is 2 chars wide ("██"), 3 stickers = 6 chars per face, 1 space gap between faces.
    // Total width: 4 faces * 6 + 3 gaps = 27 chars.
    let face_blank = Span::raw("      "); // 6 spaces
    let gap = Span::raw(" ");

    let mut lines = Vec::with_capacity(11);

    // Top row: U face (centered above F)
    for r in 0..3 {
        let mut spans = vec![face_blank.clone(), gap.clone()];
        append_face_row(&mut spans, cube.face(Face::U)[r]);
        spans.push(gap.clone());
        spans.push(face_blank.clone());
        spans.push(gap.clone());
        spans.push(face_blank.clone());
        lines.push(Line::from(spans));
    }

    lines.push(Line::from(""));

    // Middle row: L, F, R, B
    for r in 0..3 {
        let mut spans = Vec::new();
        append_face_row(&mut spans, cube.face(Face::L)[r]);
        spans.push(gap.clone());
        append_face_row(&mut spans, cube.face(Face::F)[r]);
        spans.push(gap.clone());
        append_face_row(&mut spans, cube.face(Face::R)[r]);
        spans.push(gap.clone());
        append_face_row(&mut spans, cube.face(Face::B)[r]);
        lines.push(Line::from(spans));
    }

    lines.push(Line::from(""));

    // Bottom row: D face (centered below F)
    for r in 0..3 {
        let mut spans = vec![face_blank.clone(), gap.clone()];
        append_face_row(&mut spans, cube.face(Face::D)[r]);
        spans.push(gap.clone());
        spans.push(face_blank.clone());
        spans.push(gap.clone());
        spans.push(face_blank.clone());
        lines.push(Line::from(spans));
    }

    lines
}

fn append_face_row(spans: &mut Vec<Span<'static>>, row: [CubeColor; 3]) {
    for sticker in row {
        spans.push(Span::styled(
            "██",
            Style::default().fg(sticker_to_rgb(sticker)),
        ));
    }
}

/// Maps WCA face colors to vibrant RGB values matching csTimer's `colcube`.
fn sticker_to_rgb(color: CubeColor) -> Color {
    match color {
        CubeColor::U => Color::Rgb(245, 245, 245), // White
        CubeColor::R => Color::Rgb(225, 45, 45),   // Red
        CubeColor::F => Color::Rgb(30, 195, 60),   // Green
        CubeColor::D => Color::Rgb(250, 225, 30),  // Yellow
        CubeColor::L => Color::Rgb(255, 145, 20),  // Orange
        CubeColor::B => Color::Rgb(45, 110, 245),  // Blue
    }
}

const PILL_LEFT: &str = "\u{e0b6}"; // 
const PILL_RIGHT: &str = "\u{e0b4}"; // 

fn render_status_bar(frame: &mut Frame, area: Rect, timer: &Timer, options: &UiOptions) {
    let freeze_action = format!("Freeze:{}ms", timer.freeze_ms());
    let items = [
        ("Space", "Timer"),
        ("n", "New Scramble"),
        ("2", "+2"),
        ("d", "DNF"),
        ("x", "Del"),
        ("f", freeze_action.as_str()),
        ("q", "Quit"),
    ];

    let btn = options.button_style;
    let mut spans = Vec::with_capacity(items.len() * 6);
    for (idx, (key, action)) in items.into_iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw("  "));
        }
        push_keybind(&mut spans, key, action, btn);
    }

    let bar = Paragraph::new(Line::from(spans))
        .alignment(Alignment::Center)
        .style(Style::default().fg(Color::White));
    frame.render_widget(bar, area);
}

fn push_keybind<'a>(spans: &mut Vec<Span<'a>>, key: &'a str, action: &'a str, style: ButtonStyle) {
    let cap_style = Style::default().fg(style.bg);
    let body_style = Style::default()
        .fg(style.fg)
        .bg(style.bg)
        .add_modifier(Modifier::BOLD);

    spans.push(Span::styled(PILL_LEFT, cap_style));
    spans.push(Span::styled(key, body_style));
    spans.push(Span::styled(PILL_RIGHT, cap_style));
    spans.push(Span::raw(" "));
    spans.push(Span::raw(action));
}

/// Renders large 5-row Unicode block glyphs for timer readouts (`0-9`, `.`, `:`, `+`, `D`, `N`, `F`).
fn render_big_text(text: &str, color: Color) -> Vec<Line<'static>> {
    let mut rows: [String; 5] = Default::default();

    for (idx, ch) in text.chars().enumerate() {
        if idx > 0 {
            for r in &mut rows {
                r.push(' ');
            }
        }
        let glyph = big_glyph(ch);
        for i in 0..5 {
            rows[i].push_str(glyph[i]);
        }
    }

    let style = Style::default().fg(color).add_modifier(Modifier::BOLD);
    rows.into_iter()
        .map(|row| Line::from(Span::styled(row, style)))
        .collect()
}

fn big_glyph(ch: char) -> [&'static str; 5] {
    match ch {
        '0' => ["█████", "█   █", "█   █", "█   █", "█████"],
        '1' => ["  ██ ", " ███ ", "  ██ ", "  ██ ", "█████"],
        '2' => ["█████", "    █", "█████", "█    ", "█████"],
        '3' => ["█████", "    █", "█████", "    █", "█████"],
        '4' => ["█   █", "█   █", "█████", "    █", "    █"],
        '5' => ["█████", "█    ", "█████", "    █", "█████"],
        '6' => ["█████", "█    ", "█████", "█   █", "█████"],
        '7' => ["█████", "    █", "   █ ", "  █  ", "  █  "],
        '8' => ["█████", "█   █", "█████", "█   █", "█████"],
        '9' => ["█████", "█   █", "█████", "    █", "█████"],
        '.' => ["  ", "  ", "  ", "██", "██"],
        ':' => ["  ", "██", "  ", "██", "  "],
        '+' => ["     ", "  █  ", "█████", "  █  ", "     "],
        'D' => ["████ ", "█   █", "█   █", "█   █", "████ "],
        'N' => ["█   █", "██  █", "█ █ █", "█  ██", "█   █"],
        'F' => ["█████", "█    ", "████ ", "█    ", "█    "],
        _ => ["   ", "   ", "   ", "   ", "   "],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn sample_scramble() -> Scramble {
        Scramble {
            text: "R U R' U'".to_string(),
            cube: CubeState::solved(),
            is_random_state: true,
        }
    }

    #[test]
    fn default_ui_options_use_rounded_and_gruvbox_buttons() {
        let opts = UiOptions::default();
        assert_eq!(opts.border_style, BorderStyle::Rounded);
        assert_eq!(opts.button_style, ButtonStyle::gruvbox());
        assert_eq!(opts.button_style.bg, Color::Rgb(80, 73, 69));
        assert_eq!(opts.button_style.fg, Color::Rgb(235, 219, 178));
    }

    #[test]
    fn draw_respects_border_style_and_button_style() {
        let timer = Timer::new();
        let scramble = sample_scramble();
        let now = Instant::now();

        // Default options: rounded borders and Gruvbox keycaps
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let default_opts = UiOptions::default();
        terminal
            .draw(|frame| draw(frame, &timer, &scramble, now, &default_opts))
            .unwrap();
        let buf = terminal.backend().buffer();

        // Top-left and top-right corners of the scramble bar should be rounded
        assert_eq!(buf[(0, 0)].symbol(), "╭");
        assert_eq!(buf[(99, 0)].symbol(), "╮");
        assert_eq!(buf[(0, 2)].symbol(), "╰");
        assert_eq!(buf[(99, 2)].symbol(), "╯");

        // Status bar (row 29) should contain keycap cells with Gruvbox button background & foreground
        let has_gruvbox_button = (0..100).any(|x| {
            let cell = &buf[(x, 29)];
            cell.bg == ButtonStyle::gruvbox().bg && cell.fg == ButtonStyle::gruvbox().fg
        });
        assert!(
            has_gruvbox_button,
            "expected Gruvbox-styled keycap button in status bar"
        );

        // Custom options: Plain borders and custom button color
        let custom_opts = UiOptions {
            border_style: BorderStyle::Plain,
            button_style: ButtonStyle {
                fg: Color::Black,
                bg: Color::Yellow,
            },
        };
        terminal
            .draw(|frame| draw(frame, &timer, &scramble, now, &custom_opts))
            .unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(buf[(0, 0)].symbol(), "┌");
        assert_eq!(buf[(99, 0)].symbol(), "┐");
        let has_custom_button = (0..100).any(|x| {
            let cell = &buf[(x, 29)];
            cell.bg == Color::Yellow && cell.fg == Color::Black
        });
        assert!(
            has_custom_button,
            "expected custom-styled keycap button in status bar"
        );
    }

    #[test]
    fn status_bar_buttons_are_rounded_pills_with_space_before_action() {
        let timer = Timer::new();
        let scramble = sample_scramble();
        let now = Instant::now();
        let opts = UiOptions::default();

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw(frame, &timer, &scramble, now, &opts))
            .unwrap();
        let buf = terminal.backend().buffer();

        let row: String = (0..100).map(|x| buf[(x, 29)].symbol()).collect();
        let expected = format!(
            "{l}Space{r} Timer  {l}n{r} New Scramble  {l}2{r} +2  {l}d{r} DNF  {l}x{r} Del  {l}f{r} Freeze:{}ms  {l}q{r} Quit",
            timer.freeze_ms(),
            l = PILL_LEFT,
            r = PILL_RIGHT,
        );
        assert!(
            row.contains(&expected),
            "expected rounded pill buttons with space before actions, got: {row:?}"
        );

        // Verify left/right pill caps use the button's bg color as fg on default bg.
        let left_cap_x = (0..100)
            .find(|&x| buf[(x, 29)].symbol() == PILL_LEFT)
            .expect("missing left pill cap");
        let left_cap = &buf[(left_cap_x, 29)];
        assert_eq!(left_cap.fg, opts.button_style.bg);
        assert_eq!(left_cap.bg, Color::Reset);

        let right_cap_x = (0..100)
            .find(|&x| buf[(x, 29)].symbol() == PILL_RIGHT)
            .expect("missing right pill cap");
        let right_cap = &buf[(right_cap_x, 29)];
        assert_eq!(right_cap.fg, opts.button_style.bg);
        assert_eq!(right_cap.bg, Color::Reset);

        // Cell immediately after the right cap must be the space separating button and action.
        assert_eq!(buf[(right_cap_x + 1, 29)].symbol(), " ");
        assert_eq!(buf[(right_cap_x + 1, 29)].bg, Color::Reset);
    }
}
