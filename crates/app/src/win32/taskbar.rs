//! The taskbar button's progress (ITaskbarList3).

#[allow(unused_imports)]
use super::*;

// ---- taskbar progress (ITaskbarList3) -----------------------------------------------------
//
// windows-sys has no COM interface tables, so the three calls used are declared here in
// ITaskbarList3's vtable order: IUnknown (3), ITaskbarList (HrInit, AddTab, DeleteTab,
// ActivateTab, SetActiveAlt), ITaskbarList2 (MarkFullscreenWindow), ITaskbarList3
// (SetProgressValue, SetProgressState, …).

#[repr(C)]
pub(super) struct TaskbarVtbl {
    _query_interface: usize,
    _add_ref: usize,
    _release: usize,
    hr_init: unsafe extern "system" fn(*mut c_void) -> i32,
    _add_tab: usize,
    _delete_tab: usize,
    _activate_tab: usize,
    _set_active_alt: usize,
    _mark_fullscreen_window: usize,
    set_progress_value: unsafe extern "system" fn(*mut c_void, HWND, u64, u64) -> i32,
    set_progress_state: unsafe extern "system" fn(*mut c_void, HWND, u32) -> i32,
}

/// The taskbar object, created on first use on the UI thread.
pub(super) struct Taskbar {
    obj: *mut *const TaskbarVtbl,
}

thread_local! {
    pub(super) static TASKBAR: std::cell::RefCell<Option<Taskbar>> = const { std::cell::RefCell::new(None) };
    pub(super) static MAIN_TASKBAR: std::cell::RefCell<TaskbarProgress> = const { std::cell::RefCell::new(TaskbarProgress::new()) };
    // No borrow survives a shell call: its nested message loop can recreate a button.
    pub(super) static TASKBAR_BUTTONS: std::cell::RefCell<(u64, std::collections::HashMap<isize, u64>)> = Default::default();
}

pub(super) fn taskbar_button_created_message() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        let name: Vec<u16> = "TaskbarButtonCreated\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated string read during the call.
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

/// One window's taskbar progress. The cache belongs to the window, not the COM object.
/// Dropping it clears the indicator before the viewport goes away.
#[derive(Default)]
pub struct TaskbarProgress {
    window: isize,
    shown: crate::sysprogress::Shown,
    button_generation: u64,
}

impl TaskbarProgress {
    pub const fn new() -> Self {
        Self {
            window: 0,
            shown: crate::sysprogress::Shown::new(),
            button_generation: 0,
        }
    }

    pub fn set_window(&mut self, window: isize) {
        self.set_window_with(window, write_taskbar_progress);
    }

    fn set_window_with(&mut self, window: isize, mut send: impl FnMut(isize, Option<u32>) -> bool) {
        if self.window != window {
            self.update_with(None, &mut send);
            self.window = window;
            self.shown.forget();
            self.button_generation = 0;
        }
    }

    /// Only changed values or recreated buttons reach the shell; failed calls are retried.
    pub fn update(&mut self, progress: Option<f64>) {
        self.update_with(progress, write_taskbar_progress);
    }

    fn update_with(
        &mut self,
        progress: Option<f64>,
        mut send: impl FnMut(isize, Option<u32>) -> bool,
    ) {
        // The main cache can be dropped after the notification storage during thread exit.
        let generation = TASKBAR_BUTTONS
            .try_with(|buttons| buttons.borrow().1.get(&self.window).copied().unwrap_or(0))
            .unwrap_or(0);
        if self.button_generation != generation {
            self.shown.forget();
            // Take the generation before send: a notification during COM must survive it.
            self.button_generation = generation;
        }
        if self.window != 0 {
            let window = self.window;
            self.shown.update(progress, |value| send(window, value));
        }
    }
}

impl Drop for TaskbarProgress {
    fn drop(&mut self) {
        self.update(None);
    }
}

/// Aggregate progress on the main window.
pub fn taskbar_progress(title: &str, progress: Option<f64>) {
    if let Some(hwnd) = find_own_window(title) {
        MAIN_TASKBAR.with_borrow_mut(|bar| {
            bar.set_window(hwnd as isize);
            bar.update(progress);
        });
    }
}

pub(super) fn write_taskbar_progress(window: isize, value: Option<u32>) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    let hwnd = window as HWND;
    let mut pid = 0;
    // SAFETY: queries accepting any handle; pid is a writable local. A closed or foreign
    // window has no indicator of ours to clear, even if Windows recycled the bound handle.
    if unsafe { IsWindow(hwnd) } == 0
        || unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0
        || pid != unsafe { GetCurrentProcessId() }
    {
        return true;
    }
    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows_sys::core::GUID;
    const CLSID_TASKBARLIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
    const IID_ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
    const TBPF_NOPROGRESS: u32 = 0;
    const TBPF_NORMAL: u32 = 2;
    TASKBAR
        .try_with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                let mut obj: *mut c_void = std::ptr::null_mut();
                // SAFETY: COM on the UI thread (a second CoInitializeEx is harmless); the out
                // pointer receives an ITaskbarList3 on success, checked before use.
                unsafe {
                    CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                    let hr = CoCreateInstance(
                        &CLSID_TASKBARLIST,
                        std::ptr::null_mut(),
                        CLSCTX_INPROC_SERVER,
                        &IID_ITASKBARLIST3,
                        &mut obj,
                    );
                    if hr < 0 || obj.is_null() {
                        return false;
                    }
                    let tb = obj as *mut *const TaskbarVtbl;
                    ((**tb).hr_init)(obj);
                    *slot = Some(Taskbar { obj: tb });
                }
            }
            let Some(tb) = slot.as_mut() else {
                return false;
            };
            // SAFETY: `obj` is a live ITaskbarList3 (never released: it lives as long as the UI
            // thread); the calls match the vtable above.
            unsafe {
                let this = tb.obj as *mut c_void;
                match value {
                    Some(v) => {
                        let steps = u64::from(crate::sysprogress::STEPS);
                        ((**tb.obj).set_progress_state)(this, hwnd, TBPF_NORMAL) >= 0
                            && ((**tb.obj).set_progress_value)(this, hwnd, u64::from(v), steps) >= 0
                    }
                    None => ((**tb.obj).set_progress_state)(this, hwnd, TBPF_NOPROGRESS) >= 0,
                }
            }
        })
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "tests/taskbar_tests.rs"]
pub(super) mod taskbar_tests;
