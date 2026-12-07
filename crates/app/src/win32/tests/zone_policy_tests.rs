use super::*;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

/// The policy's values are read as Windows keeps them (a DWORD under either root), and one
/// that isn't set reads as none. The policy key itself is the administrators' to write, even
/// the user's: a DWORD every Windows 10 and 11 has stands in for it.
#[test]
fn a_dword_is_read_and_a_missing_value_is_none() {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    assert_eq!(
        reg_dword_in(HKEY_LOCAL_MACHINE, key, "CurrentMajorVersionNumber"),
        Some(10)
    );
    assert_eq!(
        reg_dword_in(HKEY_LOCAL_MACHINE, key, "NoSuchValueOfMdm"),
        None
    );
    // A string isn't taken for a number.
    assert_eq!(reg_dword_in(HKEY_LOCAL_MACHINE, key, "ProductName"), None);
    // Whatever this PC's policy is, it is read without failing.
    let _ = zone_policy();
}
