//! Windows entry point and worker thread.

mod game;
mod guard;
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

const LOG_FILE: &str = "seed_to_map.log";
const LOG_LIMIT: u64 = 4 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(250);
/// Disarm the observer if the game reads watched rows this often (per 10 s).
const HOT_LIMIT: u64 = 60_000;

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
    let what = if let Some((r, o)) = t.play_area.row_of(c.addr) {
        format!("LotResultPlayAreaParam row {} +{o:#x}", t.play_area.ids[r])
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
    format!(
        "reader at exe+{:#x} read {what}\n  regs: {}\n  code[rip-{}..rip+{}]: {}\n  stack: {}",
        c.rip - base,
        regs.join(" "),
        guard::CODE_BEFORE,
        guard::CODE_AFTER,
        hex(&c.code),
        stack.join(" ")
    )
}

fn run() {
    let Some(dir) = dll_dir() else { return };
    if let Ok(mut g) = LOG.lock() {
        *g = Some(dir.join(LOG_FILE));
    }
    log(&format!(
        "Seed to Map {} starting; files live in {}",
        crate::VERSION,
        dir.display()
    ));
    let exe = game::exe_path();
    let version = game::exe_version().unwrap_or_else(|| "unknown".into());
    log(&format!("game: {exe} (file version {version})"));
    if !exe.to_ascii_lowercase().ends_with("nightreign.exe") {
        log("not nightreign.exe; Seed to Map stays inactive");
        return;
    }
    if version != game::SUPPORTED_EXE {
        log(&format!(
            "unsupported nightreign.exe version {version} (supported: {}); Seed to Map stays inactive and the game is untouched",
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
        match game::find_tables(base) {
            Ok(t) => break t,
            Err(e) => {
                if e != last_note {
                    log(&format!("waiting for game data: {e}"));
                    last_note = e;
                }
                if now_ms() - started > 15 * 60 * 1000 {
                    log("game data never became recognisable; Seed to Map stays inactive");
                    return;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    };
    log(&format!(
        "found MapPatternSet ({} rows of {} bytes, file {:#x}, slot {:#x}) and LotResultPlayAreaParam ({} rows of {} bytes, file {:#x}, slot {:#x})",
        tables.sets.ids.len(),
        tables.sets.row_size,
        tables.sets.file,
        tables.sets.slot,
        tables.play_area.ids.len(),
        tables.play_area.row_size,
        tables.play_area.file,
        tables.play_area.slot
    ));

    // SAFETY: trivial.
    let me = unsafe { GetCurrentThreadId() };
    let ranges = [
        (tables.play_area.data, tables.play_area.data_end()),
        (tables.sets.data, tables.sets.data_end()),
    ];
    match guard::arm((base, end), &ranges, me) {
        Ok(n) => log(&format!("map observer armed on {n} pages")),
        Err(e) => log(&format!(
            "map observer NOT armed ({e}); maps cannot be recorded or verified"
        )),
    }

    let mut adapter = game::Adapter {
        base,
        tables,
        pending_reads: Vec::new(),
    };
    let mut ctl = Controller::new(catalogue, dir, Box::new(|s: &str| log(s)));
    ctl.report_coverage(&mut adapter);

    let mut cursor = 0u64;
    let mut seen = [false; guard::CAPTURES];
    let mut events = Vec::new();
    let mut window_start = now_ms();
    let mut window_base = guard::total_hits();
    let mut last_phase = None;
    let mut pa: BTreeMap<i32, u32> = BTreeMap::new();
    let mut sets: BTreeMap<(i32, usize), u32> = BTreeMap::new();
    let mut last_reads_log = 0u64;
    loop {
        events.clear();
        let lost = guard::drain(&mut cursor, &mut events);
        if lost > 0 {
            log(&format!("observer: {lost} events lost (ring overflow)"));
        }
        for &(addr, _rip) in &events {
            if let Some((r, _)) = adapter.tables.play_area.row_of(addr) {
                let id = adapter.tables.play_area.ids[r];
                adapter.pending_reads.push(id);
                *pa.entry(id).or_default() += 1;
            } else if let Some((r, off)) = adapter.tables.sets.row_of(addr) {
                *sets.entry((adapter.tables.sets.ids[r], off)).or_default() += 1;
            }
        }
        if (!pa.is_empty() || !sets.is_empty()) && now_ms() - last_reads_log >= 5_000 {
            let pa_s: Vec<String> = pa
                .iter()
                .take(60)
                .map(|(p, n)| format!("{}x{n}", website_id(*p)))
                .collect();
            let set_s: Vec<String> = sets
                .iter()
                .take(60)
                .map(|((r, o), n)| format!("{r}+{o:#x}x{n}"))
                .collect();
            log(&format!(
                "observed reads: patterns [{}{}] MapPatternSet [{}{}]",
                pa_s.join(" "),
                if pa.len() > 60 { " ..." } else { "" },
                set_s.join(" "),
                if sets.len() > 60 { " ..." } else { "" }
            ));
            pa.clear();
            sets.clear();
            last_reads_log = now_ms();
        }
        for c in guard::take_captures(&mut seen) {
            log(&describe_capture(c, base, end, &adapter.tables));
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
        if last_phase != Some(phase) {
            log(&format!("phase: {phase:?}"));
            last_phase = Some(phase);
        }
        ctl.tick(&mut adapter, t);
        std::thread::sleep(TICK);
    }
}

unsafe extern "system" fn thread_main(_: *mut core::ffi::c_void) -> u32 {
    if std::panic::catch_unwind(run).is_err() {
        log("internal error (panic); Seed to Map stopped. If an override was active it stays until the game restarts.");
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
