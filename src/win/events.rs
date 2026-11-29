//! Exception-time event log: written directly from the vectored handler with a
//! pre-opened file handle and no allocation, so the last lines survive a crash.
//! File: seed_to_map_events.log next to the main log.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::*};
use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, WriteFile, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

static FILE: AtomicIsize = AtomicIsize::new(0);
static COUNT: AtomicU32 = AtomicU32::new(0);
const MAX_LINES: u32 = 400;

pub fn open(path: &std::path::Path) {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: valid NUL-terminated path; the handle lives for the process lifetime.
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ,
            std::ptr::null(),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if h != INVALID_HANDLE_VALUE {
        FILE.store(h as isize, Release);
    }
}

struct Buf {
    b: [u8; 512],
    n: usize,
}

impl Buf {
    fn s(&mut self, t: &str) -> &mut Self {
        for &c in t.as_bytes() {
            if self.n < self.b.len() {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
        self
    }
    fn x(&mut self, v: u64) -> &mut Self {
        self.s("0x");
        let mut started = false;
        for i in (0..16).rev() {
            let d = ((v >> (i * 4)) & 0xF) as u8;
            if d != 0 || started || i == 0 {
                started = true;
                let c = if d < 10 { b'0' + d } else { b'a' + d - 10 };
                if self.n < self.b.len() {
                    self.b[self.n] = c;
                    self.n += 1;
                }
            }
        }
        self
    }
}

/// Write one line: `t=<ms> tid=<id> <what> code=.. rip=.. (exe+..) addr=.. rsp=..`.
pub fn line(what: &str, code: u32, rip: u64, addr: u64, rsp: u64, base: u64, end: u64) {
    let h = FILE.load(Acquire);
    if h == 0 || COUNT.fetch_add(1, Relaxed) >= MAX_LINES {
        return;
    }
    let mut b = Buf { b: [0; 512], n: 0 };
    // SAFETY: plain query functions.
    let (t, tid) = unsafe { (GetTickCount64(), GetCurrentThreadId()) };
    b.s("t=").x(t).s(" tid=").x(tid as u64).s(" ").s(what);
    b.s(" code=").x(code as u64).s(" rip=").x(rip);
    if rip >= base && rip < end {
        b.s(" (exe+").x(rip - base).s(")");
    }
    b.s(" addr=").x(addr).s(" rsp=").x(rsp).s("\r\n");
    let mut put = 0u32;
    // SAFETY: the handle was opened for writing; the buffer is a local.
    unsafe {
        WriteFile(
            h as _,
            b.b.as_ptr(),
            b.n as u32,
            &mut put,
            std::ptr::null_mut(),
        )
    };
}
