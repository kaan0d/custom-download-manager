use super::{startup_command, startup_outdated};
use std::path::Path;

const EXE: &str = r"C:\Program Files\Custom Download Manager\customdownloadmanager.exe";

/// The entry Options and the installer write (#226): the program, quoted, then `/startup`.
#[test]
fn the_startup_entry_starts_mdm_in_the_tray() {
    let cmd = startup_command(Path::new(EXE));
    assert_eq!(
        cmd,
        format!("\"{EXE}\" /startup"),
        "as tools/installer/cdm.iss writes it too"
    );
    let args = cdm_ipc::parse_args(&["/startup".to_owned()]).unwrap();
    assert!(args.startup);
    assert!(!startup_outdated(&cmd, Path::new(EXE)));
}

/// An entry of a version before 0.5.0, or of its installer, is written again; one for another
/// copy of CDM, or one already up to date, is left alone.
#[test]
fn old_startup_entries_are_rewritten() {
    let exe = Path::new(EXE);
    // Options before 0.5.0, and the installer's: the program alone, quoted.
    assert!(startup_outdated(&format!("\"{EXE}\""), exe));
    // Written by hand: unquoted, in another case, with other slashes.
    assert!(startup_outdated(
        r"c:\program files\custom download manager\CUSTOMDOWNLOADMANAGER.EXE",
        exe
    ));
    assert!(startup_outdated(
        &format!("\"{}\"", EXE.replace('\\', "/").to_uppercase()),
        exe
    ));
    assert!(!startup_outdated(&format!("{EXE}2"), exe));
    // Already with it (any case).
    assert!(!startup_outdated(&format!("\"{EXE}\" /startup"), exe));
    assert!(!startup_outdated(&format!("\"{EXE}\" /STARTUP"), exe));
    // Another copy's (a portable one, a build elsewhere).
    assert!(!startup_outdated(
        r#""D:\mdm\customdownloadmanager.exe""#,
        exe
    ));
    assert!(!startup_outdated("", exe));
}

/// The installer's "Start when Windows starts" writes the entry Options writes.
#[test]
fn the_installer_writes_the_same_entry() {
    let iss = include_str!("../../../../../tools/installer/cdm.iss");
    assert!(iss.contains(
        r#"ValueName: "CustomDownloadManager"; ValueData: """{app}\{#AppExe}"" /startup""#
    ));
}

/// The installer names the .torrent ProgID as the app does, and an update leaves the torrent
/// classes and the startup entry as the user last set them in the app (first install only).
#[test]
fn the_installer_matches_the_progid_and_writes_choices_once() {
    let iss = include_str!("../../../../../tools/installer/cdm.iss");
    assert!(iss.contains(&format!(r#""Software\Classes\{}""#, super::TORRENT_PROGID)));
    assert!(!iss.contains("CustomDownloadManager.torrent"));
    let chosen: Vec<&str> = iss
        .lines()
        .filter(|l| l.starts_with("Root:"))
        .filter(|l| l.contains("Tasks: torrents") || l.contains("Tasks: startup"))
        .filter(|l| !l.contains("InstallTorrents"))
        .collect();
    assert!(chosen.len() > 10);
    for l in chosen {
        assert!(l.ends_with("Check: FirstInstall"), "{l}");
    }
}
