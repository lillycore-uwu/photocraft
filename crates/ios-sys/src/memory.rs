//! How much more memory the system lets the app use before it terminates it (jetsam).

#![allow(unsafe_code)]

unsafe extern "C" {
    /// `<os/proc.h>`, iOS 13+: the bytes the process can still allocate before reaching its
    /// memory limit; 0 when the limit is unknown (and always on the simulator).
    fn os_proc_available_memory() -> usize;
}

/// The bytes the app can still allocate; `None` when the system doesn't say (the simulator).
/// Any thread.
pub fn available() -> Option<u64> {
    // SAFETY: a libSystem function with no arguments and no preconditions; it only reads the
    // calling process's memory accounting.
    let bytes = unsafe { os_proc_available_memory() };
    (bytes > 0).then_some(bytes as u64)
}
