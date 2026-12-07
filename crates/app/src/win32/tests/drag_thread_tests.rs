use super::*;

/// The drag's thread (#561): another thread than the window's, which goes on at once, in a
/// single-threaded apartment (OLE's drag needs one), sharing the window thread's input.
#[test]
fn the_drag_runs_beside_the_window_thread_with_its_input() {
    use windows_sys::Win32::System::Com::{APTTYPE, APTTYPEQUALIFIER, CoGetApartmentType};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};
    // This test's thread stands for the window thread: it has a message queue.
    // SAFETY: a read into a local MSG; nothing is removed.
    let mut msg: MSG = unsafe { zeroed() };
    unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    // SAFETY: a plain query.
    let window_thread = unsafe { GetCurrentThreadId() };
    let (tx, rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    with_shared_input("drag test", move |shared| {
        // Held until the caller has gone on: the work doesn't hold the caller up.
        go_rx.recv().unwrap();
        let mut kind: APTTYPE = 0;
        let mut qualifier: APTTYPEQUALIFIER = 0;
        // SAFETY: reads into two locals.
        let hr = unsafe { CoGetApartmentType(&mut kind, &mut qualifier) };
        // SAFETY: a plain query.
        let me = unsafe { GetCurrentThreadId() };
        tx.send((me, shared, hr, kind)).unwrap();
        || {}
    })
    .unwrap();
    go_tx.send(()).unwrap();
    let (me, shared, hr, kind) = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    assert_ne!(me, window_thread);
    assert!(shared, "the input is shared with the window thread");
    assert_eq!(hr, 0);
    // APTTYPE_STA (0); the first apartment of the process would be APTTYPE_MAINSTA (3).
    assert!(
        kind == 0 || kind == 3,
        "a single-threaded apartment, not {kind}"
    );
}
