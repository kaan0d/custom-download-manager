//! The only Windows FFI in Custom Download Manager (D-008), split by subject into the modules
//! below (`win32/`); their public items are this module's, so callers name `win32::x`. What every
//! one of them uses (the imports, the 32-bit `SetWindowLongPtrW`) and the disk watch (`watch`,
//! whose log target diskwatch.rs knows) stay here.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::mem::{size_of, zeroed};

mod files;
pub use files::*;
mod window;
pub use window::*;
mod frame;
pub use frame::*;
mod tray;
pub use tray::*;
mod popup;
pub use popup::*;
mod drag;
pub use drag::*;
mod system;
pub use system::*;
mod taskbar;
pub use taskbar::*;
mod registry;
pub use registry::*;
mod icons;
pub use icons::*;
mod process;
pub use process::*;
mod text;
pub use text::*;
mod open;
pub use open::*;
mod shell;
pub use shell::*;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, ReleaseDC,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SHFILEINFOW, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SetWindowSubclass,
};
#[cfg(target_pointer_width = "64")]
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetIconInfo, GetWindowLongPtrW,
    GetWindowThreadProcessId, ICONINFO, InternalGetWindowText, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WM_NCCALCSIZE, WM_NCHITTEST, WS_EX_DLGMODALFRAME,
    WS_THICKFRAME,
};

/// 32-bit Windows: `SetWindowLongPtrW` is `SetWindowLongW` there, whose value is 32 bits (all a
/// pointer is on it); taking a pointer-sized value as the 64-bit one does, the calls below are the
/// same on both.
#[cfg(target_pointer_width = "32")]
#[allow(non_snake_case)]
unsafe fn SetWindowLongPtrW(
    hwnd: HWND,
    index: windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX,
    value: isize,
) -> isize {
    // SAFETY: the caller's call, as the 64-bit function's.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW(hwnd, index, value as i32)
            as isize
    }
}

mod classic_text;
/// Dragging downloaded files out of Download complete (#869) or the list (#1210): the shell's own
/// data object for them (Explorer's drag image, its formats), offered for a move, a copy or a
/// link so the drop target applies Explorer's rules, and a move followed through the shell's
/// change notifications, so each download can point where its file went.
mod dragout;
/// The drop target's OLE side (`droptarget.rs`): a minimal `IDropTarget` that accepts links
/// (UniformResourceLocatorW), text and files.
pub mod ole;
/// The file calls CDM's program makes, watched (#1292, diskwatch.rs): their entries in the
/// program's import table point at a watch of ours, which hands each call to
/// [`crate::diskwatch::call`] and then makes it. Rust's own file functions (`File::open`,
/// `metadata`, `exists`, `read_dir`, `rename`, `remove_file`, `create_dir`) and every crate built
/// into the program reach the system through these; the system's own libraries (the shell,
/// DirectWrite) have tables of their own, not watched. False when the table couldn't be read.
pub fn watch_disk() -> bool {
    watch::install()
}

mod watch {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    use windows_sys::core::BOOL;

    /// A path the system was handed (UTF-16, ended by a 0), as text.
    fn text(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        // SAFETY: the caller handed the system a 0-ended string; it is read up to its 0, at
        // most 32 767 units (the longest path Windows takes).
        unsafe {
            let mut n = 0;
            while n < 32_767 && *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        }
    }

    /// Each watched function: its name in the import table, where the system's own one is
    /// (saved as the table is changed), and our watch.
    macro_rules! watched {
        ($( $name:literal $orig:ident fn $hook:ident($($a:ident: $t:ty),*) -> $r:ty
            => $what:literal, $path:expr; )*) => {
            $(
                static $orig: AtomicUsize = AtomicUsize::new(0);
                unsafe extern "system" fn $hook($($a: $t),*) -> $r {
                    // Never unwinds into the system's caller: a panic in the watch is dropped.
                    let _ = std::panic::catch_unwind(|| {
                        crate::diskwatch::call($what, &|| $path)
                    });
                    // SAFETY: the system's own function, saved from the table before it was
                    // changed (the watch is only in the table once it is saved), called as it
                    // was called.
                    unsafe {
                        let f: unsafe extern "system" fn($($t),*) -> $r =
                            std::mem::transmute($orig.load(Ordering::Acquire));
                        f($($a),*)
                    }
                }
            )*
            /// The watched functions' names, where their own are kept, and their watches.
            fn hooks() -> Vec<(&'static [u8], &'static AtomicUsize, usize)> {
                vec![$(($name, &$orig, $hook as *const () as usize)),*]
            }
        };
    }

    watched! {
        b"CreateFileW" CREATE_FILE fn create_file(name: *const u16, access: u32, share: u32,
            security: *const c_void, disposition: u32, flags: u32, template: HANDLE) -> HANDLE
            => "open", text(name);
        b"FindFirstFileExW" FIND_FIRST fn find_first(name: *const u16, level: i32,
            data: *mut c_void, op: i32, filter: *const c_void, extra: u32) -> HANDLE
            => "list", text(name);
        b"GetFileAttributesW" ATTRIBUTES fn attributes(name: *const u16) -> u32
            => "look at", text(name);
        b"GetFileAttributesExW" ATTRIBUTES_EX fn attributes_ex(name: *const u16, level: i32,
            data: *mut c_void) -> BOOL
            => "look at", text(name);
        b"MoveFileExW" MOVE_FILE fn move_file(from: *const u16, to: *const u16, flags: u32) -> BOOL
            => "rename", format!("{} -> {}", text(from), text(to));
        b"DeleteFileW" DELETE_FILE fn delete_file(name: *const u16) -> BOOL
            => "delete", text(name);
        b"CreateDirectoryW" CREATE_DIR fn create_dir(name: *const u16, security: *const c_void) -> BOOL
            => "make the folder", text(name);
        b"RemoveDirectoryW" REMOVE_DIR fn remove_dir(name: *const u16) -> BOOL
            => "remove the folder", text(name);
    }

    /// Points the program's import table at the watches: every entry of a watched function,
    /// whichever library it is imported from. True when at least one was changed.
    pub fn install() -> bool {
        static DONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *DONE.get_or_init(patch)
    }

    fn patch() -> bool {
        // SAFETY: the program's own image, mapped by the system: its headers and import table
        // are read where the PE format puts them (each offset checked against the image's
        // size), and a table entry is changed only with its page made writable first, the
        // system's function saved before the watch is written.
        unsafe {
            let base = GetModuleHandleW(std::ptr::null()) as *const u8;
            if base.is_null() {
                return false;
            }
            let u16_at = |off: usize| std::ptr::read_unaligned(base.add(off) as *const u16);
            let u32_at = |off: usize| std::ptr::read_unaligned(base.add(off) as *const u32);
            if u16_at(0) != 0x5A4D {
                return false;
            }
            let nt = u32_at(0x3C) as usize;
            if u32_at(nt) != 0x4550 {
                return false;
            }
            let optional = nt + 4 + 20;
            let size_of_image = u32_at(optional + 56) as usize;
            // The import table's place: data directory 1, after PE32's 96 or PE32+'s 112 bytes.
            let dirs = match u16_at(optional) {
                0x10B => optional + 96,
                0x20B => optional + 112,
                _ => return false,
            };
            let imports = u32_at(dirs + 8) as usize;
            if imports == 0 || imports >= size_of_image {
                return false;
            }
            let ptr = std::mem::size_of::<usize>();
            let ordinal_flag: usize = 1 << (ptr * 8 - 1);
            let hooks = hooks();
            let mut changed = 0;
            let mut d = imports;
            while d + 20 <= size_of_image {
                let (names, dll, slots) = (u32_at(d) as usize, u32_at(d + 12), u32_at(d + 16));
                if dll == 0 && slots == 0 {
                    break;
                }
                d += 20;
                // A table bound without its names (no lookup table) is left alone.
                if names == 0 {
                    continue;
                }
                let mut i = 0;
                loop {
                    let entry = names + i * ptr;
                    if entry + ptr > size_of_image {
                        break;
                    }
                    let name_rva = std::ptr::read_unaligned(base.add(entry) as *const usize);
                    if name_rva == 0 {
                        break;
                    }
                    let slot = base.add(slots as usize + i * ptr) as *mut usize;
                    i += 1;
                    if name_rva & ordinal_flag != 0 || name_rva + 2 >= size_of_image {
                        continue;
                    }
                    let name = std::ffi::CStr::from_ptr(base.add(name_rva + 2).cast());
                    let Some((_, orig, hook)) =
                        hooks.iter().find(|(n, _, _)| *n == name.to_bytes())
                    else {
                        continue;
                    };
                    let mut old = 0;
                    if VirtualProtect(slot as *const c_void, ptr, PAGE_READWRITE, &mut old) == 0 {
                        continue;
                    }
                    // The system's own first: a watch in the table always has it to call.
                    let _ = orig.compare_exchange(0, *slot, Ordering::AcqRel, Ordering::Acquire);
                    std::ptr::write_volatile(slot, *hook);
                    VirtualProtect(slot as *const c_void, ptr, old, &mut old);
                    changed += 1;
                }
            }
            if changed > 0 {
                tracing::info!("disk watch: {changed} entries of the import table watched");
            }
            changed > 0
        }
    }
}
