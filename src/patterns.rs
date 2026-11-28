//! Map pattern arithmetic and the selection plan.
//!
//! The game keeps one `MapPatternSet` row per (Nightlord, terrain) combination.
//! A row has a draw weight for regular expeditions (`weight`), one for the Deep of
//! Night (`chaosMatchWeight`) and a `patternCount`. Pattern ids are numbered by a
//! prefix sum over the rows of each thousand-group, in row-id order:
//!
//! `patternId = floor(setId / 1000) * 1000 + sum(patternCount of lower rows in the group) + i`
//!
//! The plan biases the draw toward the requested row and, where it can, shrinks that
//! row to one pattern that starts at the requested id (by growing an earlier row that
//! is never drawn). Whether the game honours this at run time is checked by
//! observation, not assumed: see `session.rs`.

/// Weight given to the requested row. Fits `chaosMatchWeight` (s16).
pub const FORCED_WEIGHT: i32 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetRow {
    pub id: i32,
    pub weight: i32,
    pub count: i32,
    pub chaos: i16,
}

impl SetRow {
    pub fn nightlord(&self) -> i32 {
        self.id % 1000 / 10
    }
    pub fn terrain(&self) -> i32 {
        self.id % 10
    }
    pub fn group(&self) -> i32 {
        self.id / 1000 * 1000
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub set_id: i32,
    pub start: i32,
    pub count: i32,
}

/// Pattern id ranges, in row-id order. `rows` must be sorted by id.
pub fn ranges(rows: &[SetRow]) -> Vec<Range> {
    let mut out = Vec::with_capacity(rows.len());
    let mut group = i32::MIN;
    let mut next = 0;
    for r in rows {
        if r.group() != group {
            group = r.group();
            next = group;
        }
        let count = r.count.max(0);
        out.push(Range {
            set_id: r.id,
            start: next,
            count,
        });
        next += count;
    }
    out
}

/// The row index and position inside that row of `pattern_id`.
pub fn locate(rows: &[SetRow], pattern_id: i32) -> Option<(usize, i32)> {
    ranges(rows)
        .iter()
        .enumerate()
        .find(|(_, r)| pattern_id >= r.start && pattern_id < r.start + r.count)
        .map(|(i, r)| (i, pattern_id - r.start))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Weight,
    Count,
    Chaos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Write {
    pub row: usize,
    pub field: Field,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub pattern_id: i32,
    pub set_id: i32,
    pub index_in_set: i32,
    pub set_size: i32,
    /// True when the plan pins the exact pattern, false when only the row is biased.
    pub pinned: bool,
    pub writes: Vec<Write>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    NotSorted,
    UnknownPattern(i32),
    WrongRow {
        pattern_id: i32,
        expected_set: i32,
        live_set: i32,
    },
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::NotSorted => write!(f, "MapPatternSet rows are not in id order"),
            PlanError::UnknownPattern(p) => write!(f, "pattern {p} is not in the loaded MapPatternSet table"),
            PlanError::WrongRow { pattern_id, expected_set, live_set } => write!(
                f,
                "pattern {pattern_id} belongs to row {live_set} in the loaded game data, but the catalogue says row {expected_set}; the game data changed, refusing"
            ),
        }
    }
}

fn get(r: &SetRow, f: Field) -> i32 {
    match f {
        Field::Weight => r.weight,
        Field::Count => r.count,
        Field::Chaos => r.chaos as i32,
    }
}

/// Apply writes to a copy of `rows` (used for validation and tests).
pub fn applied(rows: &[SetRow], writes: &[Write]) -> Vec<SetRow> {
    let mut out = rows.to_vec();
    for w in writes {
        if let Some(r) = out.get_mut(w.row) {
            match w.field {
                Field::Weight => r.weight = w.value,
                Field::Count => r.count = w.value,
                Field::Chaos => r.chaos = w.value as i16,
            }
        }
    }
    out
}

/// No Nightlord may lose every drawable row: a zero total weight could make the
/// game divide by zero or misbehave. Checked for both weight kinds.
fn pools_stay_drawable(before: &[SetRow], after: &[SetRow]) -> bool {
    for n in 0..10 {
        for f in [Field::Weight, Field::Chaos] {
            let sum = |rows: &[SetRow]| -> i64 {
                rows.iter()
                    .filter(|r| r.nightlord() == n)
                    .map(|r| get(r, f).max(0) as i64)
                    .sum()
            };
            if sum(before) > 0 && sum(after) == 0 {
                return false;
            }
        }
    }
    true
}

/// Build the plan for `pattern_id`. `expected_set` is the catalogue's row for it.
pub fn plan(rows: &[SetRow], pattern_id: i32, expected_set: i32) -> Result<Plan, PlanError> {
    if rows.windows(2).any(|w| w[0].id >= w[1].id) {
        return Err(PlanError::NotSorted);
    }
    let (s, k) = locate(rows, pattern_id).ok_or(PlanError::UnknownPattern(pattern_id))?;
    let target = rows[s];
    if target.id != expected_set {
        return Err(PlanError::WrongRow {
            pattern_id,
            expected_set,
            live_set: target.id,
        });
    }

    let mut writes = Vec::new();
    let mut push = |row: usize, field: Field, value: i32, rows: &[SetRow]| {
        if get(&rows[row], field) != value {
            writes.push(Write { row, field, value });
        }
    };
    for (i, r) in rows.iter().enumerate() {
        if i == s {
            push(i, Field::Weight, FORCED_WEIGHT, rows);
            push(i, Field::Chaos, FORCED_WEIGHT, rows);
        } else {
            push(i, Field::Weight, r.weight.clamp(0, 1), rows);
            push(i, Field::Chaos, (r.chaos as i32).clamp(0, 1), rows);
        }
    }

    // Pin the index: the requested row holds one pattern starting at `pattern_id`.
    // The k patterns in front of it are absorbed by the previous row of the same
    // group, which is made undrawable.
    let mut pinned = target.count == 1;
    if target.count > 1 {
        let prev = s
            .checked_sub(1)
            .filter(|&p| rows[p].group() == target.group());
        let mut candidate = writes.clone();
        let mut ok = false;
        if k == 0 {
            candidate.push(Write {
                row: s,
                field: Field::Count,
                value: 1,
            });
            // A trailing remainder simply disappears from the group; ids after it shift
            // down, which only affects rows that are (nearly) never drawn.
            ok = true;
        } else if let Some(p) = prev {
            candidate.retain(|w| w.row != p || w.field == Field::Count);
            candidate.push(Write {
                row: p,
                field: Field::Weight,
                value: 0,
            });
            candidate.push(Write {
                row: p,
                field: Field::Chaos,
                value: 0,
            });
            candidate.push(Write {
                row: p,
                field: Field::Count,
                value: rows[p].count + k,
            });
            candidate.push(Write {
                row: s,
                field: Field::Count,
                value: 1,
            });
            ok = true;
        }
        if ok {
            let after = applied(rows, &candidate);
            if pools_stay_drawable(rows, &after)
                && locate(&after, pattern_id).map(|(i, _)| i) == Some(s)
            {
                writes = candidate;
                pinned = true;
            }
        }
    }
    // Drop no-op writes the pinning step may have introduced.
    writes.retain(|w| get(&rows[w.row], w.field) != w.value);
    let after = applied(rows, &writes);
    debug_assert!(pools_stay_drawable(rows, &after));
    Ok(Plan {
        pattern_id,
        set_id: target.id,
        index_in_set: k,
        set_size: target.count,
        pinned,
        writes,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::catalogue::Catalogue;

    /// Reference table exported from the game's regulation (data/reference).
    pub(crate) fn reference_rows() -> Vec<SetRow> {
        include_str!("../data/reference/map_pattern_sets.csv")
            .lines()
            .skip(1)
            .map(|l| {
                let v: Vec<i32> = l.split(',').map(|x| x.trim().parse().unwrap()).collect();
                SetRow {
                    id: v[0],
                    weight: v[1],
                    count: v[2],
                    chaos: v[3] as i16,
                }
            })
            .collect()
    }

    #[test]
    fn prefix_sum_matches_catalogue_for_all_520() {
        let rows = reference_rows();
        let c = Catalogue::embedded().unwrap();
        let total: i32 = ranges(&rows).iter().map(|r| r.count).sum();
        assert_eq!(total, 520);
        for e in c.entries() {
            let (i, _) = locate(&rows, e.pattern_id()).unwrap();
            assert_eq!(rows[i].id, e.set, "{}", e.id);
        }
        assert_eq!(locate(&rows, 320), None);
        assert_eq!(locate(&rows, 1200), None);
    }

    #[test]
    fn every_catalogue_pattern_plans_and_lands_on_target() {
        let rows = reference_rows();
        let c = Catalogue::embedded().unwrap();
        let mut unpinned = Vec::new();
        for e in c.entries() {
            let pid = e.pattern_id();
            let p = plan(&rows, pid, e.set).unwrap();
            let after = applied(&rows, &p.writes);
            assert!(pools_stay_drawable(&rows, &after), "{pid}");
            let (s, k) = locate(&after, pid).unwrap();
            assert_eq!(after[s].id, e.set, "{pid}");
            // The requested row dominates both draws of its Nightlord.
            for f in [Field::Weight, Field::Chaos] {
                let pool: i32 = after
                    .iter()
                    .filter(|r| r.nightlord() == e.nightlord as i32)
                    .map(|r| get(r, f))
                    .sum();
                assert!(get(&after[s], f) * 100 >= pool * 99, "{pid} {f:?}");
            }
            if p.pinned {
                assert_eq!((after[s].count, k), (1, 0), "{pid}");
            } else {
                unpinned.push(pid);
            }
        }
        unpinned.sort();
        // Only patterns 1.. of the first row of each thousand-group cannot be pinned.
        let expected: Vec<i32> = (1..20).chain(1001..1005).collect();
        assert_eq!(unpinned, expected);
    }

    #[test]
    fn mismatched_game_data_is_refused() {
        let rows = reference_rows();
        assert_eq!(
            plan(&rows, 25, 1),
            Err(PlanError::WrongRow {
                pattern_id: 25,
                expected_set: 1,
                live_set: 2
            })
        );
        assert_eq!(plan(&rows, 5000, 0), Err(PlanError::UnknownPattern(5000)));
        let mut unsorted = rows.clone();
        unsorted.swap(0, 1);
        assert_eq!(plan(&unsorted, 0, 0), Err(PlanError::NotSorted));
    }

    #[test]
    fn example_plan_for_pattern_143() {
        let rows = reference_rows();
        // 143 = set 31 (Maris, Mountaintop), which starts at 140.
        let p = plan(&rows, 143, 31).unwrap();
        assert!(p.pinned);
        assert_eq!((p.set_id, p.index_in_set, p.set_size), (31, 3, 5));
        let after = applied(&rows, &p.writes);
        let r = ranges(&after);
        let s = r.iter().find(|x| x.set_id == 31).unwrap();
        assert_eq!((s.start, s.count), (143, 1));
        let prev = r.iter().find(|x| x.set_id == 30).unwrap();
        assert_eq!(prev.count, 23);
        let row30 = after.iter().find(|x| x.id == 30).unwrap();
        assert_eq!((row30.weight, row30.chaos), (0, 0));
    }
}
