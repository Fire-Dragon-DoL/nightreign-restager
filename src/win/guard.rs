//! Read observer: guard pages over the param rows the game reads when it builds an
//! expedition. No game code is patched; a vectored exception handler notes the
//! address, re-arms the page after one instruction (trap flag) and lets the game go on.
//!
//! The handler only touches fixed-size static tables (no allocation, no locks).

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use windows_sys::Win32::Foundation::{STATUS_GUARD_PAGE_VIOLATION, STATUS_SINGLE_STEP};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, RtlLookupFunctionEntry, RtlVirtualUnwind, CONTEXT,
    EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_GUARD};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

const PAGE: usize = 0x1000;
const MAX_PAGES: usize = 256;
const MAX_WATCH: usize = 8;
const RING: usize = 16384;
const THREADS: usize = 256;
pub const CAPTURES: usize = 64;
pub const CODE_BEFORE: usize = 96;
pub const CODE_AFTER: usize = 160;
pub const STACK_WORDS: usize = 160;

const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;
const TRAP_FLAG: u32 = 0x100;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static ARMED: AtomicBool = AtomicBool::new(false);
static IGNORE_TID: AtomicU32 = AtomicU32::new(0);
static IMAGE: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

static PAGE_COUNT: AtomicUsize = AtomicUsize::new(0);
static PAGES: [AtomicUsize; MAX_PAGES] = [const { AtomicUsize::new(0) }; MAX_PAGES];
static PROTECT: [AtomicU32; MAX_PAGES] = [const { AtomicU32::new(0) }; MAX_PAGES];

/// Watched byte ranges: [start, end).
static WATCH: [[AtomicUsize; 2]; MAX_WATCH] =
    [const { [AtomicUsize::new(0), AtomicUsize::new(0)] }; MAX_WATCH];

static EV_ADDR: [AtomicUsize; RING] = [const { AtomicUsize::new(0) }; RING];
static EV_RIP: [AtomicUsize; RING] = [const { AtomicUsize::new(0) }; RING];
static EV_SEQ: [AtomicU64; RING] = [const { AtomicU64::new(0) }; RING];
static EV_WRITE: AtomicU64 = AtomicU64::new(0);
/// Every guard hit on our pages, watched or not (drives the rate limit).
static EV_HITS: AtomicU64 = AtomicU64::new(0);

static PEND_TID: [AtomicU32; THREADS] = [const { AtomicU32::new(0) }; THREADS];
static PEND_PAGE: [[AtomicUsize; 2]; THREADS] =
    [const { [AtomicUsize::new(0), AtomicUsize::new(0)] }; THREADS];

pub struct Capture {
    /// 0 = observed table read, 1 = pinned field read, 2 = pinned field write.
    pub kind: u8,
    pub rip: usize,
    pub addr: usize,
    pub regs: [u64; 16],
    pub code: [u8; CODE_BEFORE + CODE_AFTER],
    pub stack: [u64; STACK_WORDS],
    /// Return addresses found by unwinding (only for readers inside UNWIND_RANGE).
    pub frames: [u64; FRAMES],
    /// Nonvolatile registers of each unwound frame: rbx rbp rsi rdi r12 r13 r14 r15.
    pub frame_regs: [[u64; 8]; FRAMES],
}

pub const FRAMES: usize = 16;
/// Unwind the call stack only for reads made by the map draw (exe 1.3.3.0 RVAs).
const UNWIND_RANGE: (usize, usize) = (0x6b2aa0, 0x6b4d00);

/// Unique-RIP captures. A slot is claimed with CAP_STATE 0 -> 1, filled, then set to 2.
static CAP_STATE: [AtomicU32; CAPTURES] = [const { AtomicU32::new(0) }; CAPTURES];
static CAP_RIP: [AtomicUsize; CAPTURES] = [const { AtomicUsize::new(0) }; CAPTURES];
static mut CAP_DATA: [Capture; CAPTURES] = [const {
    Capture {
        kind: 0,
        rip: 0,
        addr: 0,
        regs: [0; 16],
        code: [0; CODE_BEFORE + CODE_AFTER],
        stack: [0; STACK_WORDS],
        frames: [0; FRAMES],
        frame_regs: [[0; 8]; FRAMES],
    }
}; CAPTURES];

fn page_index(addr: usize) -> Option<usize> {
    let p = addr & !(PAGE - 1);
    // PAGES[..n] is sorted (see `arm`): binary search.
    let n = PAGE_COUNT.load(Acquire);
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let v = PAGES[mid].load(Relaxed);
        if v == p {
            return Some(mid);
        }
        if v < p {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    None
}

fn watched(addr: usize) -> bool {
    WATCH
        .iter()
        .any(|w| addr >= w[0].load(Relaxed) && addr < w[1].load(Relaxed))
}

fn guard(i: usize) {
    let mut old = 0u32;
    let prot = PROTECT[i].load(Relaxed) | PAGE_GUARD;
    // SAFETY: the page belongs to a committed param allocation recorded at arm time.
    unsafe { VirtualProtect(PAGES[i].load(Relaxed) as _, PAGE, prot, &mut old) };
}

fn unguard(i: usize) {
    let mut old = 0u32;
    // SAFETY: as above; restores the protection recorded at arm time.
    unsafe {
        VirtualProtect(
            PAGES[i].load(Relaxed) as _,
            PAGE,
            PROTECT[i].load(Relaxed),
            &mut old,
        )
    };
}

fn pending_slot(tid: u32, claim: bool) -> Option<usize> {
    let h = (tid as usize).wrapping_mul(2654435761) % THREADS;
    for k in 0..THREADS {
        let i = (h + k) % THREADS;
        let t = PEND_TID[i].load(Acquire);
        if t == tid {
            return Some(i);
        }
        if t == 0 {
            if !claim {
                return None;
            }
            if PEND_TID[i]
                .compare_exchange(0, tid, AcqRel, Acquire)
                .is_ok()
            {
                return Some(i);
            }
            if PEND_TID[i].load(Acquire) == tid {
                return Some(i);
            }
        }
    }
    None
}

unsafe fn capture(
    rip: usize,
    addr: usize,
    ctx: &windows_sys::Win32::System::Diagnostics::Debug::CONTEXT,
    kind: u8,
) {
    let (base, end) = (IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed));
    if rip < base + CODE_BEFORE || rip + CODE_AFTER > end {
        return;
    }
    for i in 0..CAPTURES {
        let r = CAP_RIP[i].load(Acquire);
        if r == rip {
            return;
        }
        if r == 0 && CAP_RIP[i].compare_exchange(0, rip, AcqRel, Acquire).is_ok() {
            if CAP_STATE[i]
                .compare_exchange(0, 1, AcqRel, Acquire)
                .is_err()
            {
                return;
            }
            // SAFETY: slot i is exclusively ours (state 1); the code range lies inside the
            // game image, and the stack words above RSP belong to this thread's live stack.
            let slot = &mut *ptr::addr_of_mut!(CAP_DATA[i]);
            slot.kind = kind;
            slot.rip = rip;
            slot.addr = addr;
            slot.regs = [
                ctx.Rax, ctx.Rbx, ctx.Rcx, ctx.Rdx, ctx.Rsi, ctx.Rdi, ctx.Rbp, ctx.Rsp, ctx.R8,
                ctx.R9, ctx.R10, ctx.R11, ctx.R12, ctx.R13, ctx.R14, ctx.R15,
            ];
            // Fault-proof copies (ReadProcessMemory fails instead of faulting).
            let _ = super::mem::read_into(rip - CODE_BEFORE, &mut slot.code);
            let words =
                std::slice::from_raw_parts_mut(slot.stack.as_mut_ptr() as *mut u8, STACK_WORDS * 8);
            let _ = super::mem::read_into(ctx.Rsp as usize, words);
            if kind != 0 || (rip >= base + UNWIND_RANGE.0 && rip < base + UNWIND_RANGE.1) {
                unwind(ctx, base, end, &mut slot.frames, &mut slot.frame_regs);
            }
            CAP_STATE[i].store(2, Release);
            return;
        }
    }
}

/// Walk the stack with the image's unwind data. Stops at the first frame outside
/// the game image or with an implausible stack pointer.
unsafe fn unwind(
    ctx: &CONTEXT,
    base: usize,
    end: usize,
    out: &mut [u64; FRAMES],
    regs: &mut [[u64; 8]; FRAMES],
) {
    let mut c: CONTEXT = *ctx;
    let stack_lo = ctx.Rsp;
    let stack_hi = ctx.Rsp + 0x10_0000;
    for (k, slot) in out.iter_mut().enumerate() {
        let pc = c.Rip;
        if (pc as usize) < base || (pc as usize) >= end || c.Rsp < stack_lo || c.Rsp > stack_hi {
            break;
        }
        *slot = pc;
        regs[k] = [c.Rbx, c.Rbp, c.Rsi, c.Rdi, c.R12, c.R13, c.R14, c.R15];
        let mut img = 0u64;
        let f = RtlLookupFunctionEntry(pc, &mut img, std::ptr::null_mut());
        if f.is_null() {
            let mut ra = [0u8; 8];
            if !super::mem::read_into(c.Rsp as usize, &mut ra) {
                break;
            }
            c.Rip = u64::from_le_bytes(ra);
            c.Rsp += 8;
        } else {
            let mut hd = std::ptr::null_mut();
            let mut est = 0u64;
            RtlVirtualUnwind(
                0,
                img,
                pc,
                f,
                &mut c,
                &mut hd,
                &mut est,
                std::ptr::null_mut(),
            );
        }
    }
}

unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    let rec = &*(*info).ExceptionRecord;
    let ctx = &mut *(*info).ContextRecord;
    if rec.ExceptionCode == STATUS_GUARD_PAGE_VIOLATION {
        let addr = rec.ExceptionInformation[1];
        let pin_page = PIN_PAGE.load(Acquire);
        if pin_page != 0 && addr & !(PAGE - 1) == pin_page {
            PIN_HITS.fetch_add(1, Relaxed);
            let field = PIN_ADDR.load(Relaxed);
            if addr <= field && field < addr + 8 {
                let kind = if rec.ExceptionInformation[0] == 1 {
                    2
                } else {
                    1
                };
                if kind == 2 {
                    PIN_WRITES.fetch_add(1, Relaxed);
                }
                capture(ctx.Rip as usize, addr, ctx, kind);
            }
            if PIN_ARMED.load(Acquire) {
                if let Some(s) = pending_slot(GetCurrentThreadId(), true) {
                    if PEND_PAGE[s][0].load(Relaxed) == 0 {
                        PEND_PAGE[s][0].store(pin_page, Relaxed);
                    } else {
                        PEND_PAGE[s][1].store(pin_page, Relaxed);
                    }
                    ctx.EFlags |= TRAP_FLAG;
                }
            }
            return CONTINUE_EXECUTION;
        }
        let Some(pi) = page_index(addr) else {
            return CONTINUE_SEARCH;
        };
        EV_HITS.fetch_add(1, Relaxed);
        let tid = GetCurrentThreadId();
        if watched(addr) && tid != IGNORE_TID.load(Relaxed) {
            let n = EV_WRITE.fetch_add(1, AcqRel);
            let i = (n as usize) % RING;
            EV_ADDR[i].store(addr, Relaxed);
            EV_RIP[i].store(ctx.Rip as usize, Relaxed);
            EV_SEQ[i].store(n + 1, Release);
            capture(ctx.Rip as usize, addr, ctx, 0);
        }
        // The OS removed the guard from this page; put it back after one instruction.
        if ARMED.load(Acquire) {
            if let Some(s) = pending_slot(tid, true) {
                let page = PAGES[pi].load(Relaxed);
                if PEND_PAGE[s][0].load(Relaxed) == 0 {
                    PEND_PAGE[s][0].store(page, Relaxed);
                } else {
                    PEND_PAGE[s][1].store(page, Relaxed);
                }
                ctx.EFlags |= TRAP_FLAG;
            }
        }
        return CONTINUE_EXECUTION;
    }
    if rec.ExceptionCode == STATUS_SINGLE_STEP {
        let tid = GetCurrentThreadId();
        let Some(s) = pending_slot(tid, false) else {
            return CONTINUE_SEARCH;
        };
        let a = PEND_PAGE[s][0].swap(0, AcqRel);
        let b = PEND_PAGE[s][1].swap(0, AcqRel);
        if a == 0 && b == 0 {
            return CONTINUE_SEARCH;
        }
        ctx.EFlags &= !TRAP_FLAG;
        let pin_page = PIN_PAGE.load(Acquire);
        for p in [a, b] {
            if p == 0 {
                continue;
            }
            if p == pin_page {
                // The instruction that touched the field has run; undo a new roll at once.
                pin_fix();
                if PIN_ARMED.load(Acquire) {
                    pin_guard(true);
                }
            } else if ARMED.load(Acquire) {
                if let Some(i) = page_index(p) {
                    guard(i);
                }
            }
        }
        return CONTINUE_EXECUTION;
    }
    CONTINUE_SEARCH
}

/// Install the handler once and arm guard pages over the watched ranges.
/// `ranges` must lie in committed heap memory that stays allocated for the process lifetime.
pub fn arm(
    image: (usize, usize),
    ranges: &[(usize, usize)],
    ignore_tid: u32,
) -> Result<usize, String> {
    if PAGE_COUNT.load(Acquire) != 0 {
        return Err("observer already armed".into());
    }
    IMAGE[0].store(image.0, Relaxed);
    IMAGE[1].store(image.1, Relaxed);
    IGNORE_TID.store(ignore_tid, Relaxed);
    let mut pages = Vec::new();
    for (k, &(s, e)) in ranges.iter().take(MAX_WATCH).enumerate() {
        WATCH[k][0].store(s, Relaxed);
        WATCH[k][1].store(e, Relaxed);
        let mut p = s & !(PAGE - 1);
        while p < e {
            if !pages.contains(&p) {
                pages.push(p);
            }
            p += PAGE;
        }
    }
    pages.sort_unstable();
    pages.dedup();
    if pages.len() > MAX_PAGES {
        return Err(format!("{} pages to watch, limit {MAX_PAGES}", pages.len()));
    }
    for (i, &p) in pages.iter().enumerate() {
        let m = super::mem::query(p).ok_or("VirtualQuery failed")?;
        if m.Protect & PAGE_GUARD != 0 {
            return Err(format!("page {p:#x} is already guarded by someone else"));
        }
        PAGES[i].store(p, Relaxed);
        PROTECT[i].store(m.Protect, Relaxed);
    }
    PAGE_COUNT.store(pages.len(), Release);
    if let Err(e) = install() {
        PAGE_COUNT.store(0, Release);
        return Err(e);
    }
    rearm();
    Ok(pages.len())
}

fn install() -> Result<(), String> {
    if !INSTALLED.swap(true, AcqRel) {
        // SAFETY: handler is a valid PVECTORED_EXCEPTION_HANDLER for the process lifetime.
        let h = unsafe { AddVectoredExceptionHandler(1, Some(handler)) };
        if h.is_null() {
            INSTALLED.store(false, Release);
            return Err("AddVectoredExceptionHandler failed".into());
        }
    }
    Ok(())
}

// ---- Pinned byte -------------------------------------------------------------------
// One byte of a heap object (the rolled Deep of Night Nightlord) is kept at a wanted
// value: its page is guarded, and right after any instruction touches the page the
// handler rewrites the byte if it changed. The owning object is re-identified by its
// vtable before every write, so a freed and reused page is never modified.

const PIN_NONE: u32 = 0x100;
static PIN_PAGE: AtomicUsize = AtomicUsize::new(0);
static PIN_PROT: AtomicU32 = AtomicU32::new(0);
static PIN_ADDR: AtomicUsize = AtomicUsize::new(0);
static PIN_OBJ: AtomicUsize = AtomicUsize::new(0);
static PIN_VT: AtomicUsize = AtomicUsize::new(0);
static PIN_WANT: AtomicU32 = AtomicU32::new(PIN_NONE);
static PIN_ARMED: AtomicBool = AtomicBool::new(false);
static PIN_HITS: AtomicU64 = AtomicU64::new(0);
static PIN_WRITES: AtomicU64 = AtomicU64::new(0);
static PIN_FIXES: AtomicU64 = AtomicU64::new(0);
static PIN_LAST_FROM: AtomicU32 = AtomicU32::new(PIN_NONE);

fn pin_guard(on: bool) {
    let page = PIN_PAGE.load(Acquire);
    if page == 0 {
        return;
    }
    let prot = PIN_PROT.load(Relaxed) | if on { PAGE_GUARD } else { 0 };
    let mut old = 0u32;
    // SAFETY: the page held the pinned object when pinned; VirtualProtect fails harmlessly otherwise.
    unsafe { VirtualProtect(page as _, PAGE, prot, &mut old) };
}

/// Rewrite the byte if it differs from the wanted value. The page must be unguarded.
fn pin_fix() -> bool {
    let want = PIN_WANT.load(Relaxed);
    let addr = PIN_ADDR.load(Relaxed);
    if want >= PIN_NONE || addr == 0 {
        return false;
    }
    let mut vt = [0u8; 8];
    if !super::mem::read_into(PIN_OBJ.load(Relaxed), &mut vt)
        || usize::from_le_bytes(vt) != PIN_VT.load(Relaxed)
    {
        return false;
    }
    let mut cur = [0u8; 1];
    if !super::mem::read_into(addr, &mut cur) || cur[0] as u32 == want {
        return false;
    }
    // SAFETY: the address lies in the live object identified above, in read-write memory.
    unsafe { ptr::write_volatile(addr as *mut u8, want as u8) };
    PIN_LAST_FROM.store(cur[0] as u32, Relaxed);
    PIN_FIXES.fetch_add(1, Relaxed);
    true
}

/// Start keeping `obj + off` (a byte) at `want`. `obj` must start with vtable `vt`.
pub fn pin(obj: usize, vt: usize, off: usize, want: Option<u8>) -> Result<(), String> {
    unpin();
    let addr = obj + off;
    let page = addr & !(PAGE - 1);
    let m = super::mem::query(page).ok_or("VirtualQuery failed")?;
    if m.Protect & PAGE_GUARD != 0 {
        return Err(format!("page {page:#x} is already guarded"));
    }
    if page_index(page).is_some() {
        return Err("field shares a page with the map observer".into());
    }
    install()?;
    PIN_PROT.store(m.Protect, Relaxed);
    PIN_OBJ.store(obj, Relaxed);
    PIN_VT.store(vt, Relaxed);
    PIN_ADDR.store(addr, Relaxed);
    PIN_WANT.store(want.map_or(PIN_NONE, u32::from), Relaxed);
    PIN_PAGE.store(page, Release);
    pin_fix();
    PIN_ARMED.store(true, Release);
    pin_guard(true);
    Ok(())
}

pub fn unpin() {
    if PIN_ARMED.swap(false, AcqRel) {
        pin_guard(false);
    }
    PIN_PAGE.store(0, Release);
    PIN_ADDR.store(0, Release);
}

/// Run `f` with the pinned page unguarded (for our own reads of the pinned object).
pub fn with_pin_unguarded<R>(f: impl FnOnce() -> R) -> R {
    let armed = PIN_ARMED.load(Acquire);
    if armed {
        pin_guard(false);
    }
    let r = f();
    if armed && PIN_ARMED.load(Acquire) {
        pin_guard(true);
    }
    r
}

pub fn pinned() -> Option<usize> {
    PIN_ARMED.load(Acquire).then(|| PIN_ADDR.load(Relaxed))
}

/// Change the wanted value (None = observe only) and apply it now.
/// Returns Some(previous value) when the byte had to be rewritten.
pub fn pin_set(want: Option<u8>) -> Option<u8> {
    PIN_WANT.store(want.map_or(PIN_NONE, u32::from), Relaxed);
    if !PIN_ARMED.load(Acquire) {
        return None;
    }
    pin_guard(false);
    let fixed = pin_fix();
    pin_guard(true);
    fixed.then(|| PIN_LAST_FROM.load(Relaxed) as u8)
}

/// (page hits, writes to the field, corrections made, value last overwritten).
pub fn pin_stats() -> (u64, u64, u64, Option<u8>) {
    let last = PIN_LAST_FROM.load(Relaxed);
    (
        PIN_HITS.load(Relaxed),
        PIN_WRITES.load(Relaxed),
        PIN_FIXES.load(Relaxed),
        (last < PIN_NONE).then_some(last as u8),
    )
}

pub fn rearm() {
    ARMED.store(true, Release);
    for i in 0..PAGE_COUNT.load(Acquire) {
        guard(i);
    }
}

/// Remove all guards (the handler stays installed and harmless).
pub fn disarm() {
    ARMED.store(false, Release);
    for i in 0..PAGE_COUNT.load(Acquire) {
        unguard(i);
    }
}

pub fn is_armed() -> bool {
    ARMED.load(Acquire)
}

pub fn total_hits() -> u64 {
    EV_HITS.load(Relaxed)
}

/// Run `f` with guards removed (for our own reads and writes of watched memory).
pub fn with_disarmed<R>(f: impl FnOnce() -> R) -> R {
    let was = is_armed();
    if was {
        disarm();
    }
    let r = f();
    if was {
        rearm();
    }
    r
}

/// Drain events since `cursor`: (data address, instruction address). Returns new cursor and lost count.
pub fn drain(cursor: &mut u64, out: &mut Vec<(usize, usize)>) -> u64 {
    let head = EV_WRITE.load(Acquire);
    let mut lost = 0;
    if head.saturating_sub(*cursor) > RING as u64 {
        lost = head - *cursor - RING as u64;
        *cursor = head - RING as u64;
    }
    while *cursor < head {
        let i = (*cursor as usize) % RING;
        if EV_SEQ[i].load(Acquire) == *cursor + 1 {
            out.push((EV_ADDR[i].load(Relaxed), EV_RIP[i].load(Relaxed)));
        } else {
            lost += 1;
        }
        *cursor += 1;
    }
    lost
}

/// Captures that became complete since the last call (each returned once).
pub fn take_captures(seen: &mut [bool; CAPTURES]) -> Vec<&'static Capture> {
    let mut v = Vec::new();
    for i in 0..CAPTURES {
        if !seen[i] && CAP_STATE[i].load(Acquire) == 2 {
            seen[i] = true;
            // SAFETY: state 2 means the slot is fully written and never written again.
            v.push(unsafe { &*ptr::addr_of!(CAP_DATA[i]) });
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE,
    };

    #[test]
    fn observes_reads_rearms_and_ignores_own_thread() {
        // SAFETY: fresh private allocation used only by this test.
        let base = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                3 * PAGE,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        } as usize;
        assert_ne!(base, 0);
        // SAFETY: inside the allocation.
        unsafe { ptr::write_bytes(base as *mut u8, 7, 3 * PAGE) };
        // Watch bytes [base+0x800, base+0x1800): two pages.
        let me = unsafe { GetCurrentThreadId() };
        let n = arm((0, 0), &[(base + 0x800, base + 0x1800)], me).unwrap();
        assert_eq!(n, 2);
        // A different thread reads four times (two of them across the page boundary).
        let h = std::thread::spawn(move || {
            let mut s = 0u64;
            for a in [base + 0x900, base + 0x900, base + 0x1100, base + 0xFFC] {
                // SAFETY: inside the allocation; the guard is handled by our VEH.
                s += unsafe { ptr::read_volatile(a as *const u32) } as u64;
            }
            // Outside the watched range but on a guarded page: no event, still works.
            s += unsafe { ptr::read_volatile((base + 0x10) as *const u8) } as u64;
            // Unwatched, unguarded page.
            s += unsafe { ptr::read_volatile((base + 0x2100) as *const u8) } as u64;
            s
        });
        let s = h.join().unwrap();
        assert_eq!(s, 4 * 0x0707_0707 + 7 + 7);
        // Our own thread: no events recorded.
        let _ = unsafe { ptr::read_volatile((base + 0x900) as *const u8) };
        let mut cursor = 0;
        let mut out = Vec::new();
        assert_eq!(drain(&mut cursor, &mut out), 0);
        let addrs: Vec<usize> = out.iter().map(|e| e.0).collect();
        assert_eq!(
            addrs,
            vec![base + 0x900, base + 0x900, base + 0x1100, base + 0xFFC]
        );
        // Pages are guarded again after the reads.
        let m = super::super::mem::query(base + 0x1000).unwrap();
        assert_ne!(m.Protect & PAGE_GUARD, 0);
        // Our own writes go through with the guard lifted, then it is restored.
        assert!(
            !super::super::mem::write::<u32>(base + 0x900, 1),
            "guarded page must refuse plain writes"
        );
        assert!(with_disarmed(|| super::super::mem::write::<u32>(
            base + 0x900,
            0xABCD
        )));
        assert_ne!(
            super::super::mem::query(base + 0x800).unwrap().Protect & PAGE_GUARD,
            0
        );
        disarm();
        assert_eq!(super::super::mem::read::<u32>(base + 0x900), Some(0xABCD));
        assert_eq!(
            super::super::mem::query(base + 0x800).unwrap().Protect & PAGE_GUARD,
            0
        );
        // Unreadable memory is reported, not faulted on.
        assert_eq!(super::super::mem::read::<u64>(0x10), None);
        assert!(!super::super::mem::write::<u32>(0x10, 1));
    }
}
