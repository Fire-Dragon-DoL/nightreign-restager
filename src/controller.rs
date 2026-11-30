//! Platform-independent orchestration: reads the request, applies or restores the
//! override through a `Game` adapter, and records the observed map.

use crate::catalogue::{website_id, Catalogue};
use crate::files;
use crate::patterns::{self, Field, Plan, SetRow};
use crate::request;
use crate::session::{Decision, Outcome, Phase, Session};
use std::path::PathBuf;

/// What the controller needs from the running game.
pub trait Game {
    fn phase(&mut self) -> Phase;
    /// Current values of the loaded MapPatternSet rows, sorted by id.
    fn read_sets(&mut self) -> Option<Vec<SetRow>>;
    fn write_set(&mut self, row: usize, field: Field, value: i32) -> bool;
    /// (source table, pattern id) pairs read since the last call.
    fn drain_pattern_reads(&mut self) -> Vec<(u8, i32)>;
    /// The game's set -> pattern cache (one entry per pattern, built at boot), or None.
    fn pattern_cache(&mut self) -> Option<Vec<CacheEntry>>;
    fn write_cache_pattern(&mut self, handle: usize, pattern: i32) -> bool;
}

/// One entry of the game's set -> pattern cache. The draw picks a row (set) by
/// weight, then one of the patterns listed for that set here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheEntry {
    pub handle: usize,
    pub set: i32,
    pub pattern: i32,
}

pub const INPUT_POLL_MS: u64 = 1_000;

struct Applied {
    id: String,
    plan: Plan,
    /// Rows as they were just before the plan was written.
    baseline: Vec<SetRow>,
    /// Cache entries rewritten to the requested pattern: (handle, original pattern).
    pins: Vec<(usize, i32)>,
}

pub struct Controller {
    catalogue: Catalogue,
    session: Session,
    dir: PathBuf,
    log: Box<dyn FnMut(&str) + Send>,
    applied: Option<Applied>,
    last_poll: Option<u64>,
    last_input_note: String,
    mutation_disabled: Option<String>,
    options: request::Options,
    /// Everdark / hidden values of the current expedition, for last_seed.json.
    rolled: request::Options,
}

fn field_value(r: &SetRow, f: Field) -> i32 {
    match f {
        Field::Weight => r.weight,
        Field::Count => r.count,
        Field::Chaos => r.chaos as i32,
    }
}

impl Controller {
    pub fn new(catalogue: Catalogue, dir: PathBuf, log: Box<dyn FnMut(&str) + Send>) -> Self {
        Self {
            catalogue,
            session: Session::new(),
            dir,
            log,
            applied: None,
            last_poll: None,
            last_input_note: String::new(),
            mutation_disabled: None,
            options: request::Options::default(),
            rolled: request::Options::default(),
        }
    }

    fn log(&mut self, s: &str) {
        (self.log)(s)
    }

    /// MapPatternSet row of the override currently applied.
    pub fn requested_set(&self) -> Option<i32> {
        self.applied.as_ref().map(|a| a.plan.set_id)
    }

    /// Everdark / hidden map / hidden Nightlord choices of the active request.
    pub fn options(&self) -> request::Options {
        if self.applied.is_some() {
            self.options
        } else {
            request::Options::default()
        }
    }

    /// Record the Deep of Night values the expedition that just started uses.
    pub fn set_rolled(&mut self, o: request::Options) {
        self.rolled = o;
    }

    /// Stop changing game memory for the rest of the session (recording continues).
    pub fn disable_mutation(&mut self, game: &mut dyn Game, why: &str) {
        self.restore(game);
        self.log(&format!("selection disabled: {why}"));
        self.mutation_disabled = Some(why.to_owned());
    }

    /// Compare the live table with the catalogue once, for the log.
    pub fn report_coverage(&mut self, game: &mut dyn Game) {
        let Some(rows) = game.read_sets() else {
            self.log("coverage: MapPatternSet not readable");
            return;
        };
        let total: i32 = patterns::ranges(&rows).iter().map(|r| r.count).sum();
        let mut ok = 0;
        let mut bad = Vec::new();
        for e in self.catalogue.entries() {
            match patterns::locate(&rows, e.pattern_id()) {
                Some((i, _)) if rows[i].id == e.set => ok += 1,
                other => bad.push(format!("{}->{:?}", e.id, other.map(|(i, _)| rows[i].id))),
            }
        }
        bad.sort();
        let msg = format!(
            "coverage: {} MapPatternSet rows, {} patterns in game data, {}/{} catalogue IDs map to their expected row{}",
            rows.len(),
            total,
            ok,
            self.catalogue.len(),
            if bad.is_empty() { String::new() } else { format!("; mismatches: {}", bad.join(" ")) }
        );
        self.log(&msg);
        match game.pattern_cache() {
            None => self.log("map cache: not found yet (exact maps cannot be pinned until it is)"),
            Some(c) => {
                let bad = c
                    .iter()
                    .filter(|e| {
                        !self
                            .catalogue
                            .by_pattern(e.pattern)
                            .is_some_and(|x| x.set == e.set)
                    })
                    .count();
                self.log(&format!(
                    "map cache: {} entries, {bad} disagree with the catalogue",
                    c.len()
                ));
            }
        }
    }

    fn restore(&mut self, game: &mut dyn Game) {
        let Some(a) = self.applied.take() else { return };
        let mut failed = 0;
        for &(h, old) in a.pins.iter().rev() {
            if !game.write_cache_pattern(h, old) {
                failed += 1;
            }
        }
        for w in a.plan.writes.iter().rev() {
            let v = field_value(&a.baseline[w.row], w.field);
            if !game.write_set(w.row, w.field, v) {
                failed += 1;
            }
        }
        let msg = if failed == 0 {
            format!("override for {} removed; game data restored", a.id)
        } else {
            format!(
                "override for {} removed, but {failed} field(s) could not be restored",
                a.id
            )
        };
        self.log(&msg);
    }

    fn apply(&mut self, game: &mut dyn Game, id: &str) {
        let Some(entry) = self.catalogue.get(id).cloned() else {
            return;
        };
        let Some(rows) = game.read_sets() else {
            self.log(&format!(
                "{id}: MapPatternSet not readable; ordinary selection"
            ));
            return;
        };
        let plan = match patterns::plan(&rows, entry.pattern_id(), entry.set) {
            Ok(p) => p,
            Err(e) => {
                self.log(&format!("{id}: {e}; ordinary selection"));
                return;
            }
        };
        let mut written = Vec::new();
        for w in &plan.writes {
            if game.write_set(w.row, w.field, w.value) {
                written.push(*w);
            } else {
                // Undo what was written and give up.
                for u in written.iter().rev() {
                    let _ = game.write_set(u.row, u.field, field_value(&rows[u.row], u.field));
                }
                self.log(&format!(
                    "{id}: write to MapPatternSet failed; ordinary selection"
                ));
                return;
            }
        }
        let verify = game.read_sets();
        let expected = patterns::applied(&rows, &plan.writes);
        if verify.as_deref() != Some(&expected[..]) {
            for u in plan.writes.iter().rev() {
                let _ = game.write_set(u.row, u.field, field_value(&rows[u.row], u.field));
            }
            self.log(&format!(
                "{id}: MapPatternSet did not hold the written values; restored, ordinary selection"
            ));
            return;
        }
        let (pins, how) = match self.pin(game, entry.set, entry.pattern_id(), &[]) {
            Ok(p) => {
                let n = p.len();
                (p, format!("exact map pinned in the game's map cache ({n} entries of rows with this terrain redirected, for any Nightlord)"))
            }
            Err(e) => (
                Vec::new(),
                format!(
                    "exact map NOT pinned ({e}); the game picks 1 of {} maps in that row",
                    plan.set_size
                ),
            ),
        };
        self.log(&format!(
            "override applied: {} (MapPatternSet row {}, map {} of {}); {how}; {} weight field(s) changed",
            entry.describe(),
            plan.set_id,
            plan.index_in_set + 1,
            plan.set_size,
            plan.writes.len()
        ));
        self.applied = Some(Applied {
            id: id.to_owned(),
            plan,
            baseline: rows,
            pins,
        });
    }

    /// Point every cache entry of `set` at `pattern`. Entries in `ours` were already
    /// redirected by us. Returns the new (handle, original) pairs, or undoes and says why.
    fn pin(
        &mut self,
        game: &mut dyn Game,
        set: i32,
        pattern: i32,
        ours: &[(usize, i32)],
    ) -> Result<Vec<(usize, i32)>, String> {
        let cache = game.pattern_cache().ok_or("map cache not found")?;
        for e in &cache {
            let ok = self
                .catalogue
                .by_pattern(e.pattern)
                .is_some_and(|c| c.set == e.set);
            if !ok && !ours.iter().any(|o| o.0 == e.handle) {
                return Err(format!(
                    "map cache entry (row {}, map {}) disagrees with the catalogue",
                    e.set, e.pattern
                ));
            }
        }
        if !cache
            .iter()
            .any(|e| e.set == set && (e.pattern == pattern || ours.iter().any(|o| o.0 == e.handle)))
        {
            return Err(format!(
                "map {pattern} is not listed for row {set} in the map cache"
            ));
        }
        // Every row with the requested terrain (any Nightlord) lists only the requested map.
        let targets: Vec<CacheEntry> = cache
            .iter()
            .filter(|e| e.set % 10 == set % 10)
            .copied()
            .collect();
        let mut pins = Vec::new();
        for e in targets.iter().filter(|e| e.pattern != pattern) {
            if game.write_cache_pattern(e.handle, pattern) {
                pins.push((e.handle, e.pattern));
            } else {
                for &(h, old) in pins.iter().rev() {
                    let _ = game.write_cache_pattern(h, old);
                }
                return Err("writing the map cache failed".into());
            }
        }
        Ok(pins)
    }

    /// If the game rebuilt or changed the cache, redirect its entries again.
    fn verify_pins(&mut self, game: &mut dyn Game) {
        let Some(a) = &self.applied else { return };
        let (set, pattern, id, ours) = (
            a.plan.set_id,
            a.plan.pattern_id,
            a.id.clone(),
            a.pins.clone(),
        );
        let Some(cache) = game.pattern_cache() else {
            return;
        };
        if cache
            .iter()
            .filter(|e| e.set % 10 == set % 10)
            .all(|e| e.pattern == pattern)
        {
            return;
        }
        match self.pin(game, set, pattern, &ours) {
            Ok(new) => {
                self.log(&format!(
                    "{id}: exact map (re)pinned in the map cache; {} entries redirected",
                    new.len()
                ));
                if let Some(a) = &mut self.applied {
                    a.pins.extend(new);
                }
            }
            Err(e) => self.log(&format!(
                "{id}: map cache changed and could not be pinned again ({e})"
            )),
        }
    }

    /// Re-check that our values are still in place (another mod could overwrite them).
    fn verify_applied(&mut self, game: &mut dyn Game) {
        self.verify_pins(game);
        let Some(a) = &self.applied else { return };
        let Some(rows) = game.read_sets() else { return };
        let expected = patterns::applied(&a.baseline, &a.plan.writes);
        if rows.len() != expected.len() || rows.iter().zip(&expected).any(|(a, b)| a.id != b.id) {
            let id = a.id.clone();
            self.applied = None;
            self.log(&format!(
                "{id}: MapPatternSet layout changed under the override; override dropped"
            ));
            return;
        }
        if rows != expected {
            let id = a.id.clone();
            let mut baseline = a.baseline.clone();
            let plan = a.plan.clone();
            let pins = a.pins.clone();
            self.log(&format!(
                "{id}: MapPatternSet changed under the override (another mod?); keeping its values and re-applying"
            ));
            // External values win: they become the baseline for the fields they touched.
            for (i, (live, ours)) in rows.iter().zip(&expected).enumerate() {
                for f in [Field::Weight, Field::Count, Field::Chaos] {
                    if field_value(live, f) != field_value(ours, f) {
                        baseline[i] = patterns::applied(
                            &baseline,
                            &[patterns::Write {
                                row: i,
                                field: f,
                                value: field_value(live, f),
                            }],
                        )[i];
                    }
                }
            }
            self.applied = Some(Applied {
                id: id.clone(),
                plan,
                baseline,
                pins,
            });
            self.restore(game);
            self.apply(game, &id);
        }
    }

    fn desired(&mut self) -> Option<String> {
        self.options = request::Options::default();
        let path = self.dir.join(files::INPUT_FILE);
        let (result, note) = match files::read_bounded(&path) {
            Ok(None) => (
                None,
                format!("{} not present: ordinary selection", files::INPUT_FILE),
            ),
            Err(e) => (
                None,
                format!("{} unreadable ({e}): ordinary selection", files::INPUT_FILE),
            ),
            Ok(Some(bytes)) => match request::parse(&bytes, |s| self.catalogue.contains(s)) {
                Ok(r) => {
                    self.options = r.options;
                    let extra = if r.options.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", r.options)
                    };
                    (
                        Some(r.id.clone()),
                        format!("{} requests {}{extra}", files::INPUT_FILE, r.id),
                    )
                }
                Err(e) => (
                    None,
                    format!("{} ignored: {e}; ordinary selection", files::INPUT_FILE),
                ),
            },
        };
        if note != self.last_input_note {
            self.log(&note);
            self.last_input_note = note;
        }
        result
    }

    pub fn tick(&mut self, game: &mut dyn Game, now_ms: u64) {
        let phase = game.phase();
        let reads = game.drain_pattern_reads();
        if self.mutation_disabled.is_none()
            && self.session.may_mutate(phase)
            && self
                .last_poll
                .is_none_or(|t| now_ms.saturating_sub(t) >= INPUT_POLL_MS)
        {
            self.last_poll = Some(now_ms);
            let want = self.desired();
            let have = self.applied.as_ref().map(|a| a.id.clone());
            if want != have {
                self.restore(game);
                if let Some(id) = want {
                    self.apply(game, &id);
                }
            } else {
                self.verify_applied(game);
            }
        }
        let applied = self.applied.as_ref().map(|a| a.id.clone());
        if let Some(d) = self.session.tick(now_ms, phase, &reads, applied.as_deref()) {
            self.record(d);
        }
    }

    fn record(&mut self, d: Decision) {
        let out = self.dir.join(files::OUTPUT_FILE);
        let requested = d.requested.clone();
        match d.outcome {
            Outcome::Identified(pid) => {
                let id = website_id(pid);
                let Some(entry) = self.catalogue.get(&id).cloned() else {
                    self.log(&format!(
                        "expedition uses pattern {pid}, which is not in the catalogue; {} removed",
                        files::OUTPUT_FILE
                    ));
                    self.remove_output(&out);
                    return;
                };
                let verdict = match requested.as_deref() {
                    None => "no override was active".to_owned(),
                    Some(r) if r == id => format!("MATCHES requested {r}"),
                    Some(r) => format!("DOES NOT MATCH requested {r}"),
                };
                match files::write_atomic(&out, &request::render(&id, &self.rolled)) {
                    Ok(()) => self.log(&format!(
                        "expedition map identified: {} ({verdict}); wrote {}",
                        entry.describe(),
                        files::OUTPUT_FILE
                    )),
                    Err(e) => self.log(&format!(
                        "expedition map identified: {} ({verdict}); writing {} FAILED: {e}",
                        entry.describe(),
                        files::OUTPUT_FILE
                    )),
                }
            }
            Outcome::NotObserved => {
                self.log(&format!(
                    "expedition started but no pattern read was observed (resumed session, or the observer is not working); {} removed so it cannot look current",
                    files::OUTPUT_FILE
                ));
                self.remove_output(&out);
            }
            Outcome::Ambiguous(hits) => {
                let list: Vec<String> = hits
                    .iter()
                    .map(|(p, n)| format!("{}x{n}", website_id(*p)))
                    .collect();
                self.log(&format!(
                    "expedition map ambiguous: the game read several patterns ({}); not guessing, {} removed",
                    list.join(" "),
                    files::OUTPUT_FILE
                ));
                self.remove_output(&out);
            }
        }
    }

    fn remove_output(&mut self, out: &std::path::Path) {
        if let Err(e) = files::remove_if_present(out) {
            self.log(&format!(
                "could not remove {} ({e}); it is STALE",
                files::OUTPUT_FILE
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::tests::reference_rows;
    use std::sync::{Arc, Mutex};

    struct Fake {
        rows: Vec<SetRow>,
        phase: Phase,
        reads: Vec<(u8, i32)>,
        fail_writes: bool,
        cache: Option<Vec<CacheEntry>>,
    }

    fn reference_cache() -> Vec<CacheEntry> {
        let c = Catalogue::embedded().unwrap();
        let mut v: Vec<CacheEntry> = c
            .entries()
            .map(|e| CacheEntry {
                handle: 0,
                set: e.set,
                pattern: e.pattern_id(),
            })
            .collect();
        v.sort_by_key(|e| (e.set, e.pattern));
        for (i, e) in v.iter_mut().enumerate() {
            e.handle = i;
        }
        v
    }

    fn pinned(g: &Fake, set: i32, pattern: i32) -> bool {
        g.cache
            .as_ref()
            .unwrap()
            .iter()
            .filter(|e| e.set % 10 == set % 10)
            .all(|e| e.pattern == pattern)
    }
    impl Game for Fake {
        fn phase(&mut self) -> Phase {
            self.phase
        }
        fn read_sets(&mut self) -> Option<Vec<SetRow>> {
            Some(self.rows.clone())
        }
        fn write_set(&mut self, row: usize, field: Field, value: i32) -> bool {
            if self.fail_writes {
                return false;
            }
            self.rows = patterns::applied(&self.rows, &[patterns::Write { row, field, value }]);
            true
        }
        fn drain_pattern_reads(&mut self) -> Vec<(u8, i32)> {
            std::mem::take(&mut self.reads)
        }
        fn pattern_cache(&mut self) -> Option<Vec<CacheEntry>> {
            self.cache.clone()
        }
        fn write_cache_pattern(&mut self, handle: usize, pattern: i32) -> bool {
            if self.fail_writes {
                return false;
            }
            match self.cache.as_mut().and_then(|c| c.get_mut(handle)) {
                Some(e) => {
                    e.pattern = pattern;
                    true
                }
                None => false,
            }
        }
    }

    fn setup(name: &str) -> (Controller, Fake, PathBuf, Arc<Mutex<Vec<String>>>) {
        let d = std::env::temp_dir().join(format!("restager_ctl_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let l2 = logs.clone();
        let c = Controller::new(
            Catalogue::embedded().unwrap(),
            d.clone(),
            Box::new(move |s: &str| l2.lock().unwrap().push(s.to_owned())),
        );
        let g = Fake {
            rows: reference_rows(),
            phase: Phase::Roundtable,
            reads: vec![],
            fail_writes: false,
            cache: Some(reference_cache()),
        };
        (c, g, d, logs)
    }

    fn set_input(d: &std::path::Path, s: &str) {
        std::fs::write(d.join(files::INPUT_FILE), s).unwrap();
    }

    #[test]
    fn apply_then_restore_when_input_removed() {
        let (mut c, mut g, d, _) = setup("restore");
        let orig = g.rows.clone();
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        assert_ne!(g.rows, orig);
        assert!(pinned(&g, 31, 143));
        std::fs::remove_file(d.join(files::INPUT_FILE)).unwrap();
        c.tick(&mut g, 2_000);
        assert_eq!(g.rows, orig);
        assert_eq!(g.cache, Some(reference_cache()));
        // Invalid input after a valid one: still ordinary.
        set_input(&d, r#"{"seedFinderID":143}"#);
        c.tick(&mut g, 4_000);
        assert_eq!(g.rows, orig);
    }

    #[test]
    fn switching_ids_restores_before_reapplying() {
        let (mut c, mut g, d, _) = setup("switch");
        let orig = g.rows.clone();
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        set_input(&d, r#"{"seedFinderID":"1105"}"#);
        c.tick(&mut g, 2_000);
        let expected = patterns::applied(&orig, &patterns::plan(&orig, 1105, 1082).unwrap().writes);
        assert_eq!(g.rows, expected);
    }

    #[test]
    fn no_changes_during_expedition_and_records_actual_map() {
        let (mut c, mut g, d, logs) = setup("record");
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        let forced = g.rows.clone();
        g.reads = vec![(0, 143), (0, 143)];
        c.tick(&mut g, 1_000);
        g.phase = Phase::Expedition;
        // Removing the input mid-expedition changes nothing.
        std::fs::remove_file(d.join(files::INPUT_FILE)).unwrap();
        c.tick(&mut g, 2_000);
        c.tick(&mut g, 2_000 + crate::session::SETTLE_MS);
        assert_eq!(g.rows, forced);
        let out = std::fs::read_to_string(d.join(files::OUTPUT_FILE)).unwrap();
        assert_eq!(out, "{\"seedFinderID\":\"143\"}\n");
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("MATCHES requested 143")));
        // Back home: the missing input now restores ordinary selection.
        g.phase = Phase::Roundtable;
        c.tick(&mut g, 200_000);
        assert_eq!(g.rows, reference_rows());
    }

    #[test]
    fn mismatch_records_actual_and_unidentified_removes_output() {
        let (mut c, mut g, d, logs) = setup("mismatch");
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        g.reads = vec![(0, 141)];
        c.tick(&mut g, 1);
        g.phase = Phase::Expedition;
        c.tick(&mut g, 2);
        c.tick(&mut g, 2 + crate::session::SETTLE_MS);
        assert_eq!(
            std::fs::read_to_string(d.join(files::OUTPUT_FILE)).unwrap(),
            "{\"seedFinderID\":\"141\"}\n"
        );
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("DOES NOT MATCH requested 143")));
        // Next expedition: nothing observed, the old output must go.
        g.phase = Phase::Roundtable;
        c.tick(&mut g, 100_000);
        g.phase = Phase::Expedition;
        c.tick(&mut g, 100_001);
        c.tick(&mut g, 100_001 + crate::session::SETTLE_MS);
        assert!(!d.join(files::OUTPUT_FILE).exists());
    }

    #[test]
    fn failed_writes_leave_game_untouched() {
        let (mut c, mut g, d, logs) = setup("fail");
        g.fail_writes = true;
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        assert_eq!(g.rows, reference_rows());
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("write to MapPatternSet failed")));
    }

    #[test]
    fn external_change_is_detected_and_reapplied() {
        let (mut c, mut g, d, logs) = setup("external");
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        // Someone else edits an unrelated row.
        let i = g.rows.iter().position(|r| r.id == 1004).unwrap();
        g.rows[i].count = 5;
        g.rows[i].chaos = 1234;
        c.tick(&mut g, 2_000);
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("changed under the override")));
        assert!(pinned(&g, 31, 143));
        // Removing the request restores originals but keeps the external value.
        std::fs::remove_file(d.join(files::INPUT_FILE)).unwrap();
        c.tick(&mut g, 4_000);
        let mut want = reference_rows();
        want[i].chaos = 1234;
        assert_eq!(g.rows, want);
    }

    #[test]
    fn coverage_report_is_complete_for_reference_data() {
        let (mut c, mut g, _, logs) = setup("coverage");
        c.report_coverage(&mut g);
        assert!(logs.lock().unwrap()[0].contains("520/520 catalogue IDs map"));
    }

    #[test]
    fn missing_or_inconsistent_cache_still_forces_the_row() {
        let (mut c, mut g, d, logs) = setup("nocache");
        g.cache = None;
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        assert_ne!(g.rows, reference_rows());
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("exact map NOT pinned (map cache not found)")));

        let (mut c, mut g, d, logs) = setup("badcache");
        g.cache.as_mut().unwrap()[0].set = 999;
        let before = g.cache.clone();
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        assert_eq!(g.cache, before);
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("disagrees with the catalogue")));
    }

    #[test]
    fn rebuilt_cache_is_pinned_again() {
        let (mut c, mut g, d, logs) = setup("rebuild");
        set_input(&d, r#"{"seedFinderID":"143"}"#);
        c.tick(&mut g, 0);
        assert!(pinned(&g, 31, 143));
        g.cache = Some(reference_cache());
        c.tick(&mut g, 2_000);
        assert!(pinned(&g, 31, 143));
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("(re)pinned")));
    }
}
