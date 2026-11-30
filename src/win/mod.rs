//! Windows entry point and worker thread.

mod events;
mod game;
mod guard;
mod hwbp;
mod mem;

use crate::catalogue::{website_id, Catalogue};
use crate::controller::Controller;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HMODULE, TRUE};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleExW,
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{CreateThread, GetCurrentThreadId};

const LOG_FILE: &str = "restager.log";
const LOG_LIMIT: u64 = 4 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(250);
/// Disarm the observer if the game reads watched rows this often (per 10 s).
const HOT_LIMIT: u64 = 120_000;

static LOG: Mutex<Option<PathBuf>> = Mutex::new(None);

fn timestamp() -> String {
    // SAFETY: GetLocalTime fills the struct.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

pub fn log(msg: &str) {
    let Ok(guard) = LOG.lock() else { return };
    let Some(path) = guard.as_ref() else { return };
    if fs::metadata(path)
        .map(|m| m.len() > LOG_LIMIT)
        .unwrap_or(false)
    {
        let _ = fs::rename(path, path.with_extension("old.log"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        for line in msg.lines() {
            let _ = writeln!(f, "{} {line}", timestamp());
        }
    }
}

fn dll_dir() -> Option<PathBuf> {
    let mut h: HMODULE = std::ptr::null_mut();
    // SAFETY: looks up the module containing this function without changing its refcount.
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            dll_dir as *const u16,
            &mut h,
        )
    };
    if ok == 0 {
        return None;
    }
    let mut buf = [0u16; 2048];
    // SAFETY: sized buffer.
    let n = unsafe { GetModuleFileNameW(h, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let p = PathBuf::from(String::from_utf16_lossy(&buf[..n.min(buf.len())]));
    p.parent().map(Path::to_path_buf)
}

fn now_ms() -> u64 {
    // SAFETY: trivial.
    unsafe { GetTickCount64() }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn describe_capture(c: &guard::Capture, base: usize, end: usize, t: &game::Tables) -> String {
    let rel = |v: u64| -> String {
        let v = v as usize;
        if v >= base && v < end {
            format!("exe+{:#x}", v - base)
        } else {
            format!("{v:#x}")
        }
    };
    let what = if c.kind != 0 {
        format!(
            "the rolled Nightlord field {:#x} ({}; rip is the instruction after the write)",
            c.addr,
            if c.kind == 2 { "WRITE" } else { "read" }
        )
    } else if let Some((pt, r, o)) = t
        .patterns
        .iter()
        .find_map(|pt| pt.table.row_of(c.addr).map(|(r, o)| (pt, r, o)))
    {
        format!(
            "{} row {} (pattern {}) +{o:#x}",
            pt.name,
            pt.table.ids[r],
            website_id(pt.patterns[r])
        )
    } else if let Some((r, o)) = t.sets.row_of(c.addr) {
        format!("MapPatternSet row {} +{o:#x}", t.sets.ids[r])
    } else {
        format!("{:#x}", c.addr)
    };
    let names = [
        "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12",
        "r13", "r14", "r15",
    ];
    let regs: Vec<String> = names
        .iter()
        .zip(c.regs)
        .map(|(n, v)| format!("{n}={}", rel(v)))
        .collect();
    let stack: Vec<String> = c.stack.iter().map(|&v| rel(v)).collect();
    let frames: Vec<String> = c
        .frames
        .iter()
        .take_while(|&&v| v != 0)
        .map(|&v| rel(v))
        .collect();
    let frames = if frames.is_empty() {
        String::new()
    } else {
        format!("\n  call chain (unwound): {}", frames.join(" <- "))
    };
    format!(
        "reader at exe+{:#x} read {what}{frames}\n  regs: {}\n  code[rip-{}..rip+{}]: {}\n  stack: {}",
        c.rip - base,
        regs.join(" "),
        guard::CODE_BEFORE,
        guard::CODE_AFTER,
        hex(&c.code),
        stack.join(" ")
    )
}

/// Research aids (code dumps, game-object diffs, the guard-page read observer). Off in
/// normal builds: the drawn map is read from the game's own field, and the observer
/// slows match start because the game reads the watched tables thousands of times.
static DIAGNOSTICS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn diagnostics() -> bool {
    DIAGNOSTICS_ON.load(std::sync::atomic::Ordering::Relaxed)
}

const DUMP_DIR: &str = "code_dumps";
/// Observer source id for "the draw picked a row with a single listed map".
const DRAW_SOURCE: u8 = 200;
/// Observer source id for "the game's own record of the drawn pattern".
const DRAWN_SOURCE: u8 = 201;
const DUMP_SPAN: usize = 0x8000;
const MAX_DUMPS: usize = 160;

/// Save the game code around a reader and its callers, for offline disassembly.
/// Files are `code_dumps/exe_<rva>.bin`, each DUMP_SPAN bytes starting at that RVA.
fn dump_code(c: &guard::Capture, base: usize, end: usize, dir: &Path, done: &mut Vec<usize>) {
    let mut targets = vec![c.rip];
    targets.extend(
        c.frames
            .iter()
            .map(|&v| v as usize)
            .filter(|&v| v >= base && v < end),
    );
    targets.extend(
        c.stack
            .iter()
            .map(|&v| v as usize)
            .filter(|&v| v >= base && v < end)
            .take(40),
    );
    for t in targets {
        if done.len() >= MAX_DUMPS {
            return;
        }
        let start = (t.saturating_sub(DUMP_SPAN / 2).max(base)) & !0xFFF;
        if done
            .iter()
            .any(|&d| t >= d + 0x800 && t < d + DUMP_SPAN - 0x800)
        {
            continue;
        }
        let Some(bytes) = mem::read_vec(start, DUMP_SPAN.min(end - start)) else {
            continue;
        };
        let _ = fs::create_dir_all(dir);
        let path = dir.join(format!("exe_{:08x}.bin", start - base));
        if fs::write(&path, &bytes).is_ok() {
            done.push(start);
        }
    }
}

/// Code regions around the map draw seen in live logs (exe 1.3.3.0), saved at startup.
const FIXED_DUMPS: [(usize, usize); 9] = [
    (0x690000, 0x6d0000), // pattern cache build and the map draw
    (0xe7c000, 0xe84000), // MapPatternSet accessors and totals
    (0xe9c000, 0xea0000), // param lookup
    (0xf54000, 0xf58000), // random number helper
    (0xf8a000, 0xf8e000), // caller seen on the draw stack
    (0x1828000, 0x182a000),
    (0xc50000, 0xc58000),
    (0x244a000, 0x2450000),
    (0x24a8000, 0x24ae000),
];

fn dump_fixed(base: usize, end: usize, dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let mut n = 0;
    for &(s, e) in &FIXED_DUMPS {
        if base + e > end {
            continue;
        }
        if let Some(bytes) = mem::read_vec(base + s, e - s) {
            if fs::write(dir.join(format!("fixed_{s:08x}.bin")), &bytes).is_ok() {
                n += 1;
            }
        }
    }
    log(&format!("saved {n} code regions to {DUMP_DIR}"));
}

/// The object at `[exe+0x3c13258]` owns the map cache and many small expedition
/// settings read by getters next to the draw's caller (+0xb40..+0xb44, +0xad8, ...).
/// Watch it to find where the rolled Deep of Night Nightlord is stored.
const RVA_GAME_OBJECT: usize = 0x3C1_3258;
const WATCH_LEN: usize = 0x1000;

struct ObjectWatch {
    addr: usize,
    prev: Vec<u8>,
    changes: Vec<u8>,
}

impl ObjectWatch {
    fn new() -> Self {
        Self {
            addr: 0,
            prev: Vec::new(),
            changes: vec![0; WATCH_LEN / 4],
        }
    }

    fn snapshot(base: usize) -> Option<(usize, Vec<u8>)> {
        let a = mem::read::<usize>(base + RVA_GAME_OBJECT).filter(|p| mem::is_ptr(*p))?;
        Some((a, mem::read_vec(a, WATCH_LEN)?))
    }

    /// Log 32-bit fields that changed, ignoring ones that change all the time.
    fn tick(&mut self, base: usize, phase: crate::session::Phase) {
        let Some((addr, now)) = Self::snapshot(base) else {
            return;
        };
        if addr != self.addr {
            log(&format!("game object at {addr:#x}"));
            self.addr = addr;
            self.prev = now;
            self.changes.iter_mut().for_each(|c| *c = 0);
            return;
        }
        let mut lines = Vec::new();
        for i in 0..WATCH_LEN / 4 {
            let o = i * 4;
            let (a, b) = (&self.prev[o..o + 4], &now[o..o + 4]);
            if a != b {
                self.changes[i] = self.changes[i].saturating_add(1);
                if self.changes[i] <= 6 {
                    let av = u32::from_le_bytes([a[0], a[1], a[2], a[3]]);
                    let bv = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    lines.push(format!("+{o:#05x}: {av:#x} -> {bv:#x}"));
                }
            }
        }
        if !lines.is_empty() {
            log(&format!(
                "game object changed ({phase:?}): {}",
                lines.join("  ")
            ));
        }
        self.prev = now;
    }

    fn dump(&self, base: usize, why: &str) {
        let Some((_, now)) = Self::snapshot(base) else {
            return;
        };
        let mut out = format!("game object +0xa00..+0xe00 ({why}):");
        for (i, chunk) in now[0xa00..0xe00].chunks(32).enumerate() {
            out.push_str(&format!("\n  +{:#05x}: {}", 0xa00 + i * 32, hex(chunk)));
        }
        log(&out);
    }
}

/// The map draw's caller's caller (exe+0xb4bce6 calls exe+0x6aec40) reads five
/// bytes from a settings object `[[r15]+0xa8]` through virtual getters; the one at
/// vtable+0x188 (byte obj+0x17c) becomes the draw's Nightlord argument.
const RVA_DRAW_CALLER_RET: usize = 0xb4bceb;
const RVA_DRAW_FIRST_READ: usize = 0x6b2ccf;
/// vtable of the expedition settings object that holds the rolled Nightlord (1.3.3.0).
const RVA_SETTINGS_VTABLE: usize = 0x2c75d20;
const NIGHTLORD_OFFSET: usize = 0x17c;
/// Execute breakpoints in the expedition rolls (exe 1.3.3.0), with the code expected
/// there:
/// * the Nightlord roll (exe+0xe7ddb0) after both of its pick paths have stored the
///   Nightlord and the Everdark flag through its result pointers (`mov rdx,[rbp-0x20]`);
/// * the exits of the two Deep of Night modifier rolls (`movzx eax,r12b`): exe+0xe73190
///   (result passed to settings vtable+0x1b0: 0 nothing hidden, 1 map hidden,
///   2 Nightlord hidden) and exe+0xe72f80 (vtable+0x1c0; meaning unknown, only logged).
const ROLL_STORES: [(usize, [u8; 4], hwbp::Exec); 3] = [
    (0xe7e118, [0x48, 0x8b, 0x55, 0xe0], hwbp::Exec::RollOut),
    (0xe7336e, [0x41, 0x0f, 0xb6, 0xc4], hwbp::Exec::Concealment),
    (0xe7315e, [0x41, 0x0f, 0xb6, 0xc4], hwbp::Exec::SecondModifier),
];
/// Watch the Nightlord writes without correcting them (diagnostic switch).
const RECORD_ONLY: bool = false;

#[derive(Default)]
struct NightlordForcer {
    /// Candidate settings objects (the real one once the draw has shown it).
    objs: Vec<usize>,
    /// Bit i: objs[i] may be corrected (confirmed, or still unrolled at the scan).
    fixable: u32,
    /// The draw confirmed objs[0].
    confirmed: bool,
    analysed: bool,
    scanned: bool,
    active: bool,
    last_refresh: u64,
    /// Roll instructions verified for this exe (None until checked).
    rolls: Option<Vec<(usize, hwbp::Exec)>>,
    stats: (Vec<u64>, u64, u64),
    last_phase: Option<crate::session::Phase>,
    /// What the expedition that just started rolled, for last_seed.json.
    snapshot: Option<crate::request::Options>,
}

/// Turn the final roll values into the options written to last_seed.json. Values
/// other than 0/1 (and Everdark for Nightlords without one) are left out.
fn rolled_options(v: [Option<u8>; 4]) -> crate::request::Options {
    let b = |x: Option<u8>| match x {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    };
    let everdark = match v[0] {
        Some(n) if n <= 9 && n != 7 && n != 9 => b(v[1]),
        _ => None,
    };
    // One concealment result covers both: 0 none, 1 map hidden, 2 Nightlord hidden.
    use crate::request::Hidden;
    let hidden = match v[2].map(u32::from) {
        Some(0) => Some(Hidden::Nothing),
        Some(hwbp::CONCEAL_MAP) => Some(Hidden::Map),
        Some(hwbp::CONCEAL_LORD) => Some(Hidden::Nightlord),
        _ => None,
    };
    crate::request::Options { everdark, hidden }
}

impl NightlordForcer {
    fn rolls(&mut self, base: usize) -> Vec<(usize, hwbp::Exec)> {
        if self.rolls.is_none() {
            let ok: Vec<(usize, hwbp::Exec)> = ROLL_STORES
                .iter()
                .filter(|(rva, code, _)| {
                    mem::read_vec(base + rva, 4).is_some_and(|b| b == code)
                })
                .map(|&(rva, _, r)| (base + rva, r))
                .collect();
            log(&format!(
                "nightlord: {}/{} roll instructions found{}",
                ok.len(),
                ROLL_STORES.len(),
                if ok.len() == ROLL_STORES.len() {
                    ""
                } else {
                    " (different game version? the roll is not changed)"
                }
            ));
            self.rolls = Some(if ok.len() == ROLL_STORES.len() { ok } else { Vec::new() });
        }
        self.rolls.clone().unwrap_or_default()
    }

    fn arm(&mut self, base: usize, how: &str) {
        let rolls = if RECORD_ONLY { Vec::new() } else { self.rolls(base) };
        self.objs.truncate(hwbp::SLOTS - rolls.len());
        let (ok, seen) = hwbp::watch(
            &rolls,
            &self.objs,
            self.fixable,
            base + RVA_SETTINGS_VTABLE,
            NIGHTLORD_OFFSET,
        );
        self.active = !self.objs.is_empty() || !rolls.is_empty();
        self.last_refresh = now_ms();
        log(&format!(
            "nightlord: {} roll breakpoint(s); write breakpoints ({how}; corrected mask {:#x}) on {} on {ok}/{seen} threads",
            rolls.len(),
            self.fixable,
            self.objs
                .iter()
                .map(|o| format!("{:#x}", o + NIGHTLORD_OFFSET))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }

    fn disarm(&mut self) {
        if self.active {
            hwbp::watch(&[], &[], 0, 0, 0);
            self.active = false;
            log("nightlord: write breakpoints removed for the expedition");
        }
    }

    /// Find the settings object(s) by vtable before the first draw of the session.
    fn find(&mut self, base: usize) {
        if self.scanned || !self.objs.is_empty() {
            return;
        }
        self.scanned = true;
        let vt = base + RVA_SETTINGS_VTABLE;
        let t0 = now_ms();
        let (found, bytes) = guard::with_disarmed(|| scan_for_qword(vt));
        let ok: Vec<usize> = found
            .iter()
            .copied()
            .filter(|&o| mem::read::<u8>(o + NIGHTLORD_OFFSET).is_some_and(|v| v <= 9 || v == 0xff))
            .collect();
        log(&format!(
            "nightlord: scanned {} MiB in {} ms; {} object(s) with the settings vtable, {} plausible: {}",
            bytes >> 20,
            now_ms() - t0,
            found.len(),
            ok.len(),
            ok.iter()
                .map(|o| format!("{o:#x}={:?}", mem::read::<u8>(o + NIGHTLORD_OFFSET)))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        // An unrolled field (0xff) is the strongest hint; otherwise watch them all.
        let mut c: Vec<usize> = ok
            .iter()
            .copied()
            .filter(|&o| mem::read::<u8>(o + NIGHTLORD_OFFSET) == Some(0xff))
            .collect();
        let rest: Vec<usize> = ok.iter().copied().filter(|o| !c.contains(o)).collect();
        c.extend(rest);
        c.truncate(hwbp::SLOTS);
        self.fixable = c
            .iter()
            .enumerate()
            .filter(|(_, &o)| mem::read::<u8>(o + NIGHTLORD_OFFSET) == Some(0xff))
            .fold(0, |m, (i, _)| m | (1 << i));
        self.objs = c;
    }

    fn learn(&mut self, c: &guard::Capture, base: usize) {
        if self.analysed || c.rip != base + RVA_DRAW_FIRST_READ {
            return;
        }
        let Some(k) = c
            .frames
            .iter()
            .position(|&f| f as usize == base + RVA_DRAW_CALLER_RET)
        else {
            log("nightlord: draw caller frame not found in the unwound chain");
            return;
        };
        self.analysed = true;
        let drawn = c.regs[4];
        let r15 = c.frame_regs[k][7] as usize;
        let obj = mem::read::<usize>(r15)
            .filter(|p| mem::is_ptr(*p))
            .and_then(|p| mem::read::<usize>(p + 0xa8))
            .filter(|p| mem::is_ptr(*p));
        let Some(obj) = obj else {
            log(&format!(
                "nightlord: settings object not reachable from r15={r15:#x}"
            ));
            return;
        };
        let vt = mem::read::<usize>(obj);
        let bytes = mem::read_vec(obj + 0x170, 0x20).unwrap_or_default();
        log(&format!(
            "nightlord: the draw used {drawn}; settings object {obj:#x} (vtable {}), obj+0x170: {}",
            vt.map(|v| format!("exe+{:#x}", v.wrapping_sub(base)))
                .unwrap_or_default(),
            hex(&bytes)
        ));
        if vt == Some(base + RVA_SETTINGS_VTABLE) {
            self.objs = vec![obj];
            self.fixable = 1;
            self.confirmed = true;
        }
    }

    fn tick(
        &mut self,
        base: usize,
        phase: crate::session::Phase,
        want: Option<u8>,
        opts: crate::request::Options,
    ) {
        use crate::session::Phase;
        hwbp::set_want(want, opts.everdark, opts.hidden);
        if self.last_phase != Some(phase) {
            match phase {
                Phase::Roundtable => hwbp::clear_rolled(),
                Phase::Expedition => self.snapshot = Some(rolled_options(hwbp::final_values())),
                _ => {}
            }
            self.last_phase = Some(phase);
        }
        match phase {
            // Always in the Roundtable: the roll breakpoints also record what the game
            // rolls (for last_seed.json). The Nightlord field watch needs a request.
            Phase::Roundtable => {
                if want.is_some() {
                    self.find(base);
                }
                let can = !self.objs.is_empty() || (!RECORD_ONLY && !self.rolls(base).is_empty());
                if can && (!self.active || self.objs_changed()) {
                    let how = if self.confirmed {
                        "confirmed object"
                    } else {
                        "candidates"
                    };
                    self.arm(base, how);
                } else if self.active && now_ms() - self.last_refresh >= 3_000 {
                    hwbp::refresh();
                    self.last_refresh = now_ms();
                }
                // Before the roll, keep the value right for the selection screen too.
                if let Some(&o) = self.objs.first().filter(|_| self.confirmed && !RECORD_ONLY) {
                    if let (Some(w), Some(v)) = (want, mem::read::<u8>(o + NIGHTLORD_OFFSET)) {
                        if v != w && mem::write::<u8>(o + NIGHTLORD_OFFSET, w) {
                            log(&format!("nightlord: field was {v}, set to {w}"));
                        }
                    }
                }
            }
            Phase::Expedition => self.disarm(),
            _ => {}
        }
        let st = hwbp::stats();
        let now = (st.hits.to_vec(), st.fixes, st.roll_fixes + (st.option_fixes << 32));
        if now != self.stats {
            log(&format!(
                "nightlord: breakpoint hits per slot {:?}, rolls changed {} time(s), options changed {} time(s), field corrected {} time(s) (last value replaced {:?}); game rolled nightlord {:?}, everdark {:?}, concealment {:?}, second modifier {:?}",
                st.hits, st.roll_fixes, st.option_fixes, st.fixes, st.last,
                st.rolled[0], st.rolled[1], st.rolled[2], st.rolled[3]
            ));
            self.stats = now;
        }
    }

    fn objs_changed(&self) -> bool {
        let now: Vec<usize> = self.objs.iter().map(|o| o + NIGHTLORD_OFFSET).collect();
        now != hwbp::watched()
    }
}

/// Addresses of 8-aligned qwords equal to `v` in plain read-write private memory.
/// Returns (matches, bytes scanned). Reads go through ReadProcessMemory, so memory
/// freed during the scan is skipped instead of faulting.
fn scan_for_qword(v: usize) -> (Vec<usize>, usize) {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_PRIVATE, PAGE_READWRITE};
    const CHUNK: usize = 1 << 20;
    let mut out = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    let mut at = 0x1_0000usize;
    let mut total = 0usize;
    while at < 0x7FFF_FFFF_0000 && out.len() < 64 {
        let Some(m) = mem::query(at) else { break };
        let start = m.BaseAddress as usize;
        let size = m.RegionSize;
        if size == 0 {
            break;
        }
        if m.State == MEM_COMMIT && m.Type == MEM_PRIVATE && m.Protect == PAGE_READWRITE {
            let mut p = start;
            while p < start + size {
                let n = CHUNK.min(start + size - p);
                if mem::read_into(p, &mut buf[..n]) {
                    total += n;
                    for (i, w) in buf[..n].chunks_exact(8).enumerate() {
                        if usize::from_le_bytes(w.try_into().unwrap_or([0; 8])) == v {
                            out.push(p + i * 8);
                        }
                    }
                }
                p += n;
            }
        }
        at = start + size;
    }
    (out, total)
}

/// The game's own Nightlord index for a MapPatternSet row, read from the map cache
/// (entry +0x24, the value the draw filters on).
fn game_nightlord(adapter: &mut game::Adapter, set: Option<i32>) -> Option<u8> {
    let set = set?;
    let cache = crate::controller::Game::pattern_cache(adapter)?;
    let e = cache.iter().find(|e| e.set == set)?;
    mem::read::<i32>(e.handle + 0x24).and_then(|v| u8::try_from(v).ok())
}

fn run() {
    let Some(dir) = dll_dir() else { return };
    let ini = dir.join(crate::config::FILE_NAME);
    if !ini.exists() {
        let _ = fs::write(&ini, crate::config::DEFAULT_FILE);
    }
    let cfg = crate::config::Config::load(&ini);
    DIAGNOSTICS_ON.store(cfg.code_dumps, std::sync::atomic::Ordering::Relaxed);
    if cfg.log {
        if let Ok(mut g) = LOG.lock() {
            *g = Some(dir.join(LOG_FILE));
        }
    }
    if cfg.events_log {
        events::open(&dir.join("restager_events.log"));
    }
    log(&format!(
        "Restager {} starting; files live in {}",
        crate::VERSION,
        dir.display()
    ));
    let exe = game::exe_path();
    let version = game::exe_version().unwrap_or_else(|| "unknown".into());
    log(&format!("game: {exe} (file version {version})"));
    if !exe.to_ascii_lowercase().ends_with("nightreign.exe") {
        log("not nightreign.exe; Restager stays inactive");
        return;
    }
    if version != game::SUPPORTED_EXE {
        log(&format!(
            "unsupported nightreign.exe version {version} (supported: {}); Restager stays inactive and the game is untouched",
            game::SUPPORTED_EXE
        ));
        return;
    }
    let Some((base, end)) = game::image() else {
        log("could not read the game image range; inactive");
        return;
    };
    let catalogue = match Catalogue::embedded() {
        Ok(c) => c,
        Err(e) => {
            log(&format!("embedded catalogue is broken ({e}); inactive"));
            return;
        }
    };

    // Wait for the regulation params to be loaded.
    let started = now_ms();
    let mut last_note = String::new();
    let tables = loop {
        match game::find_tables(base, &|p| catalogue.by_pattern(p).is_some()) {
            Ok(t) => break t,
            Err(e) => {
                if e != last_note {
                    log(&format!("waiting for game data: {e}"));
                    last_note = e;
                }
                if now_ms() - started > 15 * 60 * 1000 {
                    log("game data never became recognisable; Restager stays inactive");
                    return;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    };
    log(&format!(
        "found MapPatternSet ({} rows of {} bytes, file {:#x}, slot {:#x})",
        tables.sets.ids.len(),
        tables.sets.row_size,
        tables.sets.file,
        tables.sets.slot
    ));
    for pt in &tables.patterns {
        log(&format!(
            "found {} ({} rows of {} bytes, file {:#x})",
            pt.name,
            pt.table.ids.len(),
            pt.table.row_size,
            pt.table.file
        ));
    }

    // SAFETY: trivial.
    let me = unsafe { GetCurrentThreadId() };
    let mut ranges: Vec<(usize, usize)> = tables
        .patterns
        .iter()
        .map(|pt| (pt.table.data, pt.table.data_end()))
        .collect();
    ranges.push((tables.sets.data, tables.sets.data_end()));
    // Arm only once the Roundtable is reached: at the title screen the game reads every
    // pattern once to build a cache, which would trip the rate limit.
    let mut observer_ready = false;
    if diagnostics() {
        dump_fixed(base, end, &dir.join(DUMP_DIR));
    }

    let mut adapter = game::Adapter {
        base,
        tables,
        pending_reads: Vec::new(),
    };
    let ctl_dir = dir.clone();
    let mut ctl = Controller::new(catalogue, dir, Box::new(|s: &str| log(s)));
    ctl.report_coverage(&mut adapter);

    let mut cursor = 0u64;
    let mut seen = [false; guard::CAPTURES];
    let mut events = Vec::new();
    let mut window_start = now_ms();
    let mut window_base = guard::total_hits();
    let mut last_phase = None;
    let mut pa: BTreeMap<(usize, i32), u32> = BTreeMap::new();
    let mut sets: BTreeMap<(usize, i32), u32> = BTreeMap::new();
    let mut last_reads_log = 0u64;
    let mut picked: Vec<i32> = Vec::new();
    let mut watch = ObjectWatch::new();
    let mut forcer = NightlordForcer::default();
    let mut last_drawn: Option<i32> = None;
    let dump_dir = ctl_dir.join(DUMP_DIR);
    let mut dumped: Vec<usize> = Vec::new();
    loop {
        events.clear();
        let lost = guard::drain(&mut cursor, &mut events);
        if lost > 0 {
            log(&format!("observer: {lost} events lost (ring overflow)"));
        }
        for &(addr, _rip) in &events {
            let hit = adapter
                .tables
                .patterns
                .iter()
                .enumerate()
                .find_map(|(i, pt)| pt.table.row_of(addr).map(|(r, _)| (i, pt.patterns[r])));
            if let Some((src, pid)) = hit {
                adapter.pending_reads.push((src as u8, pid));
                *pa.entry((src, pid)).or_default() += 1;
            } else if let Some((r, off)) = adapter.tables.sets.row_of(addr) {
                let row = adapter.tables.sets.ids[r];
                *sets.entry((off, row)).or_default() += 1;
                if off == 0x8 {
                    picked.push(row);
                }
            }
        }
        // The draw reads +0x8..+0xc of the row it picked. If the map cache lists a
        // single map for that row (always true while an override is pinned), that is
        // the expedition's map.
        if !picked.is_empty() && diagnostics() {
            watch.dump(base, "map draw");
        }
        for row in picked.drain(..) {
            let maps: std::collections::BTreeSet<i32> =
                crate::controller::Game::pattern_cache(&mut adapter)
                    .map(|c| {
                        c.iter()
                            .filter(|e| e.set == row)
                            .map(|e| e.pattern)
                            .collect()
                    })
                    .unwrap_or_default();
            if maps.len() == 1 {
                let p = *maps.iter().next().unwrap_or(&-1);
                adapter.pending_reads.push((DRAW_SOURCE, p));
                log(&format!(
                    "draw picked row {row}, whose only listed map is {}",
                    website_id(p)
                ));
            } else {
                let list: Vec<String> = maps.iter().map(|p| website_id(*p)).collect();
                log(&format!(
                    "draw picked row {row}; the map is one of [{}]",
                    list.join(" ")
                ));
            }
        }
        if (!pa.is_empty() || !sets.is_empty()) && now_ms() - last_reads_log >= 5_000 {
            let mut lines = Vec::new();
            for (i, pt) in adapter.tables.patterns.iter().enumerate() {
                let ids: Vec<String> = pa
                    .iter()
                    .filter(|((s, _), _)| *s == i)
                    .map(|((_, p), n)| format!("{}x{n}", website_id(*p)))
                    .collect();
                if !ids.is_empty() {
                    let more = if ids.len() > 80 {
                        format!(" ... ({} patterns)", ids.len())
                    } else {
                        String::new()
                    };
                    lines.push(format!(
                        "  {}: {}{more}",
                        pt.name,
                        ids[..ids.len().min(80)].join(" ")
                    ));
                }
            }
            let mut offs: Vec<usize> = sets.keys().map(|(o, _)| *o).collect();
            offs.dedup();
            for o in offs {
                let rows: Vec<String> = sets
                    .iter()
                    .filter(|((x, _), _)| *x == o)
                    .map(|((_, r), n)| format!("{r}x{n}"))
                    .collect();
                lines.push(format!("  MapPatternSet +{o:#x}: {}", rows.join(" ")));
            }
            // Fields +0x8..+0xc are read only for the row the draw picked.
            let picked: std::collections::BTreeSet<i32> = sets
                .keys()
                .filter(|(o, _)| *o == 0x8)
                .map(|(_, r)| *r)
                .collect();
            for r in picked {
                lines.push(format!(
                    "  draw picked MapPatternSet row {r} ({} / {})",
                    crate::catalogue::NIGHTLORDS
                        .get((r % 1000 / 10) as usize)
                        .unwrap_or(&"?"),
                    crate::catalogue::TERRAINS
                        .get((r % 10) as usize)
                        .unwrap_or(&"?")
                ));
            }
            log(&format!("observed reads:\n{}", lines.join("\n")));
            pa.clear();
            sets.clear();
            last_reads_log = now_ms();
        }
        for c in guard::take_captures(&mut seen) {
            log(&describe_capture(c, base, end, &adapter.tables));
            if diagnostics() {
                dump_code(c, base, end, &dump_dir, &mut dumped);
            }
            forcer.learn(c, base);
        }
        let t = now_ms();
        if t - window_start >= 10_000 {
            let n = guard::total_hits() - window_base;
            if n > HOT_LIMIT && guard::is_armed() {
                guard::disarm();
                log(&format!("observer disarmed: {n} guarded reads in 10 s is too many to watch without slowing the game; maps will not be recorded this session"));
            }
            window_start = t;
            window_base = guard::total_hits();
        }
        let phase = crate::controller::Game::phase(&mut adapter);
        if diagnostics() {
            watch.tick(base, phase);
        }
        if last_phase != Some(phase) {
            log(&format!("phase: {phase:?}"));
            if diagnostics() {
                watch.dump(base, &format!("entering {phase:?}"));
            }
            if phase == crate::session::Phase::Roundtable && diagnostics() {
                if !observer_ready {
                    observer_ready = true;
                    ctl.report_coverage(&mut adapter);
                    match guard::arm((base, end), &ranges, me) {
                        Ok(n) => log(&format!("map observer armed on {n} pages")),
                        Err(e) => log(&format!(
                            "map observer NOT armed ({e}); maps cannot be recorded or verified"
                        )),
                    }
                } else if !guard::is_armed() {
                    guard::rearm();
                    log("map observer re-armed");
                }
                window_start = now_ms();
                window_base = guard::total_hits();
            }
            last_phase = Some(phase);
        }
        // The game keeps the drawn pattern id; this identifies ordinary (unforced)
        // expeditions too, where a drawn row lists several maps.
        let drawn = adapter.drawn_pattern();
        if drawn != last_drawn {
            if let Some(p) = drawn {
                if (0..=319).contains(&p) || (1000..=1199).contains(&p) {
                    adapter.pending_reads.push((DRAWN_SOURCE, p));
                    log(&format!("game recorded the drawn map: {}", website_id(p)));
                }
            }
            last_drawn = drawn;
        }
        ctl.tick(&mut adapter, t);
        let want = game_nightlord(&mut adapter, ctl.requested_set());
        forcer.tick(base, phase, want, ctl.options());
        if let Some(o) = forcer.snapshot.take() {
            log(&format!(
                "expedition rolled: {}",
                if o.is_empty() { "no Deep of Night options".to_owned() } else { o.to_string() }
            ));
            ctl.set_rolled(o);
        }
        std::thread::sleep(TICK);
    }
}

unsafe extern "system" fn thread_main(_: *mut core::ffi::c_void) -> u32 {
    if std::panic::catch_unwind(run).is_err() {
        log("internal error (panic); Restager stopped. If an override was active it stays until the game restarts.");
        guard::disarm();
    }
    0
}

#[no_mangle]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(module: HMODULE, reason: u32, _: *mut core::ffi::c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        // SAFETY: standard DllMain usage; the thread starts after the loader lock is released.
        unsafe {
            DisableThreadLibraryCalls(module);
            let h = CreateThread(
                std::ptr::null(),
                0,
                Some(thread_main),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
            );
            if !h.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
    TRUE
}
