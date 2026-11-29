//! `Restager.ini` next to the DLL: optional debugging switches, all off by default.
//!
//! ```ini
//! [debug]
//! log = false
//! events_log = false
//! code_dumps = false
//! ```
//!
//! Unknown keys, sections and malformed lines are ignored; a missing file means defaults.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Write `restager.log` (what the mod did and why).
    pub log: bool,
    /// Write `restager_events.log` (Nightlord writes and crash-time exceptions).
    pub events_log: bool,
    /// Research mode: code dumps, game-object diffs and the map-read observer.
    /// Slows match start.
    pub code_dumps: bool,
}

pub const FILE_NAME: &str = "Restager.ini";

pub const DEFAULT_FILE: &str = "\
; Restager settings. Set an option to true to enable it.
[debug]
; restager.log: what the mod did and why
log = false
; restager_events.log: Nightlord writes and errors, written even during a crash
events_log = false
; code_dumps folder plus extra research logging; makes match start slower
code_dumps = false
";

fn flag(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Config::default();
        for line in text.lines() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.is_empty()
                || line.starts_with(';')
                || line.starts_with('#')
                || line.starts_with('[')
            {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.split([';', '#']).next().unwrap_or("");
            let Some(b) = flag(v) else { continue };
            match k.trim().to_ascii_lowercase().as_str() {
                "log" => c.log = b,
                "events_log" => c.events_log = b,
                "code_dumps" => c.code_dumps = b,
                _ => {}
            }
        }
        c
    }

    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read(path)
            .ok()
            .filter(|b| b.len() <= 64 * 1024)
            .map(|b| Self::parse(&String::from_utf8_lossy(&b)))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off() {
        assert_eq!(Config::parse(""), Config::default());
        assert_eq!(Config::parse(DEFAULT_FILE), Config::default());
    }

    #[test]
    fn parses_flags_comments_and_case() {
        let c = Config::parse(
            "\u{feff}[debug]\nLog = TRUE ; on\nevents_log=1\n# code_dumps = true\nbogus\n",
        );
        assert_eq!(
            c,
            Config {
                log: true,
                events_log: true,
                code_dumps: false
            }
        );
        let c = Config::parse("code_dumps = yes\nlog = maybe\n");
        assert_eq!(
            c,
            Config {
                log: false,
                events_log: false,
                code_dumps: true
            }
        );
    }
}
