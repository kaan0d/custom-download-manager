//! The computer's free memory: what a download may keep in memory for a disk that is behind
//! (`download::hold_ceiling`) is a share of it, so a computer short of memory isn't asked for
//! hundreds of MB more.

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// The bytes of physical memory available now (Task Manager's "Available"), if Windows says.
#[allow(unsafe_code)] // One call; the engine's other unsafe code is in `crate::sparse` and `crate::disk`.
pub fn available() -> Option<u64> {
    // SAFETY: MEMORYSTATUSEX is plain data, all zeros a valid value.
    let mut st: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    st.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `st` is a valid, writable MEMORYSTATUSEX with its length set.
    let ok = unsafe { GlobalMemoryStatusEx(&mut st) };
    (ok != 0 && st.ullAvailPhys > 0).then_some(st.ullAvailPhys)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_system_says_how_much_memory_is_free() {
        let free = super::available().expect("the system's free memory");
        assert!((1 << 20..16 << 40).contains(&free), "{free}");
    }
}
