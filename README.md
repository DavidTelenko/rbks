# rbks

A full-screen terminal Rubik's Cube timer and scramble manager written in Rust, inspired by [csTimer](https://cstimer.net/).

## Features

- **Full-screen TUI** — Runs in the alternate screen buffer with distraction-free mode while solving.
- **csTimer-style Timer** — Hold `Space` to arm (turns red while holding, green at `0.00` when ready), release `Space` to start, and press **any key** to stop (`Esc` stops as DNF). Configurable freeze time presets (`0ms`, `300ms`, `550ms`, `1000ms`).
- **Canonical 3×3×3 WCA Random-State Scrambles** — Uses Kociemba's two-phase algorithm (`kewb`) on a background thread with cached lookup tables for instant scramble generation.
- **Unwrapped 2D Scramble Preview** — Displays the post-scramble 3×3×3 cube net (`U`, `L F R B`, `D`) in standard WCA colors (White on U, Green on F).
- **Session Statistics & Persistent History** — Tracks Best, Mean, Ao5, and Ao12, and automatically saves solves in human-readable JSON in your standard OS data directory:
  - **Windows**: `%APPDATA%\rbks\history.json`
  - **macOS**: `~/Library/Application Support/rbks/history.json`
  - **Linux**: `$XDG_DATA_HOME/rbks/history.json` (or `~/.local/share/rbks/history.json`)

## Building & Running

Requires [Rust](https://www.rust-lang.org/tools/install) (edition 2024).

```bash
cargo run --release
```

Or build the release binary:

```bash
cargo build --release
```

## Controls

| Key | Action |
| --- | --- |
| `Space` (hold → release) | Arm and start timer |
| Any key (while running) | Stop timer |
| `Esc` (while running) | Stop timer as DNF |
| `n` | Generate new scramble |
| `2` | Toggle `+2` penalty on last solve |
| `d` | Toggle `DNF` on last solve |
| `x` / `Del` / `Backspace` | Delete last solve |
| `f` | Cycle freeze time (`0 / 300 / 550 / 1000ms`) |
| `q` / `Ctrl+C` | Quit |

## Running Tests

```bash
cargo test --release
```
