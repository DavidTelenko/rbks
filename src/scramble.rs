use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;

use kewb::generators::generate_random_state;
use kewb::scramble::scramble_from_state;
use kewb::{CubieCube, DataTable, Move, Solver};
use rand::Rng;

use crate::cube::CubeState;

/// A generated 3x3x3 scramble along with its precomputed post-scramble cube state.
#[derive(Debug, Clone)]
pub struct Scramble {
    pub text: String,
    pub cube: CubeState,
    /// True when produced by the WCA Kociemba two-phase random-state solver;
    /// false only during initial table warm-up fallback.
    pub is_random_state: bool,
}

/// Asynchronous canonical 3x3x3 WCA random-state scramble generator.
///
/// Mirrors csTimer's `scramble_333_edit.js` (Kociemba two-phase solver):
/// - Generates a uniformly random valid 3x3 cubie state
/// - Solves it with Kociemba's two-phase algorithm (max length 23, min > 3)
/// - Keeps a small buffer of scrambles ready on a background thread so UI
///   transitions after a solve are instantaneous.
pub struct ScrambleEngine {
    rx: Receiver<Scramble>,
}

impl ScrambleEngine {
    /// Spawns the background Kociemba solver thread and returns the engine handle.
    pub fn start() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Scramble>(6);
        thread::spawn(move || worker_loop(tx));
        Self { rx }
    }

    /// Tries to pop a pre-generated WCA random-state scramble without blocking.
    pub fn try_next(&self) -> Option<Scramble> {
        self.rx.try_recv().ok()
    }

    /// Returns the next scramble: uses a pre-generated Kociemba random-state
    /// scramble if ready, otherwise falls back to a canonical 20-move random-move
    /// scramble while the solver tables finish initializing.
    pub fn next_or_fallback(&self) -> Scramble {
        self.try_next().unwrap_or_else(generate_fallback_scramble)
    }
}

fn cache_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);

    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));

    base.map(|dir| dir.join("rbks").join("kociemba_table_v1.bin"))
}

fn load_or_build_table() -> DataTable {
    if let Some(path) = cache_path() {
        if let Ok(table) = kewb::fs::read_table(&path) {
            return table;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Build once and cache for near-instant future startups.
        if kewb::fs::write_table(&path).is_ok()
            && let Ok(table) = kewb::fs::read_table(&path)
        {
            return table;
        }
    }
    DataTable::default()
}

fn worker_loop(tx: SyncSender<Scramble>) {
    let table = load_or_build_table();
    let mut solver = Solver::new(&table, 23, None);

    loop {
        let scramble = generate_random_state_scramble(&mut solver);
        if tx.send(scramble).is_err() {
            // Main thread exited and dropped the receiver.
            break;
        }
    }
}

/// Generates a single WCA random-state 3x3x3 scramble using Kociemba's two-phase solver.
pub fn generate_random_state_scramble(solver: &mut Solver) -> Scramble {
    let solved = CubieCube::default();
    loop {
        let state = generate_random_state();
        if state == solved {
            continue;
        }
        solver.clear();
        if let Ok(moves) = scramble_from_state(state, solver) {
            // Like csTimer (`while (solution.length <= 3)`), reject trivial scrambles.
            if moves.len() <= 3 {
                continue;
            }
            let text = format_moves(&moves);
            let cube = CubeState::from_moves(&moves);
            return Scramble {
                text,
                cube,
                is_random_state: true,
            };
        }
    }
}

/// Canonical 20-move random-move 3x3x3 scramble used only during first-run table warm-up.
/// Enforces standard WCA non-redundancy rules:
/// - No two consecutive moves on the same face (e.g., `R R2`)
/// - No ABA pattern on opposite faces of the same axis (e.g., `R L R'`)
pub fn generate_fallback_scramble() -> Scramble {
    const FACES: [[Move; 3]; 6] = [
        [Move::U, Move::U2, Move::U3],
        [Move::D, Move::D2, Move::D3],
        [Move::R, Move::R2, Move::R3],
        [Move::L, Move::L2, Move::L3],
        [Move::F, Move::F2, Move::F3],
        [Move::B, Move::B2, Move::B3],
    ];

    let mut rng = rand::rng();
    let mut moves = Vec::with_capacity(20);
    let mut last_face: Option<usize> = None;
    let mut prev_face: Option<usize> = None;

    while moves.len() < 20 {
        let face = rng.random_range(0..6);
        if Some(face) == last_face {
            continue;
        }
        // Prevent opposite-axis commutation redundancy like R L R'
        if let (Some(last), Some(prev)) = (last_face, prev_face)
            && face / 2 == last / 2
            && face == prev
        {
            continue;
        }
        let turn = rng.random_range(0..3);
        moves.push(FACES[face][turn]);
        prev_face = last_face;
        last_face = Some(face);
    }

    let text = format_moves(&moves);
    let cube = CubeState::from_moves(&moves);
    Scramble {
        text,
        cube,
        is_random_state: false,
    }
}

pub fn format_moves(moves: &[Move]) -> String {
    moves
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_scramble_has_20_canonical_non_redundant_moves() {
        for _ in 0..50 {
            let scr = generate_fallback_scramble();
            let tokens: Vec<&str> = scr.text.split_whitespace().collect();
            assert_eq!(tokens.len(), 20);
            for pair in tokens.windows(2) {
                assert_ne!(
                    pair[0].chars().next(),
                    pair[1].chars().next(),
                    "consecutive moves on same face: {} {}",
                    pair[0],
                    pair[1]
                );
            }
            // Must parse back cleanly and match the computed cube state.
            let reparsed = CubeState::from_scramble(&scr.text).unwrap();
            assert_eq!(reparsed, scr.cube);
        }
    }

    #[test]
    fn random_state_scramble_engine_produces_valid_distinct_wca_scrambles() {
        let engine = ScrambleEngine::start();
        // Pull multiple consecutive scrambles to ensure the reused Kociemba solver
        // is properly reset between solves and never repeats stale solutions.
        let mut seen = std::collections::HashSet::new();
        for _ in 0..4 {
            let scr = engine
                .rx
                .recv()
                .expect("solver worker should produce a scramble");
            assert!(scr.is_random_state);
            let tokens: Vec<&str> = scr.text.split_whitespace().collect();
            assert!(
                tokens.len() > 3 && tokens.len() <= 23,
                "unexpected length: {}",
                scr.text
            );
            let reparsed = CubeState::from_scramble(&scr.text).unwrap();
            assert_eq!(reparsed, scr.cube);
            assert_ne!(scr.cube, CubeState::solved());
            assert!(
                seen.insert(scr.text.clone()),
                "duplicate scramble generated: {}",
                scr.text
            );
        }
    }
}
