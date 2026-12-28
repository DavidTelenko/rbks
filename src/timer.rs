use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::history::now_utc_iso8601;

/// csTimer-compatible freeze time presets in milliseconds (`preTime` in `timer.js`).
pub const FREEZE_PRESETS_MS: [u64; 4] = [0, 300, 550, 1000];
/// Minimum time after timer start before a key press can stop it (`timer.js`: 200ms).
const STOP_DEBOUNCE: Duration = Duration::from_millis(200);
/// Cooldown after stopping before Space can arm the next solve (`timer.js`: 500ms).
const RESTART_COOLDOWN: Duration = Duration::from_millis(500);
/// Fallback mode (no key-release events): max wait for the first OS key-repeat before
/// assuming a Space tap was released early.
const INITIAL_REPEAT_TIMEOUT: Duration = Duration::from_millis(750);
/// Fallback mode (no key-release events): gap after the last Space key-repeat event
/// before treating Space as released.
const REPEAT_RELEASE_TIMEOUT: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Penalty {
    None,
    Plus2,
    Dnf,
}

#[derive(Debug, Clone)]
pub struct Solve {
    pub raw_ms: u64,
    pub penalty: Penalty,
    pub scramble: String,
    pub timestamp: String,
}

impl Solve {
    /// Effective time in milliseconds (`None` if DNF).
    pub fn effective_ms(&self) -> Option<u64> {
        match self.penalty {
            Penalty::None => Some(self.raw_ms),
            Penalty::Plus2 => Some(self.raw_ms + 2000),
            Penalty::Dnf => None,
        }
    }

    pub fn display_string(&self) -> String {
        match self.penalty {
            Penalty::None => format_time_ms(self.raw_ms),
            Penalty::Plus2 => format!("{}+", format_time_ms(self.raw_ms + 2000)),
            Penalty::Dnf => "DNF".to_string(),
        }
    }
}

/// Timer state machine modeled after csTimer's `keyboardTimer` (`src/js/timer.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerPhase {
    /// Waiting for user to hold Space.
    Idle,
    /// Space is being held down; waiting for `freeze_ms` to elapse (shown in Red).
    Holding { since: Instant },
    /// Space has been held long enough; ready to start on release (shown in Green, `0.00`).
    Ready,
    /// Solve in progress (stops on any key press).
    Running { started_at: Instant },
    /// Solve was stopped with Space; waiting for Space release before returning to Idle.
    StoppedHoldingSpace,
}

/// Outcome returned when a key event stops a running solve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveCompleted {
    pub raw_ms: u64,
    pub penalty: Penalty,
}

pub struct Timer {
    pub phase: TimerPhase,
    pub freeze_index: usize,
    pub supports_key_release: bool,
    pub last_display_ms: u64,
    pub last_penalty: Penalty,
    pub solves: Vec<Solve>,
    last_start: Option<Instant>,
    last_stop: Option<Instant>,
    last_space_event: Option<Instant>,
    saw_space_repeat: bool,
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

impl Timer {
    pub fn new() -> Self {
        Self::with_solves(Vec::new())
    }

    pub fn with_solves(solves: Vec<Solve>) -> Self {
        let (last_display_ms, last_penalty) = solves
            .last()
            .map(|s| (s.raw_ms, s.penalty))
            .unwrap_or((0, Penalty::None));
        Self {
            phase: TimerPhase::Idle,
            freeze_index: 1, // 300ms default, matching csTimer's default `preTime`
            supports_key_release: true,
            last_display_ms,
            last_penalty,
            solves,
            last_start: None,
            last_stop: None,
            last_space_event: None,
            saw_space_repeat: false,
        }
    }

    pub fn freeze_duration(&self) -> Duration {
        Duration::from_millis(FREEZE_PRESETS_MS[self.freeze_index])
    }

    pub fn freeze_ms(&self) -> u64 {
        FREEZE_PRESETS_MS[self.freeze_index]
    }

    pub fn cycle_freeze_time(&mut self) {
        self.freeze_index = (self.freeze_index + 1) % FREEZE_PRESETS_MS.len();
    }

    pub fn is_running(&self) -> bool {
        matches!(self.phase, TimerPhase::Running { .. })
    }

    /// Periodic tick to promote `Holding` -> `Ready` once freeze time elapses,
    /// and (when the terminal lacks native key-release events) infer Space release
    /// from the absence of OS key-repeat events.
    pub fn tick(&mut self, now: Instant) {
        if self.supports_key_release {
            if let TimerPhase::Holding { since } = self.phase
                && now.saturating_duration_since(since) >= self.freeze_duration()
            {
                self.phase = TimerPhase::Ready;
            }
            return;
        }

        match self.phase {
            TimerPhase::Holding { since } => {
                if self.saw_space_repeat {
                    if let Some(last) = self.last_space_event
                        && now.saturating_duration_since(last) >= REPEAT_RELEASE_TIMEOUT
                    {
                        self.phase = TimerPhase::Idle;
                    } else if now.saturating_duration_since(since) >= self.freeze_duration() {
                        self.phase = TimerPhase::Ready;
                    }
                } else if now.saturating_duration_since(since) >= INITIAL_REPEAT_TIMEOUT {
                    self.phase = TimerPhase::Idle;
                }
            }
            TimerPhase::Ready => {
                if let Some(last) = self.last_space_event
                    && now.saturating_duration_since(last) >= REPEAT_RELEASE_TIMEOUT
                {
                    self.start_running(now);
                }
            }
            _ => {}
        }
    }

    fn start_running(&mut self, now: Instant) {
        self.last_start = Some(now);
        self.last_penalty = Penalty::None;
        self.phase = TimerPhase::Running { started_at: now };
    }

    /// Handle a Space key press (initial `Press`, or OS key-repeat `Press` in fallback mode).
    pub fn on_space_down(
        &mut self,
        now: Instant,
        current_scramble: &str,
    ) -> Option<SolveCompleted> {
        if matches!(self.phase, TimerPhase::Running { .. }) {
            return self.stop_running(now, true, false, current_scramble);
        }

        if self.phase == TimerPhase::Idle {
            if let Some(stopped) = self.last_stop
                && now.saturating_duration_since(stopped) < RESTART_COOLDOWN
            {
                return None;
            }
            if self.supports_key_release && self.freeze_ms() == 0 {
                self.phase = TimerPhase::Ready;
            } else {
                self.last_space_event = Some(now);
                self.saw_space_repeat = false;
                self.phase = TimerPhase::Holding { since: now };
            }
            return None;
        }

        // In terminals without native key-release events, OS key-repeat arrives as Press events
        // while Space is held down. Use them to confirm the hold and keep Ready alive until release.
        if !self.supports_key_release
            && matches!(self.phase, TimerPhase::Holding { .. } | TimerPhase::Ready)
        {
            self.last_space_event = Some(now);
            self.saw_space_repeat = true;
            if let TimerPhase::Holding { since } = self.phase
                && now.saturating_duration_since(since) >= self.freeze_duration()
            {
                self.phase = TimerPhase::Ready;
            }
        }
        None
    }

    /// Handle a Space key release (`KeyEventKind::Release`).
    pub fn on_space_up(&mut self, now: Instant) {
        self.tick(now);
        match self.phase {
            TimerPhase::Ready => {
                self.start_running(now);
            }
            TimerPhase::Holding { .. } => {
                // Released too early — cancel and return to Idle.
                self.phase = TimerPhase::Idle;
            }
            TimerPhase::StoppedHoldingSpace => {
                self.phase = TimerPhase::Idle;
            }
            TimerPhase::Idle | TimerPhase::Running { .. } => {}
        }
    }

    /// Handle any non-Space key press.
    /// When running, ANY key stops the timer (Esc marks DNF, matching csTimer).
    /// When holding/ready, Esc cancels back to Idle.
    pub fn on_other_key_down(
        &mut self,
        now: Instant,
        is_esc: bool,
        current_scramble: &str,
    ) -> Option<SolveCompleted> {
        match self.phase {
            TimerPhase::Running { .. } => self.stop_running(now, false, is_esc, current_scramble),
            TimerPhase::Holding { .. } | TimerPhase::Ready if is_esc => {
                self.phase = TimerPhase::Idle;
                None
            }
            _ => None,
        }
    }

    fn stop_running(
        &mut self,
        now: Instant,
        is_space: bool,
        is_esc: bool,
        current_scramble: &str,
    ) -> Option<SolveCompleted> {
        let TimerPhase::Running { started_at } = self.phase else {
            return None;
        };
        if let Some(last_start) = self.last_start
            && now.saturating_duration_since(last_start) < STOP_DEBOUNCE
        {
            return None;
        }

        let elapsed_ms = now.saturating_duration_since(started_at).as_millis() as u64;
        let penalty = if is_esc { Penalty::Dnf } else { Penalty::None };

        self.last_stop = Some(now);
        self.last_display_ms = elapsed_ms;
        self.last_penalty = penalty;
        self.phase = if is_space && self.supports_key_release {
            TimerPhase::StoppedHoldingSpace
        } else {
            TimerPhase::Idle
        };

        self.solves.push(Solve {
            raw_ms: elapsed_ms,
            penalty,
            scramble: current_scramble.to_string(),
            timestamp: now_utc_iso8601(),
        });

        Some(SolveCompleted {
            raw_ms: elapsed_ms,
            penalty,
        })
    }

    /// Returns the string to show on the main timer display.
    pub fn display_text(&self, now: Instant) -> String {
        match self.phase {
            TimerPhase::Ready => format_time_ms(0),
            TimerPhase::Running { started_at } => {
                let ms = now.saturating_duration_since(started_at).as_millis() as u64;
                format_time_ms(ms)
            }
            TimerPhase::Idle | TimerPhase::Holding { .. } | TimerPhase::StoppedHoldingSpace => {
                match self.last_penalty {
                    Penalty::None => format_time_ms(self.last_display_ms),
                    Penalty::Plus2 => format!("{}+", format_time_ms(self.last_display_ms + 2000)),
                    Penalty::Dnf => "DNF".to_string(),
                }
            }
        }
    }

    /// Toggle +2 penalty on the most recent solve.
    pub fn toggle_last_plus2(&mut self) {
        if let Some(last) = self.solves.last_mut() {
            last.penalty = match last.penalty {
                Penalty::Plus2 => Penalty::None,
                _ => Penalty::Plus2,
            };
            self.last_penalty = last.penalty;
            self.last_display_ms = last.raw_ms;
        }
    }

    /// Toggle DNF penalty on the most recent solve.
    pub fn toggle_last_dnf(&mut self) {
        if let Some(last) = self.solves.last_mut() {
            last.penalty = match last.penalty {
                Penalty::Dnf => Penalty::None,
                _ => Penalty::Dnf,
            };
            self.last_penalty = last.penalty;
            self.last_display_ms = last.raw_ms;
        }
    }

    /// Delete the most recent solve.
    pub fn delete_last(&mut self) {
        self.solves.pop();
        if let Some(last) = self.solves.last() {
            self.last_display_ms = last.raw_ms;
            self.last_penalty = last.penalty;
        } else {
            self.last_display_ms = 0;
            self.last_penalty = Penalty::None;
        }
    }

    /// Best single effective time in the session.
    pub fn best(&self) -> Option<u64> {
        self.solves.iter().filter_map(Solve::effective_ms).min()
    }

    /// Arithmetic mean of all non-DNF solves in the session.
    pub fn mean(&self) -> Option<u64> {
        let valid: Vec<u64> = self.solves.iter().filter_map(Solve::effective_ms).collect();
        if valid.is_empty() {
            return None;
        }
        Some(valid.iter().sum::<u64>() / valid.len() as u64)
    }

    /// WCA trimmed average of the last `n` solves (drops 1 best and 1 worst for n=5 or n=12).
    /// Returns `None` if fewer than `n` solves exist; returns `Some(None)` if DNF (2+ DNFs).
    pub fn current_ao(&self, n: usize) -> Option<Option<u64>> {
        if self.solves.len() < n || n < 3 {
            return None;
        }
        let slice = &self.solves[self.solves.len() - n..];
        let mut dnf_count = 0usize;
        let mut times = Vec::with_capacity(n);
        for s in slice {
            match s.effective_ms() {
                Some(ms) => times.push(ms),
                None => dnf_count += 1,
            }
        }
        if dnf_count >= 2 {
            return Some(None);
        }
        times.sort_unstable();
        // Drop fastest (index 0) and slowest (either the 1 DNF or the last element).
        let trimmed = if dnf_count == 1 {
            &times[1..]
        } else {
            &times[1..times.len() - 1]
        };
        let avg = trimmed.iter().sum::<u64>() / trimmed.len() as u64;
        Some(Some(avg))
    }
}

/// Formats milliseconds in csTimer's default `X.XX` or `M:SS.XX` format.
pub fn format_time_ms(ms: u64) -> String {
    let centis = (ms / 10) % 100;
    let total_secs = ms / 1000;
    let secs = total_secs % 60;
    let mins = total_secs / 60;
    if mins > 0 {
        format!("{mins}:{secs:02}.{centis:02}")
    } else {
        format!("{secs}.{centis:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_space_ready_and_release_starts_timer() {
        let mut timer = Timer::new();
        let t0 = Instant::now();

        // Press Space -> Holding
        assert!(timer.on_space_down(t0, "R U R'").is_none());
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));

        // Before 300ms -> still Holding
        timer.tick(t0 + Duration::from_millis(200));
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));

        // At 300ms -> Ready
        timer.tick(t0 + Duration::from_millis(300));
        assert_eq!(timer.phase, TimerPhase::Ready);
        assert_eq!(timer.display_text(t0 + Duration::from_millis(300)), "0.00");

        // Release Space -> Running
        let t_start = t0 + Duration::from_millis(350);
        timer.on_space_up(t_start);
        assert!(timer.is_running());

        // Any key press after 200ms stops timer
        let t_stop = t_start + Duration::from_millis(1234);
        let done = timer.on_other_key_down(t_stop, false, "R U R'").unwrap();
        assert_eq!(done.raw_ms, 1234);
        assert_eq!(done.penalty, Penalty::None);
        assert_eq!(timer.phase, TimerPhase::Idle);
        assert_eq!(timer.solves.len(), 1);
    }

    #[test]
    fn early_release_cancels_hold() {
        let mut timer = Timer::new();
        let t0 = Instant::now();
        timer.on_space_down(t0, "R");
        timer.tick(t0 + Duration::from_millis(100));
        timer.on_space_up(t0 + Duration::from_millis(120));
        assert_eq!(timer.phase, TimerPhase::Idle);
    }

    #[test]
    fn stop_with_space_waits_for_release() {
        let mut timer = Timer::new();
        timer.freeze_index = 0; // 0ms freeze
        let t0 = Instant::now();
        timer.on_space_down(t0, "R");
        assert_eq!(timer.phase, TimerPhase::Ready);
        timer.on_space_up(t0 + Duration::from_millis(10));
        assert!(timer.is_running());

        // Stop with Space
        let t_stop = t0 + Duration::from_millis(500);
        assert!(timer.on_space_down(t_stop, "R").is_some());
        assert_eq!(timer.phase, TimerPhase::StoppedHoldingSpace);

        // Release Space -> Idle
        timer.on_space_up(t_stop + Duration::from_millis(50));
        assert_eq!(timer.phase, TimerPhase::Idle);
    }

    #[test]
    fn ao5_trims_best_and_worst_and_handles_dnf() {
        let mut timer = Timer::new();
        for ms in [10_000, 12_000, 11_000, 15_000, 13_000] {
            timer.solves.push(Solve {
                raw_ms: ms,
                penalty: Penalty::None,
                scramble: String::new(),
                timestamp: String::new(),
            });
        }
        // Sorted: 10, 11, 12, 13, 15 -> trimmed: (11 + 12 + 13) / 3 = 12_000
        assert_eq!(timer.current_ao(5), Some(Some(12_000)));

        // Replace one with DNF -> drops 10_000 and DNF -> (11 + 12 + 15) / 3
        timer.solves[4].penalty = Penalty::Dnf;
        assert_eq!(
            timer.current_ao(5),
            Some(Some((11_000 + 12_000 + 15_000) / 3))
        );

        // Two DNFs -> Ao5 is DNF
        timer.solves[3].penalty = Penalty::Dnf;
        assert_eq!(timer.current_ao(5), Some(None));
    }

    #[test]
    fn release_after_freeze_without_intermediate_tick_starts_timer() {
        let mut timer = Timer::new();
        let t0 = Instant::now();
        timer.on_space_down(t0, "R");
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));

        // Release after 300ms freeze without a prior tick() call -> should still start.
        timer.on_space_up(t0 + Duration::from_millis(305));
        assert!(timer.is_running());
    }

    #[test]
    fn without_key_release_support_hold_prepare_release_starts_and_any_key_stops() {
        let mut timer = Timer::new();
        timer.supports_key_release = false;
        let t0 = Instant::now();

        // Press Space -> Holding (preparing)
        assert!(timer.on_space_down(t0, "R U R'").is_none());
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));

        // At 300ms (before first OS key-repeat) -> still Holding
        timer.tick(t0 + Duration::from_millis(300));
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));

        // OS key-repeat arrives at 500ms (>= 300ms freeze) -> Ready
        let t_rep1 = t0 + Duration::from_millis(500);
        timer.on_space_down(t_rep1, "R U R'");
        assert_eq!(timer.phase, TimerPhase::Ready);

        // Continued repeats keep it Ready while held
        let t_rep2 = t_rep1 + Duration::from_millis(30);
        timer.on_space_down(t_rep2, "R U R'");
        timer.tick(t_rep2 + Duration::from_millis(50));
        assert_eq!(timer.phase, TimerPhase::Ready);

        // User releases Space -> repeats stop -> after REPEAT_RELEASE_TIMEOUT, timer starts
        let t_start = t_rep2 + REPEAT_RELEASE_TIMEOUT;
        timer.tick(t_start);
        assert!(timer.is_running());

        // Smash any key after STOP_DEBOUNCE -> stops immediately and returns to Idle
        let t_stop = t_start + Duration::from_millis(500);
        let done = timer.on_other_key_down(t_stop, false, "R U R'").unwrap();
        assert_eq!(done.raw_ms, 500);
        assert_eq!(timer.phase, TimerPhase::Idle);
    }

    #[test]
    fn without_key_release_support_brief_tap_cancels_back_to_idle() {
        let mut timer = Timer::new();
        timer.supports_key_release = false;
        let t0 = Instant::now();

        // Brief Space tap with no OS repeats -> cancels back to Idle after INITIAL_REPEAT_TIMEOUT
        timer.on_space_down(t0, "R");
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));
        timer.tick(t0 + INITIAL_REPEAT_TIMEOUT);
        assert_eq!(timer.phase, TimerPhase::Idle);
    }

    #[test]
    fn without_key_release_support_early_release_during_long_freeze_cancels() {
        let mut timer = Timer::new();
        timer.supports_key_release = false;
        timer.freeze_index = 3; // 1000ms freeze
        let t0 = Instant::now();

        timer.on_space_down(t0, "R");
        // OS repeat arrives at 500ms, still below 1000ms freeze -> stays Holding
        let t_rep = t0 + Duration::from_millis(500);
        timer.on_space_down(t_rep, "R");
        assert!(matches!(timer.phase, TimerPhase::Holding { .. }));

        // User releases before 1000ms -> after REPEAT_RELEASE_TIMEOUT, cancels to Idle
        timer.tick(t_rep + REPEAT_RELEASE_TIMEOUT);
        assert_eq!(timer.phase, TimerPhase::Idle);
    }

    #[test]
    fn time_formatting() {
        assert_eq!(format_time_ms(0), "0.00");
        assert_eq!(format_time_ms(9_456), "9.45");
        assert_eq!(format_time_ms(65_080), "1:05.08");
    }
}
