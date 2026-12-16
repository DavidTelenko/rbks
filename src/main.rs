mod cube;
mod history;
mod scramble;
mod timer;
mod ui;

use std::io::{self, Stdout};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::scramble::ScrambleEngine;
use crate::timer::{Timer, TimerPhase};

/// Kitty keyboard protocol flags required to receive `KeyEventKind::Release` for plain-text
/// keys like Space (`REPORT_ALL_KEYS_AS_ESCAPE_CODES` is required alongside `REPORT_EVENT_TYPES`).
const KEYBOARD_ENHANCEMENT_FLAGS: KeyboardEnhancementFlags =
    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
        .union(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
        .union(KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES);

static ENHANCED_KEYBOARD_ACTIVE: AtomicBool = AtomicBool::new(false);

struct TerminalGuard {
    supports_key_release: bool,
}

impl TerminalGuard {
    fn enter() -> io::Result<(Terminal<CrosstermBackend<Stdout>>, Self)> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;

        // Request key release events on terminals that support the Kitty keyboard protocol.
        // Windows Console API natively delivers KeyEventKind::Release without these flags.
        let enhanced_keyboard = if supports_keyboard_enhancement().unwrap_or(false) {
            let pushed = execute!(
                stdout,
                PushKeyboardEnhancementFlags(KEYBOARD_ENHANCEMENT_FLAGS)
            )
            .is_ok();
            if pushed {
                ENHANCED_KEYBOARD_ACTIVE.store(true, Ordering::SeqCst);
            }
            pushed
        } else {
            false
        };

        let supports_key_release = cfg!(windows) || enhanced_keyboard;

        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.hide_cursor()?;
        terminal.clear()?;

        Ok((
            terminal,
            Self {
                supports_key_release,
            },
        ))
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        if ENHANCED_KEYBOARD_ACTIVE.swap(false, Ordering::SeqCst) {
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
        if ENHANCED_KEYBOARD_ACTIVE.swap(false, Ordering::SeqCst) {
            let _ = execute!(stdout, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(stdout, LeaveAlternateScreen);
        default_hook(info);
    }));
}

fn main() -> io::Result<()> {
    install_panic_hook();
    let (mut terminal, guard) = TerminalGuard::enter()?;

    let scramble_engine = ScrambleEngine::start();
    let mut current_scramble = scramble_engine.next_or_fallback();
    let history_file = history::history_path();
    let initial_solves = history_file
        .as_deref()
        .and_then(|p| history::load_from(p).ok())
        .unwrap_or_default();
    let mut timer = Timer::with_solves(initial_solves);
    timer.supports_key_release = guard.supports_key_release;
    let ui_options = ui::UiOptions::default();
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

        terminal.draw(|frame| ui::draw(frame, &timer, &current_scramble, now, &ui_options))?;

        if event::poll(Duration::from_millis(10))? {
            if let Event::Key(key) = event::read()? {
                if handle_key(
                    key,
                    Instant::now(),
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
    now: Instant,
    timer: &mut Timer,
    scramble_engine: &ScrambleEngine,
    current_scramble: &mut scramble::Scramble,
    history_file: &Option<PathBuf>,
    initial_upgrade_pending: &mut bool,
) -> bool {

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_enhancement_flags_enable_plain_key_release_events() {
        assert!(KEYBOARD_ENHANCEMENT_FLAGS.contains(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
        assert!(KEYBOARD_ENHANCEMENT_FLAGS.contains(KeyboardEnhancementFlags::REPORT_EVENT_TYPES));
        assert!(
            KEYBOARD_ENHANCEMENT_FLAGS
                .contains(KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES)
        );
    }

    #[test]
    fn completing_solve_immediately_generates_new_scramble() {
        let scramble_engine = ScrambleEngine::start();
        let mut current_scramble = scramble_engine.next_or_fallback();
        let initial_scramble_text = current_scramble.text.clone();
        let mut timer = Timer::new();
        timer.freeze_index = 0; // 0ms freeze for direct start
        let mut initial_upgrade_pending = true;
        let history_file = None;

        let t0 = Instant::now();
        let space_press = KeyEvent::new_with_kind(
            KeyCode::Char(' '),
            KeyModifiers::NONE,
            KeyEventKind::Press,
        );
        let space_release = KeyEvent::new_with_kind(
            KeyCode::Char(' '),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );

        // Arm and start timer
        handle_key(
            space_press,
            t0,
            &mut timer,
            &scramble_engine,
            &mut current_scramble,
            &history_file,
            &mut initial_upgrade_pending,
        );
        handle_key(
            space_release,
            t0 + Duration::from_millis(10),
            &mut timer,
            &scramble_engine,
            &mut current_scramble,
            &history_file,
            &mut initial_upgrade_pending,
        );
        assert!(timer.is_running());

        // Stop timer after 1s -> solve recorded with initial scramble, new scramble generated immediately
        handle_key(
            space_press,
            t0 + Duration::from_secs(1),
            &mut timer,
            &scramble_engine,
            &mut current_scramble,
            &history_file,
            &mut initial_upgrade_pending,
        );

        assert!(!timer.is_running());
        assert!(!initial_upgrade_pending);
        assert_eq!(timer.solves.len(), 1);
        assert_eq!(timer.solves[0].scramble, initial_scramble_text);
        assert_ne!(current_scramble.text, initial_scramble_text);
    }
}
