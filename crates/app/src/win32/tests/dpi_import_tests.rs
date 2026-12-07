/// Checks whether `symbol` appears in the current executable's PE import table.
fn current_exe_imports_symbol(target: &[u8]) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: reads this module's PE headers and import directory within `SizeOfImage` bounds.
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
        if nt + 24 > 0x1000 || u32_at(nt) != 0x4550 {
            return false;
        }
        let optional = nt + 4 + 20;
        let size_of_image = u32_at(optional + 56) as usize;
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
        let mut d = imports;
        while d + 20 <= size_of_image {
            let (ilt, dll, iat) = (u32_at(d) as usize, u32_at(d + 12), u32_at(d + 16));
            if dll == 0 && iat == 0 {
                break;
            }
            d += 20;
            let table = if ilt != 0 { ilt } else { iat as usize };
            if table == 0 {
                continue;
            }
            let mut i = 0;
            while table + i * ptr + ptr <= size_of_image {
                let entry = std::ptr::read_unaligned(base.add(table + i * ptr) as *const usize);
                i += 1;
                if entry == 0 {
                    break;
                }
                if entry & ordinal_flag != 0 || entry + 2 >= size_of_image {
                    continue;
                }
                let name = std::ffi::CStr::from_ptr(base.add(entry + 2).cast());
                if name.to_bytes() == target {
                    return true;
                }
            }
        }
        false
    }
}

#[test]
fn no_static_win10_1607_dpi_imports() {
    for sym in [
        b"GetDpiForWindow".as_slice(),
        b"GetDpiForSystem".as_slice(),
        b"AdjustWindowRectExForDpi".as_slice(),
        b"GetSystemMetricsForDpi".as_slice(),
    ] {
        assert!(
            !current_exe_imports_symbol(sym),
            "unexpected static import of {} (breaks Windows 10 1507)",
            String::from_utf8_lossy(sym)
        );
    }
}

#[test]
fn runtime_dpi_fallbacks_behave_without_1607_apis() {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{AdjustWindowRectEx, WS_OVERLAPPEDWINDOW};
    assert!(system_dpi_with(None) >= 96);
    assert_eq!(small_icon_px_with(None, 96), None);

    let mut actual = RECT {
        left: 0,
        top: 0,
        right: 200,
        bottom: 100,
    };
    let mut expected = actual;
    // SAFETY: local writable RECT structs.
    unsafe {
        adjust_window_rect_with(None, &mut actual, WS_OVERLAPPEDWINDOW, 0, 96);
        AdjustWindowRectEx(&mut expected, WS_OVERLAPPEDWINDOW, 0, 0);
    }
    assert_eq!(
        [actual.left, actual.top, actual.right, actual.bottom],
        [expected.left, expected.top, expected.right, expected.bottom]
    );

    // Runtime lookup resolves cleanly and matches GDI/AdjustWindowRectEx on supported hosts.
    let fns = dpi_fns();
    assert!(system_dpi_with(fns.get_dpi_for_system) >= 96);
}
