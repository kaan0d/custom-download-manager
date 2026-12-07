/// #1216: the program a file opens with starts in the file's folder, not in CDM's own
/// working folder. A batch file writes where it runs; Windows shows its console a moment,
/// so it is run by hand: `cargo test -p cdm-app opened_in_its_folder -- --ignored`.
#[test]
#[ignore = "opens a console window for a moment"]
fn a_file_is_opened_in_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("where.cmd");
    std::fs::write(&script, "@cd > \"%~dp0cwd.txt\"\r\n").unwrap();
    assert_ne!(std::env::current_dir().unwrap(), dir.path());
    super::open_file_shell(&script).unwrap();
    let said = dir.path().join("cwd.txt");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let text = loop {
        match std::fs::read_to_string(&said) {
            Ok(t) if t.ends_with('\n') => break t,
            _ if std::time::Instant::now() > deadline => panic!("the batch file didn't run"),
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    };
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap();
    assert_eq!(real(std::path::Path::new(text.trim())), real(dir.path()));
}
