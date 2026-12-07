/// #1292: a .torrent named by its path, told from one on the web by its form alone.
#[test]
fn a_torrent_file_is_told_by_its_form() {
    for path in [
        r"C:\Users\x\Downloads\ubuntu.torrent",
        r#""D:\a b\linux.TORRENT""#,
        "/home/x/Downloads/debian.torrent",
        "debian.torrent",
    ] {
        assert!(super::torrent_file_path(path), "{path}");
    }
    for not in [
        "https://example.org/ubuntu.torrent",
        "ftp://example.org/a.torrent",
        r"C:\x\ubuntu.iso",
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
    ] {
        assert!(!super::torrent_file_path(not), "{not}");
    }
}
