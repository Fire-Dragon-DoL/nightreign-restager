//! Expedition lifecycle: when the override may change, and when to record.
//!
//! Pure logic, driven by the worker thread once per tick with the observed phase
//! and the pattern rows the game has read since the previous tick.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// No local player object: title screen or a loading screen.
    NoPlayer,
    /// Local player in the Roundtable Hold (team type 1).
    Roundtable,
    /// Local player in an expedition (team type 2).
    Expedition,
    /// A player object with an unexpected team type.
    Other,
}

/// How long after entering an expedition the pattern reads are still collected.
pub const SETTLE_MS: u64 = 45_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Exactly one pattern was read: this is the expedition's map.
    Identified(i32),
    /// Nothing was read in the window (for example a resumed session).
    NotObserved,
    /// Several different patterns were read; refuse to guess.
    Ambiguous(BTreeMap<i32, u32>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub outcome: Outcome,
    /// The website ID that was being applied when the expedition started, if any.
    pub requested: Option<String>,
}

/// A source table that saw exactly one pattern identifies the map, provided every
/// such source agrees. Sources that saw many patterns (bulk scans) carry no signal.
fn decide(hits: &BTreeMap<u8, BTreeMap<i32, u32>>) -> Outcome {
    let singles: std::collections::BTreeSet<i32> = hits
        .values()
        .filter(|m| m.len() == 1)
        .flat_map(|m| m.keys().copied())
        .collect();
    if singles.len() == 1 {
        return Outcome::Identified(*singles.iter().next().unwrap_or(&-1));
    }
    let mut all = BTreeMap::new();
    for m in hits.values() {
        for (&p, &n) in m {
            *all.entry(p).or_insert(0) += n;
        }
    }
    if all.is_empty() {
        Outcome::NotObserved
    } else {
        Outcome::Ambiguous(all)
    }
}

#[derive(Debug, Default)]
pub struct Session {
    stable: Option<Phase>,
    /// Reads per source table: source -> pattern -> count.
    hits: BTreeMap<u8, BTreeMap<i32, u32>>,
    entered_expedition_at: Option<u64>,
    decided: bool,
    requested_at_departure: Option<String>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// May the param override be applied, changed or removed right now?
    /// Only in the Roundtable, or before the first world has ever loaded.
    pub fn may_mutate(&self, phase: Phase) -> bool {
        match phase {
            Phase::Roundtable => true,
            Phase::NoPlayer => self.stable.is_none(),
            Phase::Expedition | Phase::Other => false,
        }
    }

    /// Feed one tick. `applied` is the website ID whose override is currently
    /// in the game's memory (None when the game data is untouched).
    pub fn tick(
        &mut self,
        now_ms: u64,
        phase: Phase,
        pattern_reads: &[(u8, i32)],
        applied: Option<&str>,
    ) -> Option<Decision> {
        if phase == Phase::Roundtable && self.stable != Some(Phase::Roundtable) {
            // A new departure cycle starts: forget everything from before.
            self.hits.clear();
            self.entered_expedition_at = None;
            self.decided = false;
        }
        if !self.decided {
            for &(src, p) in pattern_reads {
                *self.hits.entry(src).or_default().entry(p).or_default() += 1;
            }
        }
        match phase {
            Phase::Roundtable => {
                self.stable = Some(Phase::Roundtable);
                self.requested_at_departure = applied.map(str::to_owned);
                None
            }
            Phase::Expedition => {
                if self.stable != Some(Phase::Expedition) {
                    self.stable = Some(Phase::Expedition);
                    self.entered_expedition_at = Some(now_ms);
                    self.decided = false;
                }
                let since = now_ms.saturating_sub(self.entered_expedition_at.unwrap_or(now_ms));
                if self.decided || since < SETTLE_MS {
                    return None;
                }
                self.decided = true;
                let outcome = decide(&self.hits);
                Some(Decision {
                    outcome,
                    requested: self.requested_at_departure.clone(),
                })
            }
            Phase::NoPlayer | Phase::Other => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Phase::*;

    #[test]
    fn identifies_one_pattern_per_expedition() {
        let mut s = Session::new();
        assert!(s.may_mutate(NoPlayer));
        assert_eq!(s.tick(0, Roundtable, &[], Some("123")), None);
        assert!(s.may_mutate(Roundtable));
        assert_eq!(
            s.tick(1000, Roundtable, &[(0, 123), (0, 123)], Some("123")),
            None
        );
        assert_eq!(s.tick(2000, NoPlayer, &[(0, 123)], Some("123")), None);
        assert!(!s.may_mutate(NoPlayer));
        assert_eq!(s.tick(3000, Expedition, &[(0, 123)], None), None);
        assert!(!s.may_mutate(Expedition));
        let d = s.tick(3000 + SETTLE_MS, Expedition, &[], None).unwrap();
        assert_eq!(
            d,
            Decision {
                outcome: Outcome::Identified(123),
                requested: Some("123".into())
            }
        );
        // Only once per expedition, and later reads are ignored.
        assert_eq!(s.tick(9_000_000, Expedition, &[(0, 5)], None), None);
    }

    #[test]
    fn next_departure_starts_clean() {
        let mut s = Session::new();
        s.tick(0, Roundtable, &[(0, 7)], None);
        s.tick(1, Expedition, &[], None);
        s.tick(1 + SETTLE_MS, Expedition, &[], None).unwrap();
        // Back in the Roundtable; the input file was removed meanwhile.
        s.tick(100_000, NoPlayer, &[], None);
        s.tick(200_000, Roundtable, &[], None);
        s.tick(200_001, Expedition, &[(0, 42)], None);
        let d = s.tick(200_001 + SETTLE_MS, Expedition, &[], None).unwrap();
        assert_eq!(
            d,
            Decision {
                outcome: Outcome::Identified(42),
                requested: None
            }
        );
    }

    #[test]
    fn refuses_to_guess() {
        let mut s = Session::new();
        s.tick(0, Roundtable, &[(0, 1), (0, 2), (0, 2)], None);
        s.tick(1, Expedition, &[], None);
        match s
            .tick(1 + SETTLE_MS, Expedition, &[], None)
            .unwrap()
            .outcome
        {
            Outcome::Ambiguous(m) => {
                assert_eq!(m.into_iter().collect::<Vec<_>>(), vec![(1, 1), (2, 2)])
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn single_pattern_source_wins_over_bulk_scans() {
        let mut s = Session::new();
        // Source 1 scans many patterns, source 2 reads only the drawn one.
        s.tick(
            0,
            Roundtable,
            &[(1, 1), (1, 2), (1, 3), (2, 2), (2, 2)],
            None,
        );
        s.tick(1, Expedition, &[], None);
        assert_eq!(
            s.tick(1 + SETTLE_MS, Expedition, &[], None)
                .unwrap()
                .outcome,
            Outcome::Identified(2)
        );
        // Two single-pattern sources that disagree are ambiguous.
        let mut s = Session::new();
        s.tick(0, Roundtable, &[(1, 5), (2, 6)], None);
        s.tick(1, Expedition, &[], None);
        assert!(matches!(
            s.tick(1 + SETTLE_MS, Expedition, &[], None)
                .unwrap()
                .outcome,
            Outcome::Ambiguous(_)
        ));
    }

    #[test]
    fn resume_without_reads_is_not_observed() {
        let mut s = Session::new();
        s.tick(0, NoPlayer, &[], None);
        s.tick(1, Expedition, &[], None);
        let d = s.tick(1 + SETTLE_MS, Expedition, &[], None).unwrap();
        assert_eq!(d.outcome, Outcome::NotObserved);
    }

    #[test]
    fn cancelled_departure_keeps_collecting_until_a_real_expedition() {
        let mut s = Session::new();
        s.tick(0, Roundtable, &[], Some("010"));
        // Matchmaking cancelled: still Roundtable, the request changed.
        s.tick(10, Roundtable, &[], Some("011"));
        s.tick(20, Expedition, &[(0, 11)], None);
        let d = s.tick(20 + SETTLE_MS, Expedition, &[], None).unwrap();
        assert_eq!(d.requested.as_deref(), Some("011"));
    }

    #[test]
    fn other_team_types_freeze_mutation() {
        let mut s = Session::new();
        s.tick(0, Roundtable, &[], None);
        assert!(!s.may_mutate(Other));
        assert_eq!(s.tick(1, Other, &[], None), None);
    }
}
