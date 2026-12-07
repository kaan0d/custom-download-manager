use super::TaskbarProgress;

#[test]
fn taskbar_cache_can_drop_after_notification_storage() {
    std::thread::spawn(|| {
        // The main cache is initialized first, so it is destroyed after TASKBAR_BUTTONS.
        super::MAIN_TASKBAR.with_borrow_mut(|bar| {
            bar.set_window_with(1, |_, _| true);
            bar.update_with(Some(0.5), |_, _| true);
        });
    })
    .join()
    .unwrap();
}

#[test]
fn taskbar_button_creation_resends_stalled_progress_on_the_next_tick() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, SendMessageW, ShowWindow,
        WS_POPUP,
    };
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let message = super::taskbar_button_created_message();
    assert_ne!(message, 0);
    let mut bars = [TaskbarProgress::new(), TaskbarProgress::new()];
    let mut windows = Vec::new();
    let mut calls = Vec::new();
    // SAFETY: hidden/off-screen windows of this thread, destroyed below. Notifications
    // use the shell's registered message, without restarting the user's Explorer.
    unsafe {
        for bar in &mut bars {
            let h = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                -20000,
                -20000,
                100,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!h.is_null());
            super::caption_less(h, super::Drawn::Fixed);
            SendMessageW(h, message, 0, 0); // A notification before binding is safe too.
            bar.set_window_with(h as isize, |_, _| true);
            bar.update_with(Some(0.25), |h, v| {
                calls.push((h, v));
                true
            });
            windows.push(h);
        }
        for _ in 0..100 {
            for bar in &mut bars {
                bar.update_with(Some(0.25), |_, _| panic!("unchanged progress"));
            }
        }
        SendMessageW(windows[0], message, 0, 0); // Delayed initial button creation.
        bars[1].update_with(Some(0.25), |_, _| panic!("another window's cache"));
        bars[0].update_with(Some(0.25), |h, v| {
            calls.push((h, v));
            true
        });
        assert_eq!(calls.len(), 3);

        for &h in &windows {
            SendMessageW(h, message, 0, 0); // Explorer recreates both taskbar buttons.
        }
        for bar in &mut bars {
            bar.update_with(Some(0.25), |h, v| {
                calls.push((h, v));
                true
            });
        }
        assert_eq!(calls.len(), 5);

        ShowWindow(windows[0], SW_SHOWNOACTIVATE);
        ShowWindow(windows[0], SW_HIDE);
        ShowWindow(windows[0], SW_SHOWNOACTIVATE);
        SendMessageW(windows[0], message, 0, 0); // Back from the tray, same value.
        bars[0].update_with(Some(0.25), |h, v| {
            calls.push((h, v));
            // COM's nested message loop can recreate the button during this send.
            SendMessageW(windows[0], message, 0, 0);
            true
        });
        bars[0].update_with(Some(0.25), |h, v| {
            calls.push((h, v));
            true
        });
        assert_eq!(
            calls.len(),
            7,
            "a notification during send must not be lost"
        );
        bars[0].update_with(Some(0.25), |_, _| panic!("already resent"));
        assert!(calls.iter().all(|(_, v)| *v == Some(250)));
        bars[0].update_with(None, |_, v| {
            assert_eq!(v, None);
            true
        });
        SendMessageW(windows[0], message, 0, 0);
        bars[0].update_with(None, |_, v| {
            assert_eq!(v, None);
            true
        });

        for h in windows {
            DestroyWindow(h);
            super::TASKBAR_BUTTONS.with_borrow(|(_, windows)| {
                assert!(
                    !windows.contains_key(&(h as isize)),
                    "destroyed HWND forgotten"
                );
            });
            assert_eq!(
                super::thin_frame_on(h as isize, [100.0; 2], 1.0, None),
                None
            );
            assert!(super::write_taskbar_progress(h as isize, Some(250)));
        }
    }
}

#[test]
#[ignore = "child process for foreign_taskbar_windows_are_never_written_or_framed"]
fn foreign_taskbar_window_host() {
    use std::io::{Write, stdin, stdout};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: this subprocess's hidden window; only its HWND crosses the process boundary.
    unsafe {
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            -20000,
            -20000,
            100,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        assert!(!h.is_null());
        println!("TASKBAR_TEST_HWND={}", h as isize);
        stdout().flush().unwrap();
        stdin().read_line(&mut String::new()).unwrap();
        DestroyWindow(h);
    }
}

#[test]
fn foreign_taskbar_windows_are_never_written_or_framed() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    struct Host(std::process::Child);
    impl Drop for Host {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut host = Host(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "win32::taskbar_tests::foreign_taskbar_window_host",
                "--ignored",
                "--nocapture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let window: isize = BufReader::new(host.0.stdout.take().unwrap())
        .lines()
        .map(|l| l.unwrap())
        .find_map(|l| {
            l.strip_prefix("TASKBAR_TEST_HWND=")
                .map(|h| h.parse().unwrap())
        })
        .expect("child window handle");
    let mut pid = 0;
    // SAFETY: plain queries of the subprocess's live HWND.
    unsafe {
        assert_ne!(
            windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(window as _),
            0
        );
        super::GetWindowThreadProcessId(window as _, &mut pid);
    }
    assert_eq!(pid, host.0.id());
    assert_ne!(pid, std::process::id());
    assert_eq!(
        super::thin_frame_on(window, [548.0, 472.0], 1.0, None),
        None
    );
    // The stale binding must be rejected before even borrowing COM, for updates and clears.
    super::TASKBAR.with_borrow_mut(|_| {
        assert!(super::write_taskbar_progress(window, Some(250)));
        assert!(super::write_taskbar_progress(window, None));
    });
}

#[test]
fn taskbar_binding_keeps_shell_titles_without_isolates() {
    use crate::{
        model::{Item, Status},
        progress::{Action, Progress},
    };
    use egui::{Pos2, ViewportId, vec2};
    use std::{cell::RefCell, rc::Rc};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SetWindowTextW, WS_POPUP,
    };

    let windows = Rc::new(RefCell::new(std::collections::HashMap::new()));
    let titles = Rc::new(RefCell::new(Vec::new()));
    let owned = windows.clone();
    let given = titles.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let title = viewport.builder.title.as_deref().unwrap();
        given.borrow_mut().push(title.to_owned());
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let hwnd = *owned
            .borrow_mut()
            .entry(viewport.ids.this)
            .or_insert_with(|| {
                let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
                // SAFETY: a hidden test window on this thread, using a system class.
                unsafe {
                    CreateWindowExW(
                        0,
                        class.as_ptr(),
                        wide.as_ptr(),
                        WS_POPUP,
                        -20000,
                        -20000,
                        548,
                        472,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null(),
                    )
                }
            });
        assert!(!hwnd.is_null());
        // SAFETY: this test's own window and a terminated title.
        unsafe { SetWindowTextW(hwnd, wide.as_ptr()) };
        let input = egui::RawInput {
            viewport_id: viewport.ids.this,
            viewports: std::iter::once((viewport.ids.this, egui::ViewportInfo::default()))
                .collect(),
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(548.0, 472.0))),
            ..Default::default()
        };
        let mut callback = viewport.viewport_ui_cb;
        let mut out = ctx.run_ui(input, |ui| callback(ui));
        out.textures_delta.clear();
    });
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let mut progress = Vec::new();
    for (n, name) in ["same.bin", "same.bin", "שלום (1).txt"]
        .into_iter()
        .enumerate()
    {
        let id = u64::from(std::process::id()) * 1000 + n as u64;
        let mut item = Item::new(id, "https://example.com/a".parse().unwrap(), name.into());
        item.size = Some(100);
        item.downloaded = 25;
        item.status = Status::Downloading;
        progress.push((Progress::new(id), item));
    }
    for opening in 0..3 {
        for pass in 0..2 {
            titles.borrow_mut().clear();
            // show() binds and draws only. Shell writes belong to tick()'s watchdog step.
            let mut out = super::TASKBAR.with_borrow_mut(|_| {
                ctx.run_ui(egui::RawInput::default(), |ui| {
                    for (window, item) in &mut progress {
                        assert!(matches!(window.show(ui.ctx(), item, None), Action::None));
                    }
                })
            });
            out.textures_delta.clear();
            assert_eq!(titles.borrow().len(), progress.len());
            for ((_, item), title) in progress.iter().zip(titles.borrow().iter()) {
                let vid = ViewportId::from_hash_of(("progress", item.id));
                let expected = format!("25% {}", item.file_name);
                if pass == 0 {
                    assert_eq!(*title, format!("cdm-progress-{}", item.id));
                    assert!(
                        out.viewport_output[&vid].commands.iter().any(|cmd| {
                            matches!(cmd, egui::ViewportCommand::Title(t) if t == &expected)
                        }),
                        "binding must set the shell-safe title before the window is revealed"
                    );
                } else {
                    assert_eq!(*title, expected);
                }
                assert!(
                    !expected
                        .chars()
                        .any(|c| ('\u{2066}'..='\u{2069}').contains(&c))
                );
            }
        }
        if opening == 1 {
            // Completion can replace the controller too; exercise both lifecycle paths.
            for (window, item) in &mut progress {
                *window = Progress::new(item.id);
            }
        }
        for (_, hwnd) in windows.borrow_mut().drain() {
            // SAFETY: a hidden window created by this test on this thread.
            unsafe { DestroyWindow(hwnd) };
        }
        // Keep the controller and egui's frame cache through a missing pass, without a
        // close action: keep_theme and the HWND binding must both start fresh on reopening.
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
    }
}

#[test]
fn taskbar_windows_with_equal_titles_keep_their_own_frames() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, RegisterClassW,
        SetWindowTextW, WNDCLASSW, WS_EX_APPWINDOW, WS_POPUP,
    };
    let class: Vec<u16> = "cdm-taskbar-binding-test\0".encode_utf16().collect();
    let titles: Vec<Vec<u16>> = (0..2)
        .map(|id| format!("cdm-progress-test-{id}\0").encode_utf16().collect())
        .collect();
    let same: Vec<u16> = "25% same.bin\0".encode_utf16().collect();
    // SAFETY: hidden test windows on this thread, with the system's window procedure.
    // All strings are terminated; no input or messages go to any other process.
    unsafe {
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let windows: Vec<_> = titles
            .iter()
            .map(|title| {
                CreateWindowExW(
                    WS_EX_APPWINDOW,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    -20000,
                    -20000,
                    548,
                    472,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            })
            .collect();
        assert!(windows.iter().all(|h| !h.is_null()));
        for (i, h) in windows.iter().enumerate() {
            let title = format!("cdm-progress-test-{i}");
            assert_eq!(super::find_own_window(&title), Some(*h));
            SetWindowTextW(*h, same.as_ptr());
        }
        for (i, h) in windows.iter().enumerate() {
            assert_eq!(
                super::thin_frame_on(*h as isize, [548.0, 472.0], 1.0 + i as f32 * 0.25, None),
                Some(*h as isize)
            );
        }
        let mut first = std::mem::zeroed();
        let mut second = std::mem::zeroed();
        GetWindowRect(windows[0], &mut first);
        GetWindowRect(windows[1], &mut second);
        assert!(
            second.right - second.left > first.right - first.left,
            "scaling one of two equal titles must resize that window alone"
        );
        for h in windows {
            DestroyWindow(h);
        }
    }
}

#[test]
fn equal_fractions_reach_each_window_and_clear_independently() {
    let mut main = TaskbarProgress::new();
    let mut first = TaskbarProgress::new();
    let mut second = TaskbarProgress::new();
    let mut calls = Vec::new();
    let mut send = |h, v| {
        calls.push((h, v));
        true
    };
    for (bar, h) in [(&mut main, 1), (&mut first, 2), (&mut second, 3)] {
        bar.set_window_with(h, &mut send);
        bar.update_with(Some(0.25), &mut send);
        bar.update_with(Some(0.2501), &mut send);
    }
    first.update_with(None, &mut send);
    second.update_with(Some(0.75), &mut send);
    main.update_with(Some(0.5), &mut send);
    assert_eq!(
        calls,
        [
            (1, Some(250)),
            (2, Some(250)),
            (3, Some(250)),
            (2, None),
            (3, Some(750)),
            (1, Some(500))
        ]
    );
}

#[test]
fn replacing_or_closing_a_window_clears_it_and_reopening_sends_again() {
    let mut bar = TaskbarProgress::new();
    let mut calls = Vec::new();
    let mut send = |h, v| {
        calls.push((h, v));
        true
    };
    bar.set_window_with(1, &mut send);
    bar.update_with(Some(0.5), &mut send);
    bar.set_window_with(2, &mut send);
    bar.update_with(Some(0.5), &mut send);
    bar.set_window_with(0, &mut send);
    bar.update_with(Some(0.9), &mut send); // no window
    bar.set_window_with(2, &mut send); // even a reused HWND is a fresh cache
    bar.update_with(Some(0.5), &mut send);
    assert_eq!(
        calls,
        [
            (1, Some(500)),
            (1, None),
            (2, Some(500)),
            (2, None),
            (2, Some(500))
        ]
    );
}

#[test]
fn failed_shell_calls_are_retried() {
    let mut bar = TaskbarProgress::new();
    bar.set_window_with(1, |_, _| true);
    bar.update_with(Some(0.4), |_, _| false);
    let mut calls = Vec::new();
    bar.update_with(Some(0.4), |h, v| {
        calls.push((h, v));
        true
    });
    assert_eq!(calls, [(1, Some(400))]);
}

#[test]
fn a_vanished_window_is_forgotten_without_writing_to_a_recycled_handle() {
    let mut bar = TaskbarProgress::new();
    bar.set_window_with(1, |_, _| true);
    bar.update_with(Some(0.5), |_, _| true);
    // Even a live, same-process replacement must not receive the old window's clear.
    super::TASKBAR.with_borrow_mut(|_| bar.window_gone());
    assert_eq!(bar.window(), None);
    bar.update_with(Some(0.5), |_, _| panic!("no bound window"));
    bar.set_window_with(1, |_, _| panic!("the vanished window needs no clear"));
    let mut calls = Vec::new();
    bar.update_with(Some(0.5), |h, v| {
        calls.push((h, v));
        true
    });
    assert_eq!(calls, [(1, Some(500))]);
}
