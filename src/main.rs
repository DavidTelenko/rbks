mod cube;
mod history;
mod scramble;
mod timer;
mod ui;

use std::io::{self, Stdout};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::scramble::ScrambleEngine;
use crate::timer::{Timer, TimerPhase};

struct TerminalGuard {
    enhanced_keyboard: bool,
}

impl TerminalGuard {
    fn enter() -> io::Result<(Terminal<CrosstermBackend<Stdout>>, Self)> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;

        // Request key release events on terminals that support the Kitty keyboard protocol.
        // Windows Console API natively delivers KeyEventKind::Release without this flag.
        let enhanced_keyboard = execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
        )
        .is_ok();

        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.hide_cursor()?;
        terminal.clear()?;

        Ok((terminal, Self { enhanced_keyboard }))
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        if self.enhanced_keyboard {
            let _ = execute!(stdout, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(stdout, LeaveAlternateScreen);
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, PopKeyboardEnhancementFlags, LeaveAlternateScreen);
        default_hook(info);
    }));
}

fn main() -> io::Result<()> {
    install_panic_hook();
    let (mut terminal, _guard) = TerminalGuard::enter()?;

    let scramble_engine = ScrambleEngine::start();
    let mut current_scramble = scramble_engine.next_or_fallback();
    let history_file = history::history_path();
    let initial_solves = history_file
        .as_deref()
        .and_then(|p| history::load_from(p).ok())
        .unwrap_or_default();
    let mut timer = Timer::with_solves(initial_solves);
    let mut initial_upgrade_pending = true;

    loop {
        let now = Instant::now();
        timer.tick(now);

        // If we started with a warm-up fallback scramble and the Kociemba solver is now ready
        // while the user is still idle before their first solve of this session, seamlessly
        // upgrade to a true WCA random-state scramble.
        if initial_upgrade_pending
            && !current_scramble.is_random_state
            && timer.phase == TimerPhase::Idle
        {
            if let Some(wca_scramble) = scramble_engine.try_next() {
                current_scramble = wca_scramble;
                initial_upgrade_pending = false;
            }
        }

        terminal.draw(|frame| ui::draw(frame, &timer, &current_scramble, now))?;

        if event::poll(Duration::from_millis(10))? {
            if let Event::Key(key) = event::read()? {
                if handle_key(
                    key,
                    &mut timer,
                    &scramble_engine,
                    &mut current_scramble,
                    &history_file,
                    &mut initial_upgrade_pending,
                ) {
                    break;
                }
            }
        }
    }

    Ok(())
}

fn persist_history(history_file: &Option<PathBuf>, timer: &Timer) {
    if let Some(path) = history_file {
        let _ = history::save_to(path, &timer.solves);
    }
}

/// Returns `true` if the application should quit.
fn handle_key(
    key: KeyEvent,
    timer: &mut Timer,
    scramble_engine: &ScrambleEngine,
    current_scramble: &mut scramble::Scramble,
    history_file: &Option<PathBuf>,
    initial_upgrade_pending: &mut bool,
) -> bool {
    let now = Instant::now();

    // Always allow Ctrl+C to exit cleanly.
    if key.kind == KeyEventKind::Press
        && key.code == KeyCode::Char('c')
        && key.modifiers.contains(KeyModifiers::CONTROL)
    {
        return true;
    }

    // While running, ANY key press stops the timer immediately (just like csTimer).
    if timer.is_running() {
        if key.kind == KeyEventKind::Press {
            let completed = if key.code == KeyCode::Char(' ') {
                timer.on_space_down(now, &current_scramble.text)
            } else {
                timer.on_other_key_down(now, key.code == KeyCode::Esc, &current_scramble.text)
            };
            if completed.is_some() {
                *initial_upgrade_pending = false;
                persist_history(history_file, timer);
                *current_scramble = scramble_engine.next_or_fallback();
            }
        }
        return false;
    }

    // Spacebar press/release state machine (ignore Repeat events while holding).
    if key.code == KeyCode::Char(' ') {
        match key.kind {
            KeyEventKind::Press => {
                timer.on_space_down(now, &current_scramble.text);
            }
            KeyEventKind::Release => {
                timer.on_space_up(now);
            }
            KeyEventKind::Repeat => {}
        }
        return false;
    }

    // Only handle remaining shortcuts on initial key press.
    if key.kind != KeyEventKind::Press {
        return false;
    }

    // Esc cancels Holding/Ready back to Idle.
    if key.code == KeyCode::Esc {
        timer.on_other_key_down(now, true, &current_scramble.text);
        return false;
    }

    // Shortcuts only active when Idle (so accidental hits while holding Space don't trigger them).
    if timer.phase != TimerPhase::Idle {
        return false;
    }

    match key.code {
        KeyCode::Char('q') | KeyCode::Char('Q') => return true,
        KeyCode::Char('n') | KeyCode::Char('N') => {
            *initial_upgrade_pending = false;
            *current_scramble = scramble_engine.next_or_fallback();
        }
        KeyCode::Char('2') => {
            timer.toggle_last_plus2();
            persist_history(history_file, timer);
        }
        KeyCode::Char('d') | KeyCode::Char('D') => {
            timer.toggle_last_dnf();
            persist_history(history_file, timer);
        }
        KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Delete | KeyCode::Backspace => {
            timer.delete_last();
            persist_history(history_file, timer);
        }
        KeyCode::Char('f') | KeyCode::Char('F') => timer.cycle_freeze_time(),
        _ => {}
    }

    false
}
