#[test]
fn an_open_command_names_its_program() {
    let exe = r"C:\Program Files\Custom Download Manager\customdownloadmanager.exe";
    let ours = r#""c:\program files\custom download manager\CustomDownloadManager.exe" "%1""#;
    assert!(super::runs_program(ours, exe));
    let other = r#""C:\Program Files\qBittorrent\qbittorrent.exe" "%1""#;
    assert!(!super::runs_program(other, exe));
    assert!(!super::runs_program(ours, ""));
}
