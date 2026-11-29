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
const EXEC_RCX: u32 = 1;
const EXEC_RDX: u32 = 2;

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
            let reg = if kind == EXEC_RCX {
                &mut ctx.Rcx
            } else {
                &mut ctx.Rdx
            };
            let cur = (*reg & 0xff) as u8;
            let fixed = fix_roll(reg);
            super::events::hit(ctx, "nightlord roll", addr, cur, fixed);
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

/// Replace the rolled Nightlord in the low byte of `reg` (only a real roll, 0..=9).
fn fix_roll(reg: &mut u64) -> bool {
    let want = WANT.load(Relaxed);
    let cur = (*reg & 0xff) as u32;
    if want >= NONE || cur > 9 || cur == want {
        return false;
    }
    *reg = (*reg & !0xff) | want as u64;
    LAST_FROM.store(cur, Relaxed);
    ROLL_FIXES.fetch_add(1, Relaxed);
    true
}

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

/// Which register an execute breakpoint rewrites.
#[derive(Clone, Copy)]
pub enum Reg {
    Cl,
    Dl,
}

/// Execute breakpoints on `rolls` (instruction address, register holding the rolled
/// value), then watch `obj + off` for each object in the remaining slots; objects must
/// start with `vt`. Bit i of `fixable` lets objs[i] be corrected; the others are only
/// recorded. Empty lists remove all breakpoints. Returns (threads updated, threads seen).
pub fn watch(
    rolls: &[(usize, Reg)],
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
                    Reg::Cl => EXEC_RCX,
                    Reg::Dl => EXEC_RDX,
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

pub fn set_want(want: Option<u8>) {
    WANT.store(want.map_or(NONE, u32::from), Relaxed);
}

/// Watched data addresses (write slots only).
pub fn watched() -> Vec<usize> {
    (0..SLOTS)
        .filter(|&i| KIND[i].load(Relaxed) == WRITE)
        .map(|i| ADDR[i].load(Relaxed))
        .filter(|&a| a != 0)
        .collect()
}

/// Hits per slot, field corrections, roll corrections, value last overwritten.
pub struct Stats {
    pub hits: [u64; SLOTS],
    pub fixes: u64,
    pub roll_fixes: u64,
    pub last: Option<u8>,
}

pub fn stats() -> Stats {
    let last = LAST_FROM.load(Relaxed);
    Stats {
        hits: std::array::from_fn(|i| HITS[i].load(Relaxed)),
        fixes: FIXES.load(Relaxed),
        roll_fixes: ROLL_FIXES.load(Relaxed),
        last: (last < NONE).then_some(last as u8),
    }
}
