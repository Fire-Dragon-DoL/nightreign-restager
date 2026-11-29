//! Map pattern arithmetic and the selection plan.
//!
//! The game keeps one `MapPatternSet` row per (Nightlord, terrain) combination.
//! A row has a draw weight for regular expeditions (`weight`), one for the Deep of
//! Night (`chaosMatchWeight`) and a `patternCount`. Pattern ids are numbered by a
//! prefix sum over the rows of each thousand-group, in row-id order:
//!
//! `patternId = floor(setId / 1000) * 1000 + sum(patternCount of lower rows in the group) + i`
//!
//! The plan biases the weighted row draw toward the requested row. Live tests showed
//! the draw (exe+0x6b2aa0 on 1.3.3.0) reads the weights at departure, then picks a
//! pattern from a set -> pattern cache built at boot; pinning the exact pattern is
//! done on that cache (`controller.rs`), not here.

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
    /// Always false: the plan only biases the row; see `controller.rs` for pinning.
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
    // Every row with the requested terrain is boosted, for every Nightlord: in the Deep
    // of Night the game fixes the Nightlord before the draw, so the draw lands on that
    // Nightlord's row of this terrain. The controller points all those rows' cache
    // entries at the requested map.
    let terrain = target.terrain();
    for (i, r) in rows.iter().enumerate() {
        if r.terrain() == terrain {
            push(i, Field::Weight, FORCED_WEIGHT, rows);
            push(i, Field::Chaos, FORCED_WEIGHT, rows);
        } else {
            push(i, Field::Weight, r.weight.clamp(0, 1), rows);
            push(i, Field::Chaos, (r.chaos as i32).clamp(0, 1), rows);
        }
    }

    // The exact pattern inside the row is pinned separately (the game's set -> pattern
    // cache, see controller.rs); patternCount is only used for totals and is left alone.
    let pinned = false;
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
        for e in c.entries() {
            let pid = e.pattern_id();
            let p = plan(&rows, pid, e.set).unwrap();
            assert!(p.writes.iter().all(|w| w.field != Field::Count), "{pid}");
            let after = applied(&rows, &p.writes);
            assert!(pools_stay_drawable(&rows, &after), "{pid}");
            assert_eq!(
                ranges(&after),
                ranges(&rows),
                "{pid}: numbering must not change"
            );
            let s = after.iter().position(|r| r.id == e.set).unwrap();
            // For every Nightlord, rows of the requested terrain dominate its draw.
            let t = after[s].terrain();
            for n in 0..10 {
                for f in [Field::Weight, Field::Chaos] {
                    let pool: i32 = after
                        .iter()
                        .filter(|r| r.nightlord() == n)
                        .map(|r| get(r, f))
                        .sum();
                    let hit: i32 = after
                        .iter()
                        .filter(|r| r.nightlord() == n && r.terrain() == t)
                        .map(|r| get(r, f))
                        .sum();
                    if after.iter().any(|r| r.nightlord() == n && r.terrain() == t) {
                        assert!(hit * 100 >= pool * 99, "{pid} nightlord {n} {f:?}");
                    }
                }
            }
        }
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
        assert_eq!((p.set_id, p.index_in_set, p.set_size), (31, 3, 5));
        let after = applied(&rows, &p.writes);
        let row31 = after.iter().find(|x| x.id == 31).unwrap();
        assert_eq!(
            (row31.weight, row31.chaos as i32),
            (FORCED_WEIGHT, FORCED_WEIGHT)
        );
        let row30 = after.iter().find(|x| x.id == 30).unwrap();
        assert_eq!((row30.weight, row30.chaos), (1, 1));
        // Same terrain, other Nightlords: boosted too.
        let row11 = after.iter().find(|x| x.id == 11).unwrap();
        assert_eq!(
            (row11.weight, row11.chaos as i32),
            (FORCED_WEIGHT, FORCED_WEIGHT)
        );
    }
}
