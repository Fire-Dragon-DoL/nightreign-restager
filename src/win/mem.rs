//! Fault-tolerant access to the game's own memory.

use std::mem::{size_of, MaybeUninit};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE_READWRITE, PAGE_GUARD,
    PAGE_NOACCESS, PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Copy `buf.len()` bytes from `addr`. False if any byte is unreadable.
pub fn read_into(addr: usize, buf: &mut [u8]) -> bool {
    if addr == 0 || buf.is_empty() {
        return buf.is_empty();
    }
    let mut got = 0usize;
    // SAFETY: ReadProcessMemory validates the source range itself and fails instead of faulting.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as _,
            buf.as_mut_ptr() as _,
            buf.len(),
            &mut got,
        )
    };
    ok != 0 && got == buf.len()
}

pub fn read<T: Copy>(addr: usize) -> Option<T> {
    let mut v = MaybeUninit::<T>::uninit();
    // SAFETY: the slice covers exactly the bytes of `v`; any bit pattern is accepted for the plain integer types used here.
    let buf = unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, size_of::<T>()) };
    // SAFETY: fully initialised by a successful read.
    read_into(addr, buf).then(|| unsafe { v.assume_init() })
}

pub fn read_vec(addr: usize, len: usize) -> Option<Vec<u8>> {
    let mut v = vec![0u8; len];
    read_into(addr, &mut v).then_some(v)
}

/// Plausible user-space pointer.
pub fn is_ptr(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&p) && p.is_multiple_of(8)
}

/// Region info for `addr`.
pub fn query(addr: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut mbi = MaybeUninit::<MEMORY_BASIC_INFORMATION>::zeroed();
    // SAFETY: VirtualQuery writes at most size_of::<MEMORY_BASIC_INFORMATION>() bytes.
    let n = unsafe {
        VirtualQuery(
            addr as _,
            mbi.as_mut_ptr(),
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    // SAFETY: initialised when n != 0.
    (n != 0).then(|| unsafe { mbi.assume_init() })
}

/// True when the whole range is committed, writable data memory without a guard.
pub fn is_plain_writable(addr: usize, len: usize) -> bool {
    let mut at = addr;
    let end = addr + len;
    while at < end {
        let Some(m) = query(at) else { return false };
        let p = m.Protect;
        if m.State != MEM_COMMIT || p & PAGE_GUARD != 0 || p & PAGE_NOACCESS != 0 {
            return false;
        }
        if p & (PAGE_READWRITE | PAGE_EXECUTE_READWRITE) == 0 {
            return false;
        }
        at = m.BaseAddress as usize + m.RegionSize;
    }
    true
}

/// Write a plain value into writable data memory (never code, never guarded pages).
pub fn write<T: Copy>(addr: usize, v: T) -> bool {
    if !is_plain_writable(addr, size_of::<T>()) {
        return false;
    }
    let mut put = 0usize;
    // SAFETY: the destination range was checked to be committed read-write data; source is a local value.
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess(),
            addr as _,
            &v as *const T as _,
            size_of::<T>(),
            &mut put,
        )
    };
    ok != 0 && put == size_of::<T>() && read::<T>(addr).is_some()
}
