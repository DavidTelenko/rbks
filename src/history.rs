use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::timer::{format_time_ms, Penalty, Solve};

#[derive(Debug, Serialize, Deserialize)]
struct StoredSolve {
    timestamp: String,
    time_ms: u64,
    display: String,
    penalty: Penalty,
    scramble: String,
}

/// Returns the standard OS-specific path for `rbks` solve history:
/// - Windows: `%APPDATA%\rbks\history.json`
/// - macOS: `~/Library/Application Support/rbks/history.json`
/// - Linux/Unix: `$XDG_DATA_HOME/rbks/history.json` or `~/.local/share/rbks/history.json`
pub fn history_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from);

    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library").join("Application Support"));

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
        });

    base.map(|dir| dir.join("rbks").join("history.json"))
}

/// Loads saved solves from the given JSON file. Returns an empty vec if the file does not exist.
pub fn load_from(path: &Path) -> io::Result<Vec<Solve>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(path)?;
    let stored: Vec<StoredSolve> = serde_json::from_str(&content)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    Ok(stored
        .into_iter()
        .map(|s| Solve {
            raw_ms: s.time_ms,
            penalty: s.penalty,
            scramble: s.scramble,
            timestamp: s.timestamp,
        })
        .collect())
}

/// Saves solves as pretty-printed human-readable JSON to the given path.
pub fn save_to(path: &Path, solves: &[Solve]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let stored: Vec<StoredSolve> = solves
        .iter()
        .map(|s| StoredSolve {
            timestamp: s.timestamp.clone(),
            time_ms: s.raw_ms,
            display: match s.penalty {
                Penalty::None => format_time_ms(s.raw_ms),
                Penalty::Plus2 => format!("{}+", format_time_ms(s.raw_ms + 2000)),
                Penalty::Dnf => "DNF".to_string(),
            },
            penalty: s.penalty,
            scramble: s.scramble.clone(),
        })
        .collect();

    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    fs::write(path, format!("{json}\n"))
}

/// Formats the current UTC time as an ISO-8601 string (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn now_utc_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_unix_secs_iso8601(secs)
}

fn format_unix_secs_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Civil date from Unix epoch days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };

    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_epoch_and_known_date_format_correctly() {
        assert_eq!(format_unix_secs_iso8601(0), "1970-01-01T00:00:00Z");
        // 2024-02-29T12:34:56Z (leap day)
        assert_eq!(
            format_unix_secs_iso8601(1_709_210_096),
            "2024-02-29T12:34:56Z"
        );
    }

    #[test]
    fn save_and_load_roundtrip_human_readable_json() {
        let dir = std::env::temp_dir().join(format!("rbks_test_{}", std::process::id()));
        let path = dir.join("history.json");

        let solves = vec![
            Solve {
                raw_ms: 12_340,
                penalty: Penalty::None,
                scramble: "R U R' U'".to_string(),
                timestamp: "2026-12-15T05:00:00Z".to_string(),
            },
            Solve {
                raw_ms: 9_870,
                penalty: Penalty::Plus2,
                scramble: "F2 D' L U2".to_string(),
                timestamp: "2026-12-15T05:01:00Z".to_string(),
            },
        ];

        save_to(&path, &solves).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"display\": \"12.34\""));
        assert!(raw.contains("\"display\": \"11.87+\""));
        assert!(raw.contains("\"scramble\": \"R U R' U'\""));

        let loaded = load_from(&path).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].raw_ms, 12_340);
        assert_eq!(loaded[0].penalty, Penalty::None);
        assert_eq!(loaded[1].raw_ms, 9_870);
        assert_eq!(loaded[1].penalty, Penalty::Plus2);
        assert_eq!(loaded[1].scramble, "F2 D' L U2");

        let _ = fs::remove_dir_all(&dir);
    }
}
