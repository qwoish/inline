//! What says "this PC" in a vault that may go to another one: a decision made here is marked
//! with this PC's own number, so a vault from someone else can't bring their decisions along.

use sha2::{Digest, Sha256};

/// This PC's mark on something decided about `what`. Not the number itself: a vault is shared,
/// and the number is the same for every program.
pub(crate) fn mark(what: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(b"inline this pc");
    for part in std::iter::once(&*number()).chain(what.iter().copied()) {
        h.update([0]);
        h.update(part.as_bytes());
    }
    h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn number() -> String {
    from_system().unwrap_or_else(|| {
        // Better than nothing: two PCs seldom share both.
        ["COMPUTERNAME", "USERNAME", "HOSTNAME", "USER"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .collect::<Vec<_>>()
            .join("/")
    })
}

/// The number Windows made up when it was installed.
#[cfg(windows)]
fn from_system() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (
        wide(r"SOFTWARE\Microsoft\Cryptography"),
        wide("MachineGuid"),
    );
    let mut out = [0u16; 128];
    let mut len = size_of_val(&out) as u32;
    // SAFETY: both names end in a zero and outlive the call, and it writes at most `len` bytes
    // into a buffer that big.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            out.as_mut_ptr().cast(),
            &mut len,
        )
    };
    let end = out.iter().position(|c| *c == 0)?;
    (r == ERROR_SUCCESS && end > 0).then(|| String::from_utf16_lossy(&out[..end]))
}

#[cfg(not(windows))]
fn from_system() -> Option<String> {
    let id = std::fs::read_to_string("/etc/machine-id").ok()?;
    Some(id.trim().to_string()).filter(|s| !s.is_empty())
}
