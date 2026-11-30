//! Hardware data breakpoints (debug registers DR0..DR3) on single bytes.
//!
//! Unlike guard pages, a data breakpoint fires only for a write to the exact byte,
//! adds no cost to any other memory access, and is invisible to the kernel. The CPU
//! raises a single-step exception right after the writing instruction; the shared
//! vectored handler (guard.rs) calls `on_single_step`, which records the writer and
//! puts the wanted value back before the game's next instruction runs.
//!
//! A slot can also be an execute breakpoint on an instruction of the Nightlord roll
//! that stores the rolled value from a register: the handler changes the register
//! before the store runs, so the game itself rolls the wanted Nightlord (and every
//! copy made from the roll, network messages included, carries it).
//!
//! Breakpoints are per thread: `watch` applies them to every thread that exists at
//! the time, so it is called again periodically to cover new threads.

use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    GetThreadContext, SetThreadContext, CONTEXT, CONTEXT_DEBUG_REGISTERS_AMD64,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
    THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
};

pub const SLOTS: usize = 4;
const NONE: u32 = 0x100;

/// Slot kinds.
const WRITE: u32 = 0;
/// End of the Nightlord roll: results stored through the pointers at rbp+0x58/+0x60.
const EXEC_ROLL_OUT: u32 = 1;
/// Exit of a modifier roll: the result is in r12b.
const EXEC_HIDDEN_MAP: u32 = 2;
const EXEC_HIDDEN_LORD: u32 = 3;

/// Concealment roll results that hide the map's points of interest / the Nightlord.
pub const CONCEAL_MAP: u32 = 1;
pub const CONCEAL_LORD: u32 = 2;

static WANT_EVERDARK: AtomicU32 = AtomicU32::new(NONE);
static WANT_HIDDEN_MAP: AtomicU32 = AtomicU32::new(NONE);
static WANT_HIDDEN_LORD: AtomicU32 = AtomicU32::new(NONE);
static OPTION_FIXES: AtomicU64 = AtomicU64::new(0);
/// Last values the game rolled: Nightlord, everdark flag, hidden map, hidden Nightlord.
static ROLLED: [AtomicU32; 4] = [const { AtomicU32::new(NONE) }; 4];
/// Values the expedition will use after our changes: Nightlord, everdark flag,
/// hidden map, hidden Nightlord (NONE: not rolled since the last clear).
static FINAL: [AtomicU32; 4] = [const { AtomicU32::new(NONE) }; 4];
/// Nightlords that have no Everdark version: Heolstor (Night Aspect), Straghess (Dreglord).
const NO_EVERDARK: [u8; 2] = [7, 9];

static KIND: [AtomicU32; SLOTS] = [const { AtomicU32::new(WRITE) }; SLOTS];
static ADDR: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
static OBJ: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
/// Slots whose writes are corrected (others are only recorded).
static FIXABLE: AtomicU32 = AtomicU32::new(0);
static VT: AtomicUsize = AtomicUsize::new(0);
static WANT: AtomicU32 = AtomicU32::new(NONE);
static HITS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static FIXES: AtomicU64 = AtomicU64::new(0);
static ROLL_FIXES: AtomicU64 = AtomicU64::new(0);
static LAST_FROM: AtomicU32 = AtomicU32::new(NONE);

#[repr(C, align(16))]
struct Ctx(CONTEXT);

/// Called from the vectored handler for STATUS_SINGLE_STEP. Returns true when one of
/// our breakpoints fired (and has been handled).
///
/// # Safety
/// `ctx` must be the exception context of the current thread.
pub unsafe fn on_single_step(ctx: &mut CONTEXT) -> bool {
    let bits = ctx.Dr6 & 0xF;
    if bits == 0 {
        return false;
    }
    let mut ours = false;
    for i in 0..SLOTS {
        if bits & (1 << i) == 0 {
            continue;
        }
        let addr = ADDR[i].load(Relaxed);
        if addr == 0 {
            continue;
        }
        ours = true;
        HITS[i].fetch_add(1, Relaxed);
        let kind = KIND[i].load(Relaxed);
        if kind != WRITE {
            if ctx.Rip as usize != addr {
                continue;
            }
            let (what, cur, fixed) = match kind {
                EXEC_ROLL_OUT => fix_roll_out(ctx),
                EXEC_HIDDEN_MAP => fix_r12(ctx, true, 2, "concealment roll"),
                _ => fix_r12(ctx, false, 3, "second modifier roll (recorded only)"),
            };
            super::events::hit(ctx, what, addr, cur, fixed);
            super::guard::record_hit(ctx, addr, 2);
            // Resume flag: run the instruction instead of breaking on it again.
            ctx.EFlags |= 0x1_0000;
            continue;
        }
        let mut cur = [0xEEu8; 1];
        let _ = super::mem::read_into(addr, &mut cur);
        let fixed = fix(i);
        super::events::hit(ctx, "nightlord write", addr, cur[0], fixed);
        super::guard::record_hit(ctx, addr, 2);
    }
    if ours {
        ctx.Dr6 &= !0xF;
    }
    ours
}

/// At the end of the roll: rewrite the Nightlord (only a real roll, 0..=9) and the
/// Everdark flag through the two result pointers. Returns (label, rolled, changed).
unsafe fn fix_roll_out(ctx: &CONTEXT) -> (&'static str, u8, bool) {
    let rbp = ctx.Rbp as usize;
    let (Some(p_lord), Some(p_dark)) = (
        super::mem::read::<usize>(rbp + 0x58),
        super::mem::read::<usize>(rbp + 0x60),
    ) else {
        return ("nightlord roll (no result pointers)", 0xEE, false);
    };
    let (Some(lord), Some(dark)) = (super::mem::read::<u8>(p_lord), super::mem::read::<u8>(p_dark))
    else {
        return ("nightlord roll (results unreadable)", 0xEE, false);
    };
    ROLLED[0].store(lord as u32, Relaxed);
    ROLLED[1].store(dark as u32, Relaxed);
    let mut changed = false;
    let mut now = lord;
    let want = WANT.load(Relaxed);
    if want < NONE && lord <= 9 && lord as u32 != want {
        std::ptr::write_volatile(p_lord as *mut u8, want as u8);
        LAST_FROM.store(lord as u32, Relaxed);
        ROLL_FIXES.fetch_add(1, Relaxed);
        now = want as u8;
        changed = true;
    }
    let dark_want = WANT_EVERDARK.load(Relaxed);
    let mut dark_now = dark;
    if dark_want < NONE && now <= 9 && !NO_EVERDARK.contains(&now) && dark as u32 != dark_want {
        std::ptr::write_volatile(p_dark as *mut u8, dark_want as u8);
        OPTION_FIXES.fetch_add(1, Relaxed);
        dark_now = dark_want as u8;
        changed = true;
    }
    FINAL[0].store(now as u32, Relaxed);
    FINAL[1].store(dark_now as u32, Relaxed);
    ("nightlord roll (value=nightlord; everdark flag follows)", lord, changed)
}

/// At the exit of a modifier roll: set r12b (the result) to the wanted 0/1, only when
/// called from the expedition setup (return address in the game's setup code).
unsafe fn fix_r12(
    ctx: &mut CONTEXT,
    change: bool,
    slot: usize,
    label: &'static str,
) -> (&'static str, u8, bool) {
    let cur = (ctx.R12 & 0xff) as u8;
    ROLLED[slot].store(cur as u32, Relaxed);
    // Frame at the exit block: 0x40 locals and five pushes below the return address.
    let (base, _) = super::guard::image();
    let ret = super::mem::read::<u64>(ctx.Rsp as usize + 0x68).unwrap_or(0);
    let from_setup = ret >= base + SETUP_CODE.0 && ret < base + SETUP_CODE.1;
    if !from_setup {
        return ("modifier roll from elsewhere (kept)", cur, false);
    }
    let w = if change { concealment(cur as u32) } else { cur as u32 };
    if cur as u32 == w {
        FINAL[slot].store(cur as u32, Relaxed);
        return (label, cur, false);
    }
    FINAL[slot].store(w, Relaxed);
    ctx.R12 = (ctx.R12 & !0xff) | w as u64;
    OPTION_FIXES.fetch_add(1, Relaxed);
    (label, cur, true)
}

/// The concealment roll (exe+0xe73190) gives one of three results: 0 nothing hidden,
/// 1 the map's points of interest hidden, 2 the Nightlord hidden. Work out the result
/// for the requested options from what the game rolled.
fn concealment(cur: u32) -> u32 {
    let map = WANT_HIDDEN_MAP.load(Relaxed);
    let lord = WANT_HIDDEN_LORD.load(Relaxed);
    match (map, lord) {
        (1, _) => CONCEAL_MAP,
        (_, 1) => CONCEAL_LORD,
        (0, 0) => 0,
        (0, _) if cur == CONCEAL_MAP => 0,
        (_, 0) if cur == CONCEAL_LORD => 0,
        _ => cur,
    }
}

/// Expedition setup code that calls the modifier rolls (exe 1.3.3.0).
const SETUP_CODE: (u64, u64) = (0xb40000, 0xb70000);

/// Put the wanted value back into slot `i` if its object is still the one we watch.
fn fix(i: usize) -> bool {
    let want = WANT.load(Relaxed);
    let addr = ADDR[i].load(Relaxed);
    if want >= NONE || addr == 0 || FIXABLE.load(Relaxed) & (1 << i) == 0 {
        return false;
    }
    let mut vt = [0u8; 8];
    if !super::mem::read_into(OBJ[i].load(Relaxed), &mut vt)
        || usize::from_le_bytes(vt) != VT.load(Relaxed)
    {
        return false;
    }
    let mut cur = [0u8; 1];
    // Only a real roll (a Nightlord index) is replaced. 0xff is the game resetting the
    // field to "not rolled yet"; turning that into a value makes the game skip work.
    if !super::mem::read_into(addr, &mut cur) || cur[0] as u32 == want || cur[0] > 9 {
        return false;
    }
    // SAFETY: the byte lies in a live object identified by its vtable just above;
    // the game itself just wrote it, so the memory is writable.
    unsafe { ptr::write_volatile(addr as *mut u8, want as u8) };
    LAST_FROM.store(cur[0] as u32, Relaxed);
    FIXES.fetch_add(1, Relaxed);
    true
}

/// What an execute breakpoint does.
#[derive(Clone, Copy, Debug)]
pub enum Exec {
    RollOut,
    Concealment,
    SecondModifier,
}

/// Execute breakpoints on `rolls` (instruction address, register holding the rolled
/// value), then watch `obj + off` for each object in the remaining slots; objects must
/// start with `vt`. Bit i of `fixable` lets objs[i] be corrected; the others are only
/// recorded. Empty lists remove all breakpoints. Returns (threads updated, threads seen).
pub fn watch(
    rolls: &[(usize, Exec)],
    objs: &[usize],
    fixable: u32,
    vt: usize,
    off: usize,
) -> (usize, usize) {
    let rolls = &rolls[..rolls.len().min(SLOTS)];
    let mut fix_mask = 0;
    for i in 0..SLOTS {
        if let Some(&(a, r)) = rolls.get(i) {
            KIND[i].store(
                match r {
                    Exec::RollOut => EXEC_ROLL_OUT,
                    Exec::Concealment => EXEC_HIDDEN_MAP,
                    Exec::SecondModifier => EXEC_HIDDEN_LORD,
                },
                Relaxed,
            );
            OBJ[i].store(0, Relaxed);
            ADDR[i].store(a, Relaxed);
            continue;
        }
        let k = i - rolls.len();
        let o = objs.get(k).copied().unwrap_or(0);
        if fixable & (1 << k) != 0 {
            fix_mask |= 1 << i;
        }
        KIND[i].store(WRITE, Relaxed);
        OBJ[i].store(o, Relaxed);
        ADDR[i].store(if o == 0 { 0 } else { o + off }, Relaxed);
    }
    FIXABLE.store(fix_mask, Relaxed);
    VT.store(vt, Relaxed);
    if super::guard::install().is_err() {
        return (0, 0);
    }
    refresh()
}

/// Apply the current breakpoints to every thread (new threads included).
pub fn refresh() -> (usize, usize) {
    let addrs: [usize; SLOTS] = std::array::from_fn(|i| ADDR[i].load(Relaxed));
    let mut dr7: u64 = 0;
    for (i, a) in addrs.iter().enumerate() {
        if *a != 0 {
            // Local enable; LEN = 00 (1 byte); RW = 01 (write) or 00 (execute).
            let rw = if KIND[i].load(Relaxed) == WRITE { 0b01 } else { 0b00 };
            dr7 |= (1 << (2 * i)) | (rw << (16 + 4 * i));
        }
    }
    let (mut ok, mut seen) = (0, 0);
    // SAFETY: plain Toolhelp/thread APIs on threads of our own process.
    unsafe {
        let me = GetCurrentThreadId();
        let pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return (0, 0);
        }
        let mut te: THREADENTRY32 = std::mem::zeroed();
        te.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap, &mut te) != 0;
        while more {
            if te.th32OwnerProcessID == pid && te.th32ThreadID != me {
                seen += 1;
                if set_thread(te.th32ThreadID, &addrs, dr7) {
                    ok += 1;
                }
            }
            more = Thread32Next(snap, &mut te) != 0;
        }
        CloseHandle(snap);
    }
    (ok, seen)
}

unsafe fn set_thread(tid: u32, addrs: &[usize; SLOTS], dr7: u64) -> bool {
    let h = OpenThread(
        THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME,
        0,
        tid,
    );
    if h.is_null() {
        return false;
    }
    let mut done = false;
    if SuspendThread(h) != u32::MAX {
        let mut c: Ctx = std::mem::zeroed();
        c.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
        if GetThreadContext(h, &mut c.0) != 0 {
            // Only our four slots: keep any other DR7 bits (there should be none).
            let mask: u64 = 0xFF | (0xFFFF << 16);
            if c.0.Dr7 & mask == dr7
                && c.0.Dr0 as usize == addrs[0]
                && c.0.Dr1 as usize == addrs[1]
                && c.0.Dr2 as usize == addrs[2]
                && c.0.Dr3 as usize == addrs[3]
            {
                done = true;
            } else {
                c.0.Dr0 = addrs[0] as u64;
                c.0.Dr1 = addrs[1] as u64;
                c.0.Dr2 = addrs[2] as u64;
                c.0.Dr3 = addrs[3] as u64;
                c.0.Dr7 = (c.0.Dr7 & !mask) | dr7;
                c.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
                done = SetThreadContext(h, &c.0) != 0;
            }
        }
        ResumeThread(h);
    }
    CloseHandle(h);
    done
}

pub fn set_want(want: Option<u8>, everdark: Option<bool>, hidden_map: Option<bool>, hidden_lord: Option<bool>) {
    let b = |v: Option<bool>| v.map_or(NONE, u32::from);
    WANT.store(want.map_or(NONE, u32::from), Relaxed);
    WANT_EVERDARK.store(b(everdark), Relaxed);
    WANT_HIDDEN_MAP.store(b(hidden_map), Relaxed);
    WANT_HIDDEN_LORD.store(b(hidden_lord), Relaxed);
}

/// Watched data addresses (write slots only).
pub fn watched() -> Vec<usize> {
    (0..SLOTS)
        .filter(|&i| KIND[i].load(Relaxed) == WRITE)
        .map(|i| ADDR[i].load(Relaxed))
        .filter(|&a| a != 0)
        .collect()
}

/// Forget the rolled values (a new departure is being prepared).
pub fn clear_rolled() {
    for v in ROLLED.iter().chain(FINAL.iter()) {
        v.store(NONE, Relaxed);
    }
}

/// Values the coming expedition uses (after our changes): Nightlord, everdark flag,
/// hidden map, hidden Nightlord. None: not rolled since `clear_rolled`.
pub fn final_values() -> [Option<u8>; 4] {
    std::array::from_fn(|i| {
        let v = FINAL[i].load(Relaxed);
        (v < NONE).then_some(v as u8)
    })
}

/// Hits per slot, field corrections, roll corrections, value last overwritten.
pub struct Stats {
    pub hits: [u64; SLOTS],
    pub fixes: u64,
    pub roll_fixes: u64,
    pub option_fixes: u64,
    pub last: Option<u8>,
    /// Last rolled: Nightlord, everdark flag, hidden map, hidden Nightlord.
    pub rolled: [Option<u8>; 4],
}

pub fn stats() -> Stats {
    let last = LAST_FROM.load(Relaxed);
    Stats {
        hits: std::array::from_fn(|i| HITS[i].load(Relaxed)),
        fixes: FIXES.load(Relaxed),
        roll_fixes: ROLL_FIXES.load(Relaxed),
        option_fixes: OPTION_FIXES.load(Relaxed),
        last: (last < NONE).then_some(last as u8),
        rolled: std::array::from_fn(|i| {
            let v = ROLLED[i].load(Relaxed);
            (v < NONE).then_some(v as u8)
        }),
    }
}
