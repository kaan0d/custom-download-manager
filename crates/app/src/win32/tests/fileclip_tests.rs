use std::path::Path;

/// The block a paste reads the files from: its header, then each path and the list's end.
#[test]
fn the_file_list_is_dropfiles() {
    let a = Path::new(r"C:\Downloads\report.pdf");
    let b = Path::new(r"D:\é\b.zip");
    let block = super::drop_files(&[a, b]);
    let header: Vec<u32> = block[..20]
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    assert_eq!(header, [20, 0, 0, 0, 1]);
    let units: Vec<u16> = block[20..]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let text = String::from_utf16(&units).unwrap();
    assert_eq!(text, "C:\\Downloads\\report.pdf\0D:\\é\\b.zip\0\0");
}

/// The share sheet's preparation, everything but showing it (nothing appears on the screen):
/// a downloaded file as a StorageFile from its path, the DataTransferManager of an CDM window
/// through the desktop interop, and the handler that gives the sheet the file.
#[test]
fn the_share_sheet_is_prepared_for_a_file() {
    super::com_on_this_thread();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("report é.pdf");
    std::fs::write(&file, b"%PDF").unwrap();
    let window = super::ShareAnchor::new(false).expect("a window");
    super::share_prepare(window.0, &file).expect("prepared");
    // A file that isn't there is refused before any sheet.
    assert!(super::share_prepare(window.0, &dir.path().join("gone.pdf")).is_err());
}

/// The real clipboard, a private one (`private_clipboard`: the person's is neither read nor
/// written): the file goes on it as Explorer's Copy puts it, a paste reads it back as a
/// file, and Preferred DropEffect says copy.
#[test]
fn a_file_goes_on_the_clipboard_as_explorer_copies_it() {
    use crate::win32::private_clipboard::in_private_clipboard;
    in_private_clipboard(
        "win32::shell::fileclip_tests::a_file_goes_on_the_clipboard_as_explorer_copies_it",
        |_| {
            use windows_sys::Win32::System::DataExchange::{
                CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
            };
            use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a file é.zip");
            std::fs::write(&file, b"zip").unwrap();
            super::copy_files(&[&file]).unwrap();
            let back = arboard::Clipboard::new()
                .unwrap()
                .get()
                .file_list()
                .unwrap();
            assert_eq!(back.len(), 1);
            assert_eq!(
                std::fs::canonicalize(&back[0]).unwrap(),
                std::fs::canonicalize(&file).unwrap()
            );
            let name: Vec<u16> = "Preferred DropEffect"
                .encode_utf16()
                .chain(Some(0))
                .collect();
            // SAFETY: the test's own clipboard, opened and closed here; the block read
            // within its size.
            let effect = unsafe {
                let format = RegisterClipboardFormatW(name.as_ptr());
                assert!(OpenClipboard(std::ptr::null_mut()) != 0);
                let mem = GetClipboardData(format);
                assert!(!mem.is_null(), "no Preferred DropEffect");
                assert!(GlobalSize(mem) >= 4);
                let at = GlobalLock(mem).cast::<u32>();
                let v = at.read_unaligned();
                GlobalUnlock(mem);
                CloseClipboard();
                v
            };
            assert_eq!(effect, 1, "copy, not move");
        },
    );
}
