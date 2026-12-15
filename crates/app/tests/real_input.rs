//! The main window driven by window messages, as the mouse and the keyboard send them: a click
//! selects a row, a menu bar button opens its menu, the footer's views filter the list,
//! Delete asks before removing, a right-click opens a row's menu, and the window
//! resized to its smallest still draws everything. The real app, off the screens, with a data
//! folder of its own; what it shows is read through UI Automation (egui's AccessKit tree).
//! Every window touched is found by the test copy's process id (and checked again before each
//! message); the real cursor, the keyboard and the clipboard are never used.
//!
//! Posted input has two limits a person's doesn't:
//! - a posted mouse move makes winit ask for WM_MOUSELEAVE, which Windows posts at once (the real
//!   pointer is elsewhere) and egui then drops a button without a place. So a click's move, press
//!   and release are posted while the window's thread is suspended, and arrive in a row;
//! - a key's text comes from the WM_CHAR TranslateMessage makes; keys posted faster than the
//!   window takes them lose it, so each key waits for the text before the next.
//!
//! Windows only, so it runs on request:
//! `cargo test -p cdm-app --test real_input -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_customdownloadmanager");

/// The app, ended and reaped however the test leaves it (a failed assert too).
struct Process(Child, PathBuf);

impl Drop for Process {
    fn drop(&mut self) {
        // Asked to quit first (its own data folder names it), then ended if it didn't.
        let _ = Command::new(APP)
            .env("CDM_DATA_DIR", &self.1)
            .env("CDM_OFFSCREEN", "1")
            .arg("/exit")
            .status();
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn log(data: &Path) -> String {
    let mut all = String::new();
    if let Ok(dir) = std::fs::read_dir(data.join("logs")) {
        for f in dir.flatten() {
            all += &std::fs::read_to_string(f.path()).unwrap_or_default();
        }
    }
    all
}

/// Wait until `ok` holds, failing with `what` after `wait`.
fn until(what: &str, wait: Duration, mut ok: impl FnMut() -> Option<String>) {
    let end = Instant::now() + wait;
    loop {
        let Some(last) = ok() else { return };
        assert!(
            Instant::now() < end,
            "{what}: not after {wait:?}; last:\n{last}"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// A data folder whose first start asks nothing, with three downloads (two in the queue).
fn data(dir: &Path) -> PathBuf {
    let data = dir.join("data");
    let dl = dir.join("dl");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&dl).unwrap();
    let item = |id: u64, name: &str, status: &str, done: u64| {
        serde_json::json!({
            "id": id, "url": format!("https://files.example/{name}"), "file_name": name,
            "dest": dl.join(name), "size": 1000, "downloaded": done, "status": status,
            "category": "Compressed", "description": "", "last_try": null, "error": null,
            "resumable": null,
        })
    };
    let settings = serde_json::json!({
        "update_check": false, "helpers_asked": true, "extension_never_ask": true,
        "torrent_dht": false, "torrent_lsd": false, "torrent_open_port": false,
        "torrent_incoming": false,
    });
    let items = [
        item(1, "archive-one.zip", "Queued", 0),
        item(2, "archive-two.zip", "Stopped", 300),
        item(3, "notes.pdf", "Complete", 1000),
    ];
    std::fs::write(
        data.join("downloads.json"),
        serde_json::json!({ "next_id": 4, "items": items, "version": 2, "settings": settings })
            .to_string(),
    )
    .unwrap();
    data
}

/// The driver: finds the test copy's windows by its process id alone, posts input to its main
/// window, resizes it, and lists what UI Automation sees in it (`kind | name | x;y;w;h | value`).
const DRIVER: &str = r#"
param([int]$Id, [string]$Do, [string]$Kind = '', [string]$Name = '', [int]$Index = 0,
  [string]$Vk = '', [int]$Width = 0, [int]$Height = 0)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class DR {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint a, bool i, uint id);
  [DllImport("kernel32.dll")] static extern uint SuspendThread(IntPtr t);
  [DllImport("kernel32.dll")] static extern uint ResumeThread(IntPtr t);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr t);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  public static uint PidOf(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
  // A click at screen point (x, y): move, press and release, posted while the window's thread
  // is suspended so that nothing comes between them (WM_MOUSELEAVE).
  public static bool Click(IntPtr h, uint pid, int x, int y, bool right, bool twice = false) {
    uint p; uint tid = GetWindowThreadProcessId(h, out p);
    if (p != pid) return false;
    POINT c = new POINT { X = x, Y = y }; ScreenToClient(h, ref c);
    IntPtr lp = (IntPtr)((c.Y << 16) | (c.X & 0xffff));
    IntPtr t = OpenThread(0x0002, false, tid);
    if (t == IntPtr.Zero) return false;
    SuspendThread(t);
    try {
      PostMessage(h, 0x200, IntPtr.Zero, lp);
      PostMessage(h, right ? 0x204u : 0x201u, (IntPtr)(right ? 2 : 1), lp);
      PostMessage(h, right ? 0x205u : 0x202u, IntPtr.Zero, lp);
      if (twice) {
        PostMessage(h, 0x203, (IntPtr)1, lp);
        PostMessage(h, 0x202, IntPtr.Zero, lp);
      }
    } finally { ResumeThread(t); CloseHandle(t); }
    return true;
  }
  static bool Taken(IntPtr h) { IntPtr r; return SendMessageTimeout(h, 0, IntPtr.Zero, IntPtr.Zero, 2, 5000, out r) != IntPtr.Zero; }
  public static bool Key(IntPtr h, uint pid, int vk) {
    if (PidOf(h) != pid) return false;
    PostMessage(h, 0x100, (IntPtr)vk, (IntPtr)1); if (!Taken(h)) return false;
    PostMessage(h, 0x101, (IntPtr)vk, unchecked((IntPtr)(int)0xC0000001)); return Taken(h);
  }
  public static bool Close(IntPtr h, uint pid) { return PidOf(h) == pid && PostMessage(h, 0x10, IntPtr.Zero, IntPtr.Zero); }
  public static bool Size(IntPtr h, uint pid, int w, int hh) {
    return PidOf(h) == pid && SetWindowPos(h, IntPtr.Zero, 0, 0, w, hh, 0x0002 | 0x0004 | 0x0010);
  }
}
'@
$wins = New-Object System.Collections.ArrayList
[DR]::EnumWindows({ param($hw, $l)
  if ([DR]::PidOf($hw) -eq $Id -and [DR]::IsWindowVisible($hw)) {
    $t = New-Object System.Text.StringBuilder 512; [DR]::GetWindowText($hw, $t, 512) | Out-Null
    [void]$wins.Add(@($hw, $t.ToString())) }
  $true }, [IntPtr]::Zero) | Out-Null
if ($Do -eq 'wins') { foreach ($win in $wins) { "window | $($win[1])" }; return }
if ($Do -eq 'close') { foreach ($win in $wins) { if ($win[1] -eq $Name) { [DR]::Close($win[0], $Id) | Out-Null; return 'closed' } }; throw "no window '$Name'" }
$main = $null
foreach ($win in $wins) { if ($win[1] -like 'Custom Download Manager *') { $main = $win[0] } }
if (-not $main) { throw 'no main window of this process' }
function Find-All($root) {
  $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) { $c = $e.Current; $v = ''; $vp = $null
    if ($e.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)) { $v = $vp.Current.Value }
    $r = $c.BoundingRectangle
    [pscustomobject]@{ Kind = $c.ControlType.ProgrammaticName.Replace('ControlType.', ''); Name = $c.Name; R = $r; Value = $v } }
}
$root = [System.Windows.Automation.AutomationElement]::FromHandle($main)
switch ($Do) {
  'dump' { foreach ($e in Find-All $root) { if (-not $e.R.IsEmpty) { '{0} | {1} | {2};{3};{4};{5} | {6}' -f $e.Kind, $e.Name, [int]$e.R.X, [int]$e.R.Y, [int]$e.R.Width, [int]$e.R.Height, $e.Value } } }
  { $_ -in 'click', 'rclick', 'dclick' } {
    $e = @(Find-All $root | Where-Object { $_.Kind -eq $Kind -and $_.Name -eq $Name -and -not $_.R.IsEmpty })[$Index]
    if (-not $e) { throw "no $Kind '$Name' #$Index" }
    $x = [int]($e.R.X + $e.R.Width / 2); $y = [int]($e.R.Y + $e.R.Height / 2)
    if (-not [DR]::Click($main, $Id, $x, $y, $Do -eq 'rclick', $Do -eq 'dclick')) { throw 'not posted' }
    'clicked' }
  'keys' { foreach ($k in $Vk.Split(',')) { if (-not [DR]::Key($main, $Id, [int]$k)) { throw 'key not taken' } }; 'keys' }
  'size' { if (-not [DR]::Size($main, $Id, $Width, $Height)) { throw 'not resized' }; 'sized' }
}
"#;

struct Driver {
    script: PathBuf,
    pid: u32,
}

/// One element UI Automation sees in the main window.
#[derive(Debug)]
struct Seen {
    kind: String,
    name: String,
    rect: [i32; 4],
}

impl Driver {
    fn run(&self, args: &[&str]) -> String {
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&self.script)
            .args(["-Id", &self.pid.to_string()])
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        assert!(
            out.status.success(),
            "driver {args:?}: {}\n{text}",
            String::from_utf8_lossy(&out.stderr)
        );
        text
    }

    fn seen(&self) -> Vec<Seen> {
        self.run(&["-Do", "dump"])
            .lines()
            .filter_map(|l| {
                let p: Vec<&str> = l.splitn(4, " | ").collect();
                let r: Vec<i32> = p
                    .get(2)?
                    .split(';')
                    .filter_map(|n| n.parse().ok())
                    .collect();
                Some(Seen {
                    kind: p[0].into(),
                    name: p[1].into(),
                    rect: r.try_into().ok()?,
                })
            })
            .collect()
    }

    /// The visible windows of the test copy, by title.
    fn windows(&self) -> Vec<String> {
        self.run(&["-Do", "wins"])
            .lines()
            .map(|l| l.trim_start_matches("window | ").to_owned())
            .collect()
    }

    /// Closes the process's window titled `title`, as its close button does.
    fn close(&self, title: &str) {
        self.run(&["-Do", "close", "-Name", title]);
    }

    fn click(&self, kind: &str, name: &str, index: usize, right: bool) {
        let i = index.to_string();
        let what = if right { "rclick" } else { "click" };
        self.run(&["-Do", what, "-Kind", kind, "-Name", name, "-Index", &i]);
    }

    fn double_click(&self, kind: &str, name: &str, index: usize) {
        let i = index.to_string();
        self.run(&["-Do", "dclick", "-Kind", kind, "-Name", name, "-Index", &i]);
    }

    fn keys(&self, vk: &[u8]) {
        let list: Vec<String> = vk.iter().map(u8::to_string).collect();
        self.run(&["-Do", "keys", "-Vk", &list.join(",")]);
    }
}

fn rows(seen: &[Seen]) -> usize {
    // The list's rows: AccessKit's unnamed custom elements, one per row; the list's own, as
    // tall as the window, is not one.
    seen.iter()
        .filter(|s| s.kind == "Custom" && s.rect[3] < 100)
        .count()
}

fn dump(seen: &[Seen]) -> String {
    seen.iter().map(|s| format!("{s:?}\n")).collect()
}

const WAIT: Duration = Duration::from_secs(10);
const VK_ESCAPE: u8 = 0x1B;
const VK_DELETE: u8 = 0x2E;

#[test]
#[ignore = "opens the app's window (off-screen) and drives it: run with --ignored"]
fn mouse_and_keyboard_drive_the_main_window() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path());
    let child = Command::new(APP)
        .env("CDM_DATA_DIR", &data)
        .env("CDM_OFFSCREEN", "1")
        .env("CDM_TEST_ACTIVE", "1")
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut app = Process(child, data.clone());
    until("first frame", Duration::from_secs(60), || {
        let text = log(&data);
        assert!(!text.contains("panicked"), "{text}");
        assert!(app.0.try_wait().unwrap().is_none(), "the app quit:\n{text}");
        (!text.contains("first frame drawn")).then_some(text)
    });
    let script = dir.path().join("drive.ps1");
    std::fs::write(&script, DRIVER).unwrap();
    let d = Driver { script, pid };
    until("the list's three rows", WAIT, || {
        let s = d.seen();
        (rows(&s) != 3).then(|| dump(&s))
    });

    // A click selects a row: Delete below acts on it.
    // (Custom #0 is the list itself.)
    d.click("Custom", "", 1, false);

    // Delete asks before removing; Cancel keeps the download.
    d.keys(&[VK_DELETE]);
    // The question is a window of its own.
    until("Delete's question", WAIT, || {
        let w = d.windows();
        (!w.iter().any(|t| t == "Remove")).then(|| {
            w.join(
                "
",
            )
        })
    });
    assert_eq!(rows(&d.seen()), 3, "removed without asking");
    d.close("Remove");
    until("the question gone", WAIT, || {
        let w = d.windows();
        w.iter().any(|t| t == "Remove").then(|| {
            w.join(
                "
",
            )
        })
    });
    assert_eq!(rows(&d.seen()), 3, "removed by closing the question");

    // A right-click on a row opens its menu, a window of its own; Esc closes it.
    let menus = |d: &Driver| {
        d.windows()
            .into_iter()
            .filter(|t| t.starts_with("customdownloadmanager menu"))
            .count()
    };
    assert_eq!(menus(&d), 0);
    d.click("Custom", "", 2, true);
    until("the row's menu", WAIT, || {
        (menus(&d) != 1).then(|| d.windows().join("\n"))
    });
    d.keys(&[VK_ESCAPE]);
    until("the row's menu closed", WAIT, || {
        (menus(&d) != 0).then(|| d.windows().join("\n"))
    });

    // A menu bar button opens its menu.
    d.click("Button", "File", 0, false);
    until("the menu", WAIT, || {
        (menus(&d) != 1).then(|| d.windows().join("\n"))
    });
    d.keys(&[VK_ESCAPE]);
    until("the menu closed", WAIT, || {
        (menus(&d) != 0).then(|| d.windows().join("\n"))
    });

    // The footer's views filter the list: Finished has none of the three here, All has them back.
    d.click("Button", "Finished", 0, false);
    until("the Finished view", WAIT, || {
        let s = d.seen();
        (rows(&s) == 3).then(|| dump(&s))
    });
    d.click("Button", "All", 0, false);
    until("the All view", WAIT, || {
        let s = d.seen();
        (rows(&s) != 3).then(|| dump(&s))
    });

    // Options, in the menu bar, is a menu too (its Advanced opens the window).
    d.click("Button", "Options", 0, false);
    until("the Options menu", WAIT, || {
        (menus(&d) != 1).then(|| {
            d.windows().join(
                "
",
            )
        })
    });
    d.keys(&[VK_ESCAPE]);
    until("the Options menu closed", WAIT, || {
        (menus(&d) != 0).then(|| {
            d.windows().join(
                "
",
            )
        })
    });

    // Resized to its smallest (lib.rs: 860 × 520 at 100 %), the window lays itself out again:
    // the close button at its new right edge, the menu bar and the rows still there.
    d.run(&["-Do", "size", "-Width", "860", "-Height", "520"]);
    until("the layout at the smallest size", WAIT, || {
        let s = d.seen();
        let menu = s.iter().find(|s| s.kind == "Button" && s.name == "File");
        let close = s.iter().find(|s| s.kind == "Button" && s.name == "Close");
        let fits = match (menu, close) {
            (Some(m), Some(c)) => {
                let right = c.rect[0] + c.rect[2] - m.rect[0];
                (800..=870).contains(&right)
            }
            _ => false,
        };
        (!fits || rows(&s) != 3).then(|| dump(&s))
    });
    let text = log(&data);
    assert!(!text.contains("panicked"), "{text}");
}

/// A finished download's row, with the file in its place: a folder button left of the three dots,
/// a double-click as Options says (the file, its folder, its details), the folder button's click
/// the folder. The test copy opens nothing on the screen: its log says what it would have.
#[test]
#[ignore = "opens the app's window (off-screen) and drives it: run with --ignored"]
fn a_finished_row_opens_by_double_click_and_by_its_folder_button() {
    for setting in 0..3 {
        finished_row(setting);
    }
}

fn finished_row(setting: i64) {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path());
    std::fs::write(dir.path().join("dl").join("notes.pdf"), b"x").unwrap();
    let mut saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(data.join("downloads.json")).unwrap())
            .unwrap();
    saved["settings"]["double_click"] = setting.into();
    std::fs::write(data.join("downloads.json"), saved.to_string()).unwrap();
    let child = Command::new(APP)
        .env("CDM_DATA_DIR", &data)
        .env("CDM_OFFSCREEN", "1")
        .env("CDM_TEST_ACTIVE", "1")
        .spawn()
        .unwrap();
    let pid = child.id();
    let app = Process(child, data.clone());
    until("first frame", Duration::from_secs(60), || {
        let text = log(&data);
        assert!(!text.contains("panicked"), "{text}");
        (!text.contains("first frame drawn")).then_some(text)
    });
    let script = dir.path().join("drive.ps1");
    std::fs::write(&script, DRIVER).unwrap();
    let d = Driver { script, pid };
    let folder = dir.path().join("dl").join("notes.pdf");
    let said = |what: &str| {
        log(&data).contains(&format!(
            "{what} (off-screen, not opened): {}",
            folder.display()
        ))
    };
    until("the list's three rows", WAIT, || {
        let s = d.seen();
        (rows(&s) != 3).then(|| dump(&s))
    });
    // The one finished row has the folder button, left of its three dots.
    until("the folder button", WAIT, || {
        let s = d.seen();
        let n = s.iter().filter(|s| s.name == "Open folder").count();
        (n != 1).then(|| dump(&s))
    });
    let s = d.seen();
    let button = s.iter().find(|s| s.name == "Open folder").unwrap();
    let dots = s
        .iter()
        .filter(|s| s.name == "More actions" && s.rect[1] == button.rect[1])
        .next()
        .expect("the finished row's three dots");
    assert!(
        button.rect[0] + button.rect[2] <= dots.rect[0],
        "{button:?} {dots:?}"
    );

    // Options says what a double-click does.
    d.double_click("Custom", "", 3);
    match setting {
        0 => {
            until("the double-click's file", WAIT, || {
                (!said("open")).then(|| log(&data))
            });
            assert!(!said("folder"), "opened the folder too");
        }
        1 => {
            until("the double-click's folder", WAIT, || {
                (!said("folder")).then(|| log(&data))
            });
            assert!(!said("open"), "opened the file too");
        }
        _ => {
            until("the double-click's details", WAIT, || {
                let w = d.windows();
                (!w.iter().any(|t| t == "notes.pdf")).then(|| w.join("\n"))
            });
            assert!(
                !said("open") && !said("folder"),
                "opened the file or folder too"
            );
        }
    }
    // The button: the folder again (a second line in the log).
    let before = log(&data).matches("folder (off-screen").count();
    d.click("Button", "Open folder", 0, false);
    until("the button's folder", WAIT, || {
        (log(&data).matches("folder (off-screen").count() <= before).then(|| log(&data))
    });
    drop(app);
}
