//! Game-specific knowledge for nightreign.exe 1.3.3.0 (App 1.03.3, PC).
//!
//! Addresses come from the nightclash project's memory map (observed on exe 1.3.3.0
//! with Seamless Co-op 1.1.3); every pointer is validated before use and the tables
//! are recognised by their content, not by index. See docs/RESEARCH.md.

use super::{guard, mem};
use crate::controller::{CacheEntry, Game};
use crate::patterns::{Field, SetRow};
use crate::session::Phase;
use std::mem::{size_of, MaybeUninit};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub const SUPPORTED_EXE: &str = "1.3.3.0";

/// `[exe + RVA_PARAM_REPOSITORY]` = the param repository (nightclash MEMORY_MAP §29).
const RVA_PARAM_REPOSITORY: usize = 0x3C2_8880;
const PARAM_STRIDE: usize = 0x48;
const PARAM_SLOTS: usize = 400;
/// `[exe + RVA_WORLD_CHR_MAN]` = WorldChrMan (nightclash MEMORY_MAP §1).
const RVA_WORLD_CHR_MAN: usize = 0x3C0_F0A8;
const PLAYER_LIST: usize = 0x9A40;
/// `[exe + RVA_MAP_OWNER]` owns the set -> pattern cache tree at `+0xC28` (seen in the
/// map draw at exe+0x6b2aa0: `mov rax,[exe+0x3c13258]; mov rcx,[rax+0xc28]`).
const RVA_MAP_OWNER: usize = 0x3C1_3258;
const MAP_CACHE: usize = 0xC28;
/// MSVC std::map node: left +0, parent +8, right +0x10, isnil +0x19, then the value:
/// set id +0x1c, pattern id +0x20, Nightlord index +0x24.
const NODE_LEFT: usize = 0x0;
const NODE_RIGHT: usize = 0x10;
const NODE_ISNIL: usize = 0x19;
const NODE_SET: usize = 0x1C;
const NODE_PATTERN: usize = 0x20;
const MAX_NODES: usize = 4096;
const TEAM_TYPE: usize = 0x74;

pub const MAP_PATTERN_SET_ROW: usize = 440;
/// The drawn expedition's pattern id in the map owner (+0xB48 is set by the draw,
/// +0xB4C when the expedition starts loading; both reset to -1 at the title screen).
const DRAWN_PATTERN: [usize; 2] = [0xB4C, 0xB48];
pub const PLAY_AREA_ROW: usize = 40;
const SET_WEIGHT: usize = 0x0;
const SET_COUNT: usize = 0x4;
const SET_CHAOS: usize = 0xE;
const PLAY_AREA_PATTERN_ID: usize = 0x4;

pub fn exe_path() -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: buffer length is passed; a null module means the process executable.
    let n = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) }
        as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

pub fn exe_version() -> Option<String> {
    let mut path: Vec<u16> = exe_path().encode_utf16().collect();
    path.push(0);
    // SAFETY: standard version-resource query on a NUL-terminated path with a sized buffer.
    unsafe {
        let mut h = 0u32;
        let size = GetFileVersionInfoSizeW(path.as_ptr(), &mut h);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr() as _) == 0 {
            return None;
        }
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let root = [b'\\' as u16, 0];
        if VerQueryValueW(data.as_ptr() as _, root.as_ptr(), &mut p, &mut len) == 0
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let fi = &*(p as *const VS_FIXEDFILEINFO);
        Some(format!(
            "{}.{}.{}.{}",
            fi.dwFileVersionMS >> 16,
            fi.dwFileVersionMS & 0xFFFF,
            fi.dwFileVersionLS >> 16,
            fi.dwFileVersionLS & 0xFFFF
        ))
    }
}

/// (base, end) of the main executable image.
pub fn image() -> Option<(usize, usize)> {
    // SAFETY: querying the process's own main module.
    unsafe {
        let m = GetModuleHandleW(std::ptr::null());
        let mut mi = MaybeUninit::<MODULEINFO>::zeroed();
        if GetModuleInformation(
            GetCurrentProcess(),
            m,
            mi.as_mut_ptr(),
            size_of::<MODULEINFO>() as u32,
        ) == 0
        {
            return None;
        }
        let mi = mi.assume_init();
        let base = mi.lpBaseOfDll as usize;
        Some((base, base + mi.SizeOfImage as usize))
    }
}

/// A loaded param file in memory (standard .param layout).
#[derive(Debug, Clone)]
pub struct ParamTable {
    pub slot: usize,
    pub file: usize,
    pub ids: Vec<i32>,
    /// Address of the first row's data; rows are `row_size` apart.
    pub data: usize,
    pub row_size: usize,
}

impl ParamTable {
    pub fn row_addr(&self, i: usize) -> usize {
        self.data + i * self.row_size
    }
    pub fn data_end(&self) -> usize {
        self.data + self.ids.len() * self.row_size
    }
    pub fn row_of(&self, addr: usize) -> Option<(usize, usize)> {
        if addr < self.data || addr >= self.data_end() {
            return None;
        }
        let off = addr - self.data;
        Some((off / self.row_size, off % self.row_size))
    }
}

fn read_table(slot: usize, file: usize) -> Option<ParamTable> {
    let rows = mem::read::<u16>(file + 0xA)? as usize;
    if !(2..=60_000).contains(&rows) {
        return None;
    }
    let entries = mem::read_vec(file + 0x40, rows * 0x18)?;
    let mut ids = Vec::with_capacity(rows);
    let mut offs = Vec::with_capacity(rows);
    for e in entries.chunks_exact(0x18) {
        ids.push(i32::from_le_bytes(e[0..4].try_into().ok()?));
        offs.push(u64::from_le_bytes(e[8..16].try_into().ok()?) as usize);
    }
    if ids.windows(2).any(|w| w[0] >= w[1]) {
        return None;
    }
    let row_size = offs[1].checked_sub(offs[0])?;
    if row_size == 0 || offs.windows(2).any(|w| w[1].wrapping_sub(w[0]) != row_size) {
        return None;
    }
    let data = file + offs[0];
    // Whole data block must be readable.
    mem::read_vec(data, rows * row_size)?;
    Some(ParamTable {
        slot,
        file,
        ids,
        data,
        row_size,
    })
}

/// Every param table reachable from the repository.
pub fn param_tables(base: usize) -> Result<Vec<ParamTable>, String> {
    let repo = mem::read::<usize>(base + RVA_PARAM_REPOSITORY).filter(|p| mem::is_ptr(*p));
    let repo = repo.ok_or("param repository not created yet")?;
    let mut out = Vec::new();
    for idx in 0..PARAM_SLOTS {
        let slot = repo + idx * PARAM_STRIDE;
        let Some(count) = mem::read::<u32>(slot + 0x80) else {
            break;
        };
        if count == 0 {
            continue;
        }
        let Some(file) = mem::read::<usize>(slot + 0x88)
            .filter(|p| mem::is_ptr(*p))
            .and_then(|res| mem::read::<usize>(res + 0x80))
            .filter(|p| mem::is_ptr(*p))
            .and_then(|h| mem::read::<usize>(h + 0x80))
            .filter(|p| mem::is_ptr(*p))
        else {
            continue;
        };
        if let Some(t) = read_table(slot, file) {
            out.push(t);
        }
    }
    if out.is_empty() {
        return Err("no param tables readable yet".into());
    }
    Ok(out)
}

fn read_sets(t: &ParamTable) -> Option<Vec<SetRow>> {
    let block = mem::read_vec(t.data, t.ids.len() * t.row_size)?;
    Some(
        t.ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let r = &block[i * t.row_size..];
                SetRow {
                    id,
                    weight: i32::from_le_bytes(
                        r[SET_WEIGHT..SET_WEIGHT + 4].try_into().unwrap_or([0; 4]),
                    ),
                    count: i32::from_le_bytes(
                        r[SET_COUNT..SET_COUNT + 4].try_into().unwrap_or([0; 4]),
                    ),
                    chaos: i16::from_le_bytes(
                        r[SET_CHAOS..SET_CHAOS + 2].try_into().unwrap_or([0; 2]),
                    ),
                }
            })
            .collect(),
    )
}

fn is_map_pattern_set(t: &ParamTable) -> bool {
    if t.row_size != MAP_PATTERN_SET_ROW || !(40..=2000).contains(&t.ids.len()) {
        return false;
    }
    if !t.ids.contains(&0)
        || !t.ids.contains(&1080)
        || t.ids.iter().any(|&i| !(0..10_000).contains(&i))
    {
        return false;
    }
    read_sets(t).is_some_and(|rows| {
        rows.iter()
            .all(|r| (0..=1000).contains(&r.count) && r.weight >= 0 && r.chaos >= 0)
    })
}

/// Row layout of a table keyed by map pattern, recognised by content.
struct PatternLayout {
    name: &'static str,
    row_size: usize,
    rows: std::ops::RangeInclusive<usize>,
    /// Row id must equal the pattern id (LotResultPlayAreaParam).
    id_is_pattern: bool,
}

const PATTERN_LAYOUTS: [PatternLayout; 3] = [
    PatternLayout {
        name: "LotResultPlayAreaParam",
        row_size: PLAY_AREA_ROW,
        rows: 300..=10_000,
        id_is_pattern: true,
    },
    PatternLayout {
        name: "LotResultMapPatternFlag",
        row_size: 28,
        rows: 1_000..=40_000,
        id_is_pattern: false,
    },
    PatternLayout {
        name: "LotResultSmallBaseAndSpot",
        row_size: 24,
        rows: 5_000..=60_000,
        id_is_pattern: false,
    },
];

/// The `patternId` column (+4) of every row, if the table looks like `layout`.
fn pattern_column(
    t: &ParamTable,
    layout: &PatternLayout,
    known: &dyn Fn(i32) -> bool,
) -> Option<Vec<i32>> {
    if t.row_size != layout.row_size || !layout.rows.contains(&t.ids.len()) {
        return None;
    }
    let block = mem::read_vec(t.data, t.ids.len() * t.row_size)?;
    let col: Vec<i32> = (0..t.ids.len())
        .map(|i| {
            let o = i * t.row_size + PLAY_AREA_PATTERN_ID;
            block
                .get(o..o + 4)
                .and_then(|b| b.try_into().ok())
                .map(i32::from_le_bytes)
                .unwrap_or(i32::MIN)
        })
        .collect();
    if !col.iter().all(|&p| known(p)) || col.windows(2).any(|w| w[0] > w[1]) {
        return None;
    }
    if layout.id_is_pattern && col.iter().zip(&t.ids).any(|(p, id)| p != id) {
        return None;
    }
    let distinct = col.iter().collect::<std::collections::BTreeSet<_>>().len();
    (distinct >= 300).then_some(col)
}

pub struct PatternTable {
    pub name: &'static str,
    pub table: ParamTable,
    /// Pattern id of each row.
    pub patterns: Vec<i32>,
}

/// The tables Seed to Map uses, recognised by content.
pub struct Tables {
    pub sets: ParamTable,
    /// Per-pattern tables; index = observer source id. Always contains LotResultPlayAreaParam.
    pub patterns: Vec<PatternTable>,
}

pub fn find_tables(base: usize, known: &dyn Fn(i32) -> bool) -> Result<Tables, String> {
    let all = param_tables(base)?;
    let sets: Vec<_> = all
        .iter()
        .filter(|t| is_map_pattern_set(t))
        .cloned()
        .collect();
    if sets.len() != 1 {
        return Err(format!(
            "expected exactly one MapPatternSet among {} tables, found {}",
            all.len(),
            sets.len()
        ));
    }
    let mut patterns = Vec::new();
    for layout in &PATTERN_LAYOUTS {
        let found: Vec<_> = all
            .iter()
            .filter_map(|t| pattern_column(t, layout, known).map(|c| (t.clone(), c)))
            .collect();
        match found.len() {
            1 => {
                let (table, col) = found.into_iter().next().ok_or("unreachable")?;
                patterns.push(PatternTable {
                    name: layout.name,
                    table,
                    patterns: col,
                });
            }
            n if layout.id_is_pattern => {
                return Err(format!(
                    "expected exactly one {} among {} tables, found {n}",
                    layout.name,
                    all.len()
                ))
            }
            _ => {}
        }
    }
    Ok(Tables {
        sets: sets[0].clone(),
        patterns,
    })
}

pub struct Adapter {
    pub base: usize,
    pub tables: Tables,
    /// Pattern ids read since the last drain (filled by the worker from observer events).
    pub pending_reads: Vec<(u8, i32)>,
}

impl Adapter {
    fn field_addr(&self, row: usize, f: Field) -> Option<(usize, usize)> {
        if row >= self.tables.sets.ids.len() {
            return None;
        }
        let a = self.tables.sets.row_addr(row);
        Some(match f {
            Field::Weight => (a + SET_WEIGHT, 4),
            Field::Count => (a + SET_COUNT, 4),
            Field::Chaos => (a + SET_CHAOS, 2),
        })
    }
}

impl Game for Adapter {
    fn phase(&mut self) -> Phase {
        let p0 = mem::read::<usize>(self.base + RVA_WORLD_CHR_MAN)
            .filter(|p| mem::is_ptr(*p))
            .and_then(|wcm| mem::read::<usize>(wcm + PLAYER_LIST + 0x18))
            .filter(|p| mem::is_ptr(*p))
            .and_then(mem::read::<usize>)
            .filter(|p| mem::is_ptr(*p));
        let Some(p0) = p0 else { return Phase::NoPlayer };
        match mem::read::<u8>(p0 + TEAM_TYPE) {
            Some(1) => Phase::Roundtable,
            Some(2) => Phase::Expedition,
            Some(_) => Phase::Other,
            None => Phase::NoPlayer,
        }
    }

    fn read_sets(&mut self) -> Option<Vec<SetRow>> {
        let t = &self.tables.sets;
        guard::with_disarmed(|| read_sets(t))
    }

    fn write_set(&mut self, row: usize, field: Field, value: i32) -> bool {
        let Some((addr, width)) = self.field_addr(row, field) else {
            return false;
        };
        guard::with_disarmed(|| match width {
            2 => i16::try_from(value)
                .is_ok_and(|v| mem::write::<i16>(addr, v) && mem::read::<i16>(addr) == Some(v)),
            _ => mem::write::<i32>(addr, value) && mem::read::<i32>(addr) == Some(value),
        })
    }

    fn drain_pattern_reads(&mut self) -> Vec<(u8, i32)> {
        std::mem::take(&mut self.pending_reads)
    }

    fn pattern_cache(&mut self) -> Option<Vec<CacheEntry>> {
        let owner = mem::read::<usize>(self.base + RVA_MAP_OWNER).filter(|p| mem::is_ptr(*p))?;
        let head = mem::read::<usize>(owner + MAP_CACHE).filter(|p| mem::is_ptr(*p))?;
        if mem::read::<u8>(head + NODE_ISNIL)? != 1 {
            return None;
        }
        let root = mem::read::<usize>(head + 0x8).filter(|p| mem::is_ptr(*p))?;
        // In-order walk with an explicit stack; any bad pointer aborts.
        let mut out = Vec::new();
        let mut stack = Vec::new();
        let mut cur = root;
        let mut steps = 0;
        loop {
            while cur != head && mem::read::<u8>(cur + NODE_ISNIL)? == 0 {
                stack.push(cur);
                cur = mem::read::<usize>(cur + NODE_LEFT).filter(|p| mem::is_ptr(*p))?;
                steps += 1;
                if stack.len() > 64 || steps > MAX_NODES * 4 {
                    return None;
                }
            }
            let Some(n) = stack.pop() else { break };
            let set = mem::read::<i32>(n + NODE_SET)?;
            let pattern = mem::read::<i32>(n + NODE_PATTERN)?;
            out.push(CacheEntry {
                handle: n,
                set,
                pattern,
            });
            if out.len() > MAX_NODES {
                return None;
            }
            cur = mem::read::<usize>(n + NODE_RIGHT).filter(|p| mem::is_ptr(*p))?;
        }
        // Keys are the set ids, so an in-order walk must be sorted by set.
        (!out.is_empty() && out.windows(2).all(|w| w[0].set <= w[1].set)).then_some(out)
    }

    fn write_cache_pattern(&mut self, handle: usize, pattern: i32) -> bool {
        mem::is_ptr(handle)
            && mem::write::<i32>(handle + NODE_PATTERN, pattern)
            && mem::read::<i32>(handle + NODE_PATTERN) == Some(pattern)
    }
}

impl Adapter {
    /// The pattern id the game itself drew for the current expedition, if any.
    pub fn drawn_pattern(&self) -> Option<i32> {
        let owner = mem::read::<usize>(self.base + RVA_MAP_OWNER).filter(|p| mem::is_ptr(*p))?;
        DRAWN_PATTERN
            .iter()
            .filter_map(|&o| mem::read::<i32>(owner + o))
            .find(|&v| v >= 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lay out a synthetic .param in memory and check it is recognised.
    fn build(ids: &[i32], row: usize, fill: impl Fn(i32, &mut [u8])) -> Vec<u8> {
        let n = ids.len();
        let data_at = 0x40 + n * 0x18;
        let mut b = vec![0u8; data_at + n * row + 64];
        b[0xA..0xC].copy_from_slice(&(n as u16).to_le_bytes());
        for (i, &id) in ids.iter().enumerate() {
            let e = 0x40 + i * 0x18;
            b[e..e + 4].copy_from_slice(&id.to_le_bytes());
            b[e + 8..e + 16].copy_from_slice(&((data_at + i * row) as u64).to_le_bytes());
            fill(id, &mut b[data_at + i * row..data_at + (i + 1) * row]);
        }
        b
    }

    #[test]
    fn recognises_play_area_and_map_pattern_set_by_content() {
        let pids: Vec<i32> = (0..320).chain(1000..1200).collect();
        let pa = build(&pids, PLAY_AREA_ROW, |id, r| {
            r[4..8].copy_from_slice(&id.to_le_bytes())
        });
        let t = read_table(1, pa.as_ptr() as usize).unwrap();
        assert_eq!((t.ids.len(), t.row_size), (520, 40));
        let known = |p: i32| (0..320).contains(&p) || (1000..1200).contains(&p);
        assert!(
            pattern_column(&t, &PATTERN_LAYOUTS[0], &known).is_some() && !is_map_pattern_set(&t)
        );
        assert_eq!(t.row_of(t.data + 40 * 3 + 5), Some((3, 5)));
        assert_eq!(t.row_of(t.data_end()), None);

        let rows = crate::patterns::tests::reference_rows();
        let sids: Vec<i32> = rows.iter().map(|r| r.id).collect();
        let ms = build(&sids, MAP_PATTERN_SET_ROW, |id, r| {
            let s = rows.iter().find(|x| x.id == id).unwrap();
            r[0..4].copy_from_slice(&s.weight.to_le_bytes());
            r[4..8].copy_from_slice(&s.count.to_le_bytes());
            r[0xE..0x10].copy_from_slice(&s.chaos.to_le_bytes());
        });
        let t2 = read_table(2, ms.as_ptr() as usize).unwrap();
        assert!(
            is_map_pattern_set(&t2) && pattern_column(&t2, &PATTERN_LAYOUTS[0], &known).is_none()
        );
        assert_eq!(read_sets(&t2).unwrap(), rows);

        // A table with a broken pattern column is not taken for LotResultPlayAreaParam.
        let bad = build(&pids, PLAY_AREA_ROW, |id, r| {
            r[4..8].copy_from_slice(&(id + 1).to_le_bytes())
        });
        assert!(pattern_column(
            &read_table(3, bad.as_ptr() as usize).unwrap(),
            &PATTERN_LAYOUTS[0],
            &known
        )
        .is_none());
        // Unsorted ids or a zero row count are rejected outright.
        assert!(read_table(4, build(&[5, 1], 40, |_, _| {}).as_ptr() as usize).is_none());
        assert!(read_table(5, vec![0u8; 0x100].as_ptr() as usize).is_none());
    }
}
