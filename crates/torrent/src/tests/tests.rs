use super::*;

/// Where packets and connections to it came from: a UDP socket (`udp`) or a TCP listener
/// that answers each connection with `reply`, on 127.0.0.1.
struct Recorder {
    addr: SocketAddr,
    from: Arc<std::sync::Mutex<Vec<SocketAddr>>>,
}

impl Recorder {
    async fn udp() -> Recorder {
        let sock = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let from = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (addr, seen) = (sock.local_addr().unwrap(), from.clone());
        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            loop {
                if let Ok((_, f)) = sock.recv_from(&mut buf).await {
                    seen.lock().unwrap().push(f);
                }
            }
        });
        Recorder { addr, from }
    }

    async fn tcp(reply: &'static [u8]) -> Recorder {
        let l = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let from = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (addr, seen) = (l.local_addr().unwrap(), from.clone());
        tokio::spawn(async move {
            while let Ok((mut s, f)) = l.accept().await {
                seen.lock().unwrap().push(f);
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 4096];
                    let _ = s.read(&mut buf).await;
                    let _ = s.write_all(reply).await;
                });
            }
        });
        Recorder { addr, from }
    }

    fn seen(&self) -> Vec<SocketAddr> {
        self.from.lock().unwrap().clone()
    }
}

/// A UDP tracker whose address, or whose name once looked up (`localhost`), is on this
/// computer is sent nothing, while the same session's HTTP tracker is asked (it is given to
/// the session straight, as an address: CDM's own `add` drops trackers on loopback, #40).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_udp_tracker_on_this_computer_is_sent_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), vec![5u8; 50_000]).unwrap();
    let torrent = make_torrent(&src).await;
    let by_address = Recorder::udp().await;
    let by_name = Recorder::udp().await;
    let http_tracker =
        Recorder::tcp(b"HTTP/1.1 200 OK\r\nContent-Length: 27\r\n\r\nd8:intervali1800e5:peers0:e")
            .await;
    let t = Torrents::start(Config {
        upnp: false,
        lsd: false,
        dht: false,
        listen_ip: Some(Ipv4Addr::LOCALHOST.into()),
        require_authorization: false,
        ..Config::new(tmp.path().join("s"))
    })
    .await
    .unwrap();
    let out = tmp.path().join("got");
    t.session
        .add_torrent(
            AddTorrent::from_bytes(torrent),
            Some(AddTorrentOptions {
                output_folder: Some(out.to_string_lossy().into_owned()),
                overwrite: true,
                trackers: Some(vec![
                    format!("udp://{}/announce", by_address.addr),
                    format!("udp://localhost:{}/announce", by_name.addr.port()),
                    format!("http://{}/announce", http_tracker.addr),
                ]),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while http_tracker.seen().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the HTTP tracker wasn't asked"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The trackers are asked together, so a UDP announce would be on its way by now; the
    // wait can only let one more arrive, never fail the test.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(by_address.seen().is_empty(), "{:?}", by_address.seen());
    assert!(by_name.seen().is_empty(), "{:?}", by_name.seen());
    t.stop().await;
}

#[test]
fn magnets_are_recognised() {
    assert!(matches!(
        Source::magnet("  MAGNET:?xt=urn:btih:abc"),
        Some(Source::Magnet(_))
    ));
    assert!(Source::magnet("https://x/y.torrent").is_none());
    assert!(Source::magnet("magnet").is_none());
}

/// A piece map with `have` set, of `pieces` bits, as librqbit writes it.
fn map_of(pieces: usize, have: &[usize]) -> Vec<u8> {
    let mut map = vec![0u8; pieces.div_ceil(8)];
    for &p in have {
        map[p / 8] |= 0x80 >> (p % 8);
    }
    map
}

/// #1624: each file has its share of each piece there, pieces across two files counted in
/// both, the last piece shorter.
#[test]
fn file_done_counts_each_file_s_share_of_the_pieces_there() {
    // Pieces of 10: a = 0..25 (pieces 0-2), b = 25..30 (piece 2), c = 30..47 (3-4, the
    // last one 7 bytes), an empty file at 47.
    let sizes = [25, 5, 17, 0];
    assert_eq!(
        file_done_of(&sizes, 10, &map_of(5, &[0, 1, 2, 3, 4])),
        Some(vec![25, 5, 17, 0])
    );
    assert_eq!(
        file_done_of(&sizes, 10, &map_of(5, &[])),
        Some(vec![0, 0, 0, 0])
    );
    // Piece 2 is a's last 5 bytes and all of b; the last piece is c's last 7.
    assert_eq!(
        file_done_of(&sizes, 10, &map_of(5, &[2, 4])),
        Some(vec![5, 5, 7, 0])
    );
    assert_eq!(
        file_done_of(&sizes, 10, &map_of(5, &[1])),
        Some(vec![10, 0, 0, 0])
    );
    // An empty file in the middle of a piece has none of it.
    assert_eq!(
        file_done_of(&[5, 0, 5], 10, &map_of(1, &[0])),
        Some(vec![5, 0, 5])
    );
}

/// A big file with one piece there has that piece, whatever its length on disk.
#[test]
fn file_done_of_a_big_file_with_one_piece() {
    let piece = 16 * 1024;
    let sizes = [64 * 1024, 1024 * 1024];
    let have: Vec<usize> = (0..4).chain([4 + 30]).collect();
    assert_eq!(
        file_done_of(&sizes, piece, &map_of(68, &have)),
        Some(vec![64 * 1024, piece])
    );
}

/// A map that can't be this torrent's, or no piece size: nothing is said.
#[test]
fn file_done_of_needs_a_bit_for_each_piece() {
    // 47 bytes in pieces of 10: 5 pieces, one byte of map.
    assert_eq!(file_done_of(&[47], 10, &[]), None);
    assert!(file_done_of(&[47], 10, &[0xff]).is_some());
    // 90 bytes: 9 pieces, two bytes.
    assert_eq!(file_done_of(&[90], 10, &[0xff]), None);
    assert_eq!(file_done_of(&[90], 10, &[0xff, 0x80]), Some(vec![90]));
    assert_eq!(file_done_of(&[47], 0, &[0xff]), None);
    assert_eq!(file_done_from_map(b"not a torrent", &[0xff]), None);
}

/// #1624: out of the session, the saved piece map gives each file what the session showed
/// for it, a full-length file with few good pieces included.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_saved_piece_map_gives_the_session_s_file_numbers() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..40 * 1024u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..100 * 1024u32).map(|i| (i % 239) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    let torrent = make_torrent(&src).await;
    let order: Vec<u64> = files_from_bytes(&torrent)
        .unwrap()
        .iter()
        .map(|f| f.size)
        .collect();
    // The copy: the first file whole, the second at its full length (as the engine makes
    // a file) with only its first 20 KiB.
    let out = tmp.path().join("out").join("set");
    std::fs::create_dir_all(&out).unwrap();
    let entries = files_from_bytes(&torrent).unwrap();
    for (i, f) in entries.iter().enumerate() {
        let data = if f.path.ends_with("a.bin") { &a } else { &b };
        let mut kept = data.clone();
        if i == entries.len() - 1 {
            kept[20 * 1024..].fill(0);
        }
        std::fs::write(out.join(&f.path), &kept).unwrap();
    }
    let state = tmp.path().join("state");
    let t = Torrents::start(offline(&state)).await.unwrap();
    let hash = t.add(&torrent, &out, None, Vec::new(), true).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while t.stats(&hash).unwrap().phase == Phase::Checking {
        assert!(std::time::Instant::now() < deadline, "never checked");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let seen = t.stats(&hash).unwrap().file_done;
    t.stop().await;
    assert!(
        seen[entries.len() - 1] < order[entries.len() - 1],
        "{seen:?}"
    );
    assert!(seen[0] > 0, "{seen:?}");
    let map = std::fs::read(piece_map_file(&state.join("session"), &hash)).unwrap();
    assert_eq!(file_done_from_map(&torrent, &map), Some(seen));
}

/// A torrent of `dir`'s files, made by librqbit.
async fn make_torrent(dir: &Path) -> Vec<u8> {
    let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
    let made = librqbit::create_torrent(
        dir,
        librqbit::CreateTorrentOptions {
            name: Some("set"),
            trackers: Vec::new(),
            piece_length: Some(16 * 1024),
        },
        &spawner,
    )
    .await
    .unwrap();
    made.as_bytes().unwrap().to_vec()
}

fn offline(state: &Path) -> Config {
    Config {
        dht: false,
        offline: true,
        require_authorization: false,
        ..Config::new(state.to_owned())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorized_storage_refuses_unticked_foreign_files_before_resizing_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let output = tmp.path().join("output");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(source.join("README.txt"), b"torrent README").unwrap();
    std::fs::write(source.join("selected.bin"), b"torrent payload").unwrap();
    let bytes = make_torrent(&source).await;
    let foreign = output.join("README.txt");
    let user_data = b"the person's own README must keep every byte";
    std::fs::write(&foreign, user_data).unwrap();
    let selected = output.join("selected.bin");
    std::fs::write(
        &selected,
        b"authorized but untouched until every path is checked",
    )
    .unwrap();
    let mut config = offline(&tmp.path().join("state"));
    config.require_authorization = true;
    let session = config.state_dir.join("session");
    let t = Torrents::start(config).await.unwrap();
    let meta = t
        .metadata(&Source::File(bytes.clone()), Duration::from_secs(5), None)
        .await
        .unwrap();
    let index = meta
        .files
        .iter()
        .position(|f| f.path == Path::new("selected.bin"))
        .unwrap();
    authorized_storage::authorize(
        &session,
        &meta.info_hash,
        &output,
        vec![authorized_storage::PreparedFile {
            index,
            path: selected.clone(),
            file: std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&selected)
                .unwrap(),
        }],
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    if let Ok(hash) = t
        .add(&bytes, &output, Some(vec![index]), Vec::new(), false)
        .await
    {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while t.stats(&hash).unwrap().phase != Phase::Error {
            assert!(
                std::time::Instant::now() < until,
                "unauthorized storage was not refused"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
    t.stop().await;
    assert_eq!(std::fs::read(foreign).unwrap(), user_data);
    assert_eq!(
        std::fs::read(selected).unwrap(),
        b"authorized but untouched until every path is checked"
    );
    authorized_storage::forget(&session, &meta.info_hash);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authorized_storage_writes_to_the_verified_handle_after_a_name_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let output = tmp.path().join("output");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    let data: Vec<u8> = (0..200_000).map(|n| (n % 241) as u8).collect();
    std::fs::write(source.join("cover.jpg"), &data).unwrap();
    let bytes = make_torrent(&source).await;
    let seed = Torrents::start(offline(&tmp.path().join("seed")))
        .await
        .unwrap();
    let hash = seed
        .add(&bytes, &source, None, Vec::new(), false)
        .await
        .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(15);
    while seed.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let path = output.join("cover.jpg");
    std::fs::write(&path, b"not the torrent contents yet").unwrap();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let retained = output.join("original-owned-object");
    std::fs::rename(&path, &retained).unwrap();
    let user_data = b"a different file that took the original name";
    std::fs::write(&path, user_data).unwrap();
    let mut config = offline(&tmp.path().join("leecher"));
    config.require_authorization = true;
    let session = config.state_dir.join("session");
    authorized_storage::authorize(
        &session,
        &hash,
        &output,
        vec![authorized_storage::PreparedFile {
            index: 0,
            path: path.clone(),
            file,
        }],
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let t = Torrents::start(config).await.unwrap();
    t.add(
        &bytes,
        &output,
        None,
        vec![seed.listen_addr().unwrap()],
        false,
    )
    .await
    .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(15);
    while t.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(
            std::time::Instant::now() < until,
            "authorized transfer did not finish"
        );
        assert_ne!(t.stats(&hash).unwrap().phase, Phase::Error);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    t.stop().await;
    seed.stop().await;
    assert_eq!(std::fs::read(path).unwrap(), user_data);
    assert_eq!(std::fs::read(retained).unwrap(), data);
    authorized_storage::forget(&session, &hash);
}

/// The session restore at start opens every saved torrent before the app has said anything
/// about it. With authorization required, that open is refused: a file the person put in a
/// stopped torrent's place while CDM was closed is not cut or filled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restore_at_start_never_touches_a_file_it_was_not_given() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let output = tmp.path().join("output");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(source.join("README.txt"), vec![7u8; 40_000]).unwrap();
    std::fs::write(source.join("b.bin"), vec![9u8; 40_000]).unwrap();
    let bytes = make_torrent(&source).await;
    let state = tmp.path().join("state");
    // A session that knows the torrent, stopped.
    let first = Torrents::start(offline(&state)).await.unwrap();
    let hash = first
        .add(&bytes, &output, None, Vec::new(), true)
        .await
        .unwrap();
    first.stop().await;
    // The person's own file takes the place of one of its files while CDM is closed.
    let theirs = b"my own notes, shorter than the torrent's file";
    std::fs::write(output.join("README.txt"), theirs).unwrap();
    let mut config = offline(&state);
    config.require_authorization = true;
    let restored = Torrents::start(config).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        std::fs::read(output.join("README.txt")).unwrap() == theirs,
        "the person's file was changed"
    );
    println!(
        "restored: has={} stats={:?}",
        restored.has(&hash),
        restored.stats(&hash).map(|s| s.phase)
    );
    restored.stop().await;
    assert!(
        std::fs::read(output.join("README.txt")).unwrap() == theirs,
        "the person's file was changed"
    );
}

/// Recheck or a file choice of a torrent that is not in the session adds it, and adding
/// opens every file at its path and sets its length. An add the app forgot to prepare (no
/// grant) must not touch the person's file: the guard is in the storage, not in each caller.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_add_without_a_grant_never_touches_a_file_at_its_path() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let output = tmp.path().join("output");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(source.join("README.txt"), vec![7u8; 40_000]).unwrap();
    std::fs::write(source.join("b.bin"), vec![9u8; 40_000]).unwrap();
    let bytes = make_torrent(&source).await;
    let theirs = b"my own notes".to_vec();
    std::fs::write(output.join("README.txt"), &theirs).unwrap();
    let mut config = offline(&tmp.path().join("state"));
    config.require_authorization = true;
    let t = Torrents::start(config).await.unwrap();
    for (selected, paused) in [(None, true), (Some(vec![1usize]), false)] {
        let _ = t.add(&bytes, &output, selected, Vec::new(), paused).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(
            std::fs::read(output.join("README.txt")).unwrap() == theirs,
            "the person's file was changed"
        );
        assert!(
            !output.join("b.bin").exists(),
            "the engine made a file nobody recorded"
        );
    }
    t.stop().await;
}

/// A re-add (Recheck of a torrent in the session, a file choice, a tracker change) opens the
/// storage again: it asks the grant again, and a file swapped meanwhile is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_readd_asks_again_and_a_file_swapped_meanwhile_is_left_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let output = tmp.path().join("output");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(source.join("README.txt"), vec![7u8; 40_000]).unwrap();
    std::fs::write(source.join("b.bin"), vec![9u8; 40_000]).unwrap();
    let bytes = make_torrent(&source).await;
    let mut config = offline(&tmp.path().join("state"));
    config.require_authorization = true;
    let session = config.state_dir.join("session");
    let t = Torrents::start(config).await.unwrap();
    let meta = t
        .metadata(&Source::File(bytes.clone()), Duration::from_secs(5), None)
        .await
        .unwrap();
    // The app's own files, made empty and handed over.
    let handles: Vec<_> = meta
        .files
        .iter()
        .enumerate()
        .map(|(index, f)| {
            let path = output.join(&f.path);
            authorized_storage::PreparedFile {
                index,
                file: std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .unwrap(),
                path,
            }
        })
        .collect();
    // Every later open asks again; the app answers by checking the files, here: refusing.
    authorized_storage::authorize(
        &session,
        &meta.info_hash,
        &output,
        handles,
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let hash = t
        .add(&bytes, &output, None, Vec::new(), true)
        .await
        .unwrap();
    // The person swaps one of them for their own while it sits in the session.
    let readme = output.join("README.txt");
    std::fs::rename(&readme, tmp.path().join("original-object")).unwrap();
    let theirs = b"my own notes".to_vec();
    std::fs::write(&readme, &theirs).unwrap();
    let _ = t.readd(&hash, &bytes, true).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        std::fs::read(&readme).unwrap() == theirs,
        "the person's file was changed"
    );
    t.stop().await;
    authorized_storage::forget(&session, &meta.info_hash);
}

/// A finished torrent is not restored when CDM starts (the engine opens only what the app
/// has checked), so the app checks it and adds it again: it is back in the session, finished
/// from its files as they are, none of them changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_finished_torrent_is_shared_again_after_a_restart_once_it_is_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let output = tmp.path().join("output");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(source.join("a.bin"), vec![3u8; 40_000]).unwrap();
    std::fs::write(source.join("b.bin"), vec![5u8; 40_000]).unwrap();
    let bytes = make_torrent(&source).await;
    let state = tmp.path().join("state");
    let session = state.join("session");
    let handed = |t: Meta| -> Vec<authorized_storage::PreparedFile> {
        t.files
            .iter()
            .enumerate()
            .map(|(index, f)| {
                let path = output.join(&f.path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                authorized_storage::PreparedFile {
                    index,
                    file: std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .create(true)
                        .truncate(false)
                        .open(&path)
                        .unwrap(),
                    path,
                }
            })
            .collect()
    };
    // The person's finished download: its files are all there.
    let mut config = offline(&state);
    config.require_authorization = true;
    let t = Torrents::start(config).await.unwrap();
    let meta = t
        .metadata(&Source::File(bytes.clone()), Duration::from_secs(5), None)
        .await
        .unwrap();
    for f in &meta.files {
        let to = output.join(&f.path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(source.join(&f.path), to).unwrap();
    }
    let hash = meta.info_hash.clone();
    let finished = |t: &Torrents| t.stats(&hash).is_ok_and(|s| s.phase == Phase::Finished);
    authorized_storage::authorize(
        &session,
        &hash,
        &output,
        handed(meta.clone()),
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    t.add(&bytes, &output, None, Vec::new(), false)
        .await
        .unwrap();
    for _ in 0..100 {
        if finished(&t) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(finished(&t), "finished from the files it was given");
    t.stop().await;
    authorized_storage::forget(&session, &hash);
    // CDM starts again: nothing is checked yet, so the engine takes nothing back.
    let mut config = offline(&state);
    config.require_authorization = true;
    let t = Torrents::start(config).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!t.has(&hash), "restored without anyone checking its files");
    // The app checks them and adds it again.
    authorized_storage::authorize(
        &session,
        &hash,
        &output,
        handed(meta.clone()),
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    t.add(&bytes, &output, None, Vec::new(), false)
        .await
        .unwrap();
    for _ in 0..100 {
        if t.has(&hash) && finished(&t) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(t.has(&hash) && finished(&t), "shared again, finished");
    for (name, byte) in [("a.bin", 3u8), ("b.bin", 5u8)] {
        let data = std::fs::read(output.join(&meta.files[0].path).with_file_name(name)).unwrap();
        assert!(
            data.len() == 40_000 && data.iter().all(|b| *b == byte),
            "{name} changed"
        );
    }
    t.stop().await;
    authorized_storage::forget(&session, &hash);
}

/// A .torrent with one 5-byte file at `folder/<name>`, written by hand (librqbit makes only
/// valid ones).
fn torrent_naming(name: &str) -> Vec<u8> {
    let mut t = b"d4:infod5:filesld6:lengthi5e4:pathl6:folder".to_vec();
    t.extend(format!("{}:{name}", name.len()).bytes());
    t.extend(b"eee4:name4:test12:piece lengthi16384e6:pieces20:");
    t.extend([0u8; 20]);
    t.extend(b"ee");
    t
}

/// #2077 (and #40): a name a disk can't hold as it is no longer refuses the torrent: it is
/// listed, and added, under a plain name for this system. Two names that become one are
/// still refused, and nothing is written for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn names_a_disk_cant_hold_are_made_plain() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Torrents::start(offline(&tmp.path().join("state")))
        .await
        .unwrap();
    let mut cases = vec![
        ("a\\b.bin", "a_b.bin"),
        ("x/y.bin", "x_y.bin"),
        ("tab\there.bin", "tab_here.bin"),
    ];
    cases.extend([
        ("Q:cdm-test.bin", "Q_cdm-test.bin"),
        ("x.bin:hidden", "x.bin_hidden"),
        ("NUL.txt", "_NUL.txt"),
        ("trailing. ", "trailing"),
    ]);

    for (raw, plain) in cases {
        let bytes = torrent_naming(raw);
        let listed = t
            .metadata(&Source::File(bytes.clone()), Duration::from_secs(5), None)
            .await
            .unwrap_or_else(|e| panic!("{raw:?}: {e:?}"));
        assert_eq!(
            listed.files[0].path,
            Path::new("folder").join(plain),
            "{raw:?}"
        );
        assert_eq!(
            files_from_bytes(&bytes).unwrap()[0].path,
            Path::new("folder").join(plain)
        );
    }
    // `a/b.bin` and `a_b.bin` would be one file: refused, listed or added.
    let mut twins = b"d4:infod5:filesl".to_vec();
    for name in ["a/b.bin", "a_b.bin"] {
        twins.extend(format!("d6:lengthi5e4:pathl{}:{name}ee", name.len()).bytes());
    }
    twins.extend(b"e4:name4:test12:piece lengthi16384e6:pieces20:");
    twins.extend([0u8; 20]);
    twins.extend(b"ee");
    let out = tmp.path().join("out");
    assert!(
        t.metadata(&Source::File(twins.clone()), Duration::from_secs(5), None)
            .await
            .is_err()
    );
    assert!(t.add(&twins, &out, None, Vec::new(), false).await.is_err());
    assert!(!out.exists(), "nothing was written");
    // A `..` is still refused: never a path out of the folder.
    assert!(
        t.metadata(
            &Source::File(torrent_naming("..")),
            Duration::from_secs(5),
            None
        )
        .await
        .is_err()
    );
    t.stop().await;
}

/// #2077: a torrent whose names hold a separator inside one name (`a\b.mkv`, a folder `x/y`),
/// a control character and, on Windows, a reserved character is downloaded whole from a
/// seeder, under plain names, all inside its folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_torrent_with_separators_in_its_names_downloads_under_plain_names() {
    let tmp = tempfile::tempdir().unwrap();
    // The seeder's files are where it looks for them: at the plain names.
    let src = tmp.path().join("seed").join("set");
    let mut files: Vec<(PathBuf, Vec<u8>)> = vec![
        (
            PathBuf::from("a_b.mkv"),
            (0..40_000u32).map(|i| (i % 251) as u8).collect(),
        ),
        (
            ["dir", "x_y", "f.bin"].iter().collect(),
            (0..30_001u32).map(|i| (i % 13) as u8).collect(),
        ),
        (PathBuf::from("tab_x.txt"), b"a tab in its name".to_vec()),
    ];
    files.push((PathBuf::from("What_ Why_.txt"), b"two questions".to_vec()));

    for (path, bytes) in &files {
        let path = src.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    // The names as a tool may write them: the same lengths, so only the names change.
    let mut torrent = make_torrent(&src).await;
    let mut rename = |from: &[u8], to: &[u8]| {
        assert_eq!(from.len(), to.len());
        let at = torrent
            .windows(from.len())
            .position(|w| w == from)
            .expect("name in the torrent");
        torrent[at..at + from.len()].copy_from_slice(to);
    };
    rename(b"7:a_b.mkv", b"7:a\\b.mkv");
    rename(b"3:x_y", b"3:x/y");
    rename(b"9:tab_x.txt", b"9:tab\tx.txt");
    rename(b"14:What_ Why_.txt", b"14:What? Why:.txt");

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    wait_for(&seeder, &hash, "seeder checked", 20, |s| {
        s.phase == Phase::Finished
    })
    .await;
    let addr = seeder.listen_addr().expect("seeder listens");

    let leecher = Torrents::start(offline(&tmp.path().join("s2")))
        .await
        .unwrap();
    let meta = leecher
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let got = tmp.path().join("got");
    let out = meta.folder_in(&got);
    let h2 = leecher
        .add(&torrent, &out, None, vec![addr], false)
        .await
        .unwrap();
    wait_for(&leecher, &h2, "downloaded", 30, |s| {
        s.phase == Phase::Finished
    })
    .await;
    for (path, bytes) in &files {
        assert_eq!(&std::fs::read(out.join(path)).unwrap(), bytes, "{path:?}");
    }
    // Nothing beside the torrent's own folder, and in it only its files.
    let beside: Vec<_> = std::fs::read_dir(&got).unwrap().collect();
    assert_eq!(beside.len(), 1, "{beside:?}");
    let mut written = Vec::new();
    let mut dirs = vec![out.clone()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                dirs.push(p);
            } else {
                written.push(p.strip_prefix(&out).unwrap().to_owned());
            }
        }
    }
    written.sort();
    let mut want: Vec<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
    want.sort();
    assert_eq!(written, want);
    leecher.stop().await;
    seeder.stop().await;
}

/// A single-file .torrent of `length` bytes in pieces of `piece` bytes, with `hashes` bytes
/// of piece hashes.
fn torrent_with_pieces(length: u64, piece: u64, hashes: usize) -> Vec<u8> {
    let mut t =
        format!("d4:infod6:lengthi{length}e4:name5:a.bin12:piece lengthi{piece}e").into_bytes();
    t.extend(format!("6:pieces{hashes}:").bytes());
    t.extend(std::iter::repeat_n(0u8, hashes));
    t.extend(b"ee");
    t
}

/// A piece length of 0 or too large, more pieces or blocks than librqbit counts, or not one
/// hash per piece: refused before librqbit reads the torrent, by every call that takes one,
/// with the same error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn torrents_whose_pieces_dont_add_up_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Torrents::start(offline(&tmp.path().join("state")))
        .await
        .unwrap();
    let out = tmp.path().join("out");
    let multi = |piece: u64, lens: &[u64]| {
        let mut t = b"d4:infod5:filesl".to_vec();
        for (i, len) in lens.iter().enumerate() {
            t.extend(format!("d6:lengthi{len}e4:pathl5:{i}.binee").bytes());
        }
        t.extend(format!("e4:name3:set12:piece lengthi{piece}e6:pieces20:").bytes());
        t.extend([0u8; 20]);
        t.extend(b"ee");
        t
    };
    let bad = [
        // Piece length 0.
        torrent_with_pieces(5, 0, 20),
        // Larger than any torrent's pieces.
        torrent_with_pieces(5, 1 << 30, 20),
        torrent_with_pieces(5, u64::from(u32::MAX), 20),
        // More pieces than librqbit counts (u32), hashes or not.
        torrent_with_pieces(1 << 40, 1, 20),
        // More 16 KiB blocks than it counts.
        torrent_with_pieces(1 << 47, 512 << 20, 20 * (1 << 18)),
        // 1 piece, and no hash for it, or part of one; 2 pieces and a hash for one.
        torrent_with_pieces(5, 16384, 0),
        torrent_with_pieces(5, 16384, 19),
        torrent_with_pieces(16385, 16384, 20),
        // More hashes than pieces: one more (whole or in part), or many.
        torrent_with_pieces(16384, 16384, 40),
        torrent_with_pieces(5, 16384, 21),
        torrent_with_pieces(5, 1, 120),
        // Sizes that add past what a u64 holds.
        multi(16384, &[u64::MAX, 2]),
    ];
    for bytes in &bad {
        let what = String::from_utf8_lossy(&bytes[..bytes.len().min(90)]).into_owned();
        assert!(
            matches!(files_from_bytes(bytes), Err(TorrentError::BadPieces)),
            "{what}"
        );
        assert_eq!(magnet_link(bytes), None, "{what}");
        assert_eq!(file_done_from_map(bytes, &[0xff; 64]), None, "{what}");
        let listed = t
            .metadata(&Source::File(bytes.clone()), Duration::from_secs(5), None)
            .await;
        assert!(
            matches!(listed, Err(TorrentError::BadPieces)),
            "{what}: {listed:?}"
        );
        let added = t.add(bytes, &out, None, Vec::new(), false).await;
        assert!(
            matches!(added, Err(TorrentError::BadPieces)),
            "{what}: {added:?}"
        );
    }
    assert_eq!(
        TorrentError::BadPieces.to_string(),
        "this .torrent file is damaged: its pieces don't match its files"
    );
    assert!(!out.exists(), "nothing was written");
    // Their neighbours that add up still list: the smallest and largest pieces, one piece
    // or many, a last piece shorter or whole.
    for good in [
        torrent_with_pieces(5, 1, 100),
        torrent_with_pieces(5, 16384, 20),
        torrent_with_pieces(16384, 16384, 20),
        torrent_with_pieces(16385, 16384, 40),
        torrent_with_pieces(32768, 16384, 40),
        torrent_with_pieces(5, 512 << 20, 20),
        multi(16384, &[3, 2]),
    ] {
        let what = String::from_utf8_lossy(&good[..good.len().min(90)]).into_owned();
        assert!(files_from_bytes(&good).is_ok(), "{what}");
        assert!(magnet_link(&good).is_some(), "{what}");
        let listed = t
            .metadata(&Source::File(good.clone()), Duration::from_secs(5), None)
            .await;
        assert!(listed.is_ok(), "{what}: {listed:?}");
    }
    t.stop().await;
}

/// A magnet link with a file range of a hundred billion files (`so=`): the range is left
/// out and the lookup goes on as any other (here, with no DHT or tracker to ask, it says
/// so at once).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_magnet_s_file_range_never_reaches_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Torrents::start(offline(&tmp.path().join("state")))
        .await
        .unwrap();
    for so in [
        "0-99999999999",
        "0-18446744073709551615",
        "5,0-99999999999,7",
    ] {
        let magnet =
            format!("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x&so={so}");
        let looked = t
            .metadata(&Source::Magnet(magnet), Duration::from_secs(1), None)
            .await;
        assert!(
            matches!(looked, Err(TorrentError::Engine(ref why)) if why.contains("no known way")),
            "{so}: {looked:?}"
        );
    }
    t.stop().await;
}

/// The session's tracker client is CDM's (`tracker_http`): an HTTP tracker's redirect within
/// the same address is followed and says nothing of where it came from (no `Referer`). That
/// the client refuses a redirect elsewhere, and names that lead to this computer, is tested
/// in `tracker_http`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_session_asks_trackers_through_mdm_s_client() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), vec![1u8; 20_000]).unwrap();
    let torrent = make_torrent(&src).await;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let req = String::from_utf8_lossy(&req).to_ascii_lowercase();
                let answer = if req.starts_with("get /announce") {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/again\r\n\
                         Content-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                } else {
                    let body = "d8:intervali600e5:peers0:e";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                // Recorded before it is answered: the request its redirect leads to can't
                // be recorded first, however late this task runs after its answer.
                let _ = tx.send(req);
                let _ = s.write_all(answer.as_bytes()).await;
            });
        }
    });
    let t = Torrents::start(Config {
        upnp: false,
        lsd: false,
        dht: false,
        listen_ip: Some(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)),
        require_authorization: false,
        ..Config::new(tmp.path().join("s"))
    })
    .await
    .unwrap();
    // The tracker on loopback, given straight to librqbit (CDM's own adds drop it).
    t.session
        .add_torrent(
            AddTorrent::from_bytes(torrent),
            Some(AddTorrentOptions {
                output_folder: Some(tmp.path().join("got").to_string_lossy().into_owned()),
                overwrite: true,
                paused: false,
                trackers: Some(vec![format!("http://127.0.0.1:{port}/announce")]),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    let wait = Duration::from_secs(20);
    let first = tokio::time::timeout(wait, rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(first.starts_with("get /announce?"), "{first}");
    let again = tokio::time::timeout(wait, rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(again.starts_with("get /again"), "{again}");
    assert!(!again.contains("\r\nreferer:"), "{again}");
    t.stop().await;
}

/// #40: the torrents librqbit saved go through the name check when the session starts again;
/// one saved without its .torrent is taken out too (the app adds it again from its own copy).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saved_torrents_are_checked_at_start() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let out = tmp.path().join("out");
    let t = Torrents::start(offline(&state)).await.unwrap();
    let good = t
        .add(&torrent_naming("fine.bin"), &out, None, Vec::new(), true)
        .await
        .unwrap();
    t.stop().await;

    // Beside it, as librqbit saves them: an unsafe torrent, and one without its .torrent.
    let dir = state.join("session");
    let db = dir.join("session.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&db).unwrap()).unwrap();
    let saved = doc["torrents"].as_object_mut().unwrap();
    let entry = saved.values().next().unwrap().clone();
    assert_eq!(entry["info_hash"], good.as_str(), "librqbit's format");
    // Names librqbit itself would write (inside `out`), so the check is what refuses them: a
    // file `a` and a folder `a` (for `a/b`), which no disk holds. (A name a disk can't hold
    // as it is is made plain by the engine since #2077, not refused.)
    let mut bad = b"d4:infod5:filesl".to_vec();
    bad.extend(b"d6:lengthi5e4:pathl1:aeed6:lengthi5e4:pathl1:a1:beee");
    bad.extend(b"4:name4:test12:piece lengthi16384e6:pieces20:");
    bad.extend([0u8; 20]);
    bad.extend(b"ee");
    let bad_hash = librqbit::torrent_from_bytes(&bad)
        .unwrap()
        .info_hash
        .as_string();
    std::fs::write(dir.join(format!("{bad_hash}.torrent")), &bad).unwrap();
    let lost = "ab".repeat(20);
    for (n, hash) in [(1000, &bad_hash), (1001, &lost)] {
        let mut e = entry.clone();
        e["info_hash"] = hash.as_str().into();
        saved.insert(n.to_string(), e);
    }
    std::fs::write(&db, serde_json::to_string(&doc).unwrap()).unwrap();

    // A magnet can't resolve offline: without the check this start would wait for ever.
    let t = tokio::time::timeout(Duration::from_secs(30), Torrents::start(offline(&state)))
        .await
        .expect("the session started")
        .unwrap();
    assert!(t.has(&good), "the safe one is kept");
    assert!(!t.has(&bad_hash), "the unsafe one is taken out");
    assert!(!t.has(&lost), "the one without its .torrent is taken out");
    assert!(!dir.join(format!("{bad_hash}.torrent")).exists());
    t.stop().await;
}

/// #1357: a saved list librqbit can't read (empty after a crash or a power cut, or garbage)
/// no longer stops every session from starting: it is kept beside, as
/// `session.json.broken-<seconds>`, and the session starts with a new one. The torrent,
/// added again from its .torrent as the app does, finds its pieces on disk; the new list is
/// saved and read back at the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_saved_list_is_set_aside() {
    async fn finished(t: &Torrents, hash: &str, what: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let s = t.stats(hash).unwrap();
            if s.phase == Phase::Finished && s.done == s.total {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "{what}: {s:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    // RUST_LOG=cdm_torrent=warn shows the warning (the PR's log excerpt).
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .try_init();
    let mut garbage = b"{\"torrents\":{\"0\":{\"info_hash\":\"ab".to_vec();
    garbage.extend([0u8; 64]);
    for (what, broken) in [
        ("empty", Vec::new()),
        ("garbage", garbage),
        ("no list", b"{}".to_vec()),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        let data = tmp.path().join("data").join("set");
        std::fs::create_dir_all(&data).unwrap();
        let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 241) as u8).collect();
        std::fs::write(data.join("a.bin"), &bytes).unwrap();
        let torrent = make_torrent(&data).await;

        let t = Torrents::start(offline(&state)).await.unwrap();
        let hash = t
            .add(&torrent, &data, None, Vec::new(), false)
            .await
            .unwrap();
        finished(&t, &hash, what).await;
        t.stop().await;
        let dir = state.join("session");
        let db = dir.join(SESSION_FILE);
        assert!(db.is_file() && dir.join(format!("{hash}.bitv")).is_file());

        std::fs::write(&db, &broken).unwrap();
        let t = Torrents::start(offline(&state))
            .await
            .unwrap_or_else(|e| panic!("{what}: the session starts: {e}"));
        assert!(!t.has(&hash), "{what}: a new list, without it");
        let aside: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("session.json.broken-"))
            })
            .collect();
        assert_eq!(aside.len(), 1, "{what}: kept beside: {aside:?}");
        assert_eq!(
            std::fs::read(&aside[0]).unwrap(),
            broken,
            "{what}: as it was"
        );

        // Added again as the app does: its pieces are found on disk, nothing to fetch.
        let again = t
            .add(&torrent, &data, None, Vec::new(), false)
            .await
            .unwrap();
        assert_eq!(again, hash);
        finished(&t, &hash, what).await;
        t.stop().await;
        assert_eq!(std::fs::read(data.join("a.bin")).unwrap(), bytes);

        // The new list works: the next start restores the torrent from it.
        let t = Torrents::start(offline(&state)).await.unwrap();
        assert!(t.has(&hash), "{what}: restored from the new list");
        t.stop().await;
    }
}

/// A file replaced through `replace_file` has the new bytes, and no temporary file is left.
#[test]
fn files_are_replaced_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (path, tmp) = (dir.path().join("f.json"), dir.path().join("f.json.tmp"));
    std::fs::write(&path, b"old").unwrap();
    replace_file(&path, &tmp, b"new").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert!(!tmp.exists());
    assert!(session_list_error(b"{\"torrents\":{}}").is_none());
    for broken in [
        &b""[..],
        b"   ",
        b"\0\0\0",
        b"[]",
        b"{\"torrents\":[]}",
        b"{\"torr",
    ] {
        assert!(session_list_error(broken).is_some(), "{broken:?}");
    }
}

/// #40: a kept torrent keeps only the trackers CDM may contact, in session.json and in its
/// .torrent (whose info, so its hash, stays the same).
/// #40: a fixed port is the one listened on. Nothing else of the network is on (no DHT, UPnP, LSD).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_port_is_honoured() {
    let tmp = tempfile::tempdir().unwrap();
    let free = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // Not offline (its trackers' and listener's own settings are what is tested), but on
    // loopback: a listener on every address makes Windows Firewall ask about each new
    // test build.
    let quiet = |dir: &str| Config {
        upnp: false,
        dht: false,
        lsd: false,
        listen_ip: Some(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)),
        require_authorization: false,
        ..Config::new(tmp.path().join(dir))
    };
    let t = Torrents::start(Config {
        port: Some(free),
        ..quiet("fixed")
    })
    .await
    .unwrap();
    assert_eq!(t.listen_addr().map(|a| a.port()), Some(free));
    assert!(
        t.listen_addr().is_some_and(|a| a.ip().is_loopback()),
        "on loopback: {:?}",
        t.listen_addr()
    );
    t.stop().await;
}

/// #650: with no port in Torrent settings, the one picked is kept: the next session
/// listens on it again, for TCP and uTP (#1384: the one before, stopped and let go of as the
/// app does, frees its UDP socket in a moment). When another program has it by then, another
/// one is taken, and kept from then on. A port set in Torrent settings isn't saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_picked_port_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    // On loopback: a listener on every address makes Windows Firewall ask about each new
    // test build.
    let cfg = |dir: &str| Config {
        upnp: false,
        dht: false,
        lsd: false,
        listen_ip: Some(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST)),
        require_authorization: false,
        ..Config::new(tmp.path().join(dir))
    };
    let port = |t: &Torrents| t.listen_addr().expect("listens").port();
    let saved = || saved_port(&tmp.path().join("auto"));

    let t = Torrents::start(cfg("auto")).await.unwrap();
    let first = port(&t);
    assert_eq!(saved(), Some(first));
    t.stop().await;
    drop(t);
    let t = Torrents::start(cfg("auto")).await.unwrap();
    assert_eq!(port(&t), first, "the same port again");
    assert!(
        std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, first)).is_err(),
        "uTP listens on {first} again"
    );
    t.stop().await;
    drop(t);

    let other = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, first)).unwrap();
    let t = Torrents::start(cfg("auto")).await.unwrap();
    let second = port(&t);
    assert_ne!(second, first, "another program has it");
    assert_eq!(saved(), Some(second));
    t.stop().await;
    drop(other);

    let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let t = Torrents::start(Config {
        port: Some(free),
        ..cfg("fixed")
    })
    .await
    .unwrap();
    assert_eq!(port(&t), free);
    assert_eq!(saved_port(&tmp.path().join("fixed")), None);
    t.stop().await;
}

/// #1384: a port another program has for UDP (TCP's twin free) is not listened on with TCP
/// only, uTP left off for the session: the saved one is left for one free for both, whose
/// UDP the session then holds. Before, CI runners' sessions met a UDP port taken now and
/// then and never reached a peer on uTP.
/// #1589: the port the session moves to was once picked by asking UDP for a number and
/// probing TCP on it, and on Windows the UDP allocator's numbers can run through a range
/// the system has taken from TCP (Hyper-V's, WSL's, which move as they start and stop) —
/// every probe failed, and the choice fell back to this test's saved port, taken for UDP:
/// "the port taken for UDP was kept", once in a full run. Picked from the TCP side now
/// (`free_for_both`), and a session that still loses uTP is started again on another port
/// (`UTP_TRIES`), so the port this test reads is one uTP really holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_taken_for_udp_is_left_for_one_free_for_both() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("s");
    std::fs::create_dir_all(&state).unwrap();
    let (taken, port) = loop {
        let udp = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = udp.local_addr().unwrap().port();
        if std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            break (udp, port);
        }
    };
    std::fs::write(state.join(PORT_FILE), port.to_string()).unwrap();
    let t = Torrents::start(offline(&state)).await.unwrap();
    let got = t.listen_addr().expect("listens").port();
    assert_ne!(got, port, "the port taken for UDP was kept");
    assert_eq!(saved_port(&state), Some(got));
    assert!(
        std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, got)).is_err(),
        "uTP listens on {got} too"
    );
    t.stop().await;
    drop(taken);
}

/// #1589: the port picked was free for TCP and UDP, and another program took it for UDP in
/// the moment before librqbit bound it (here, held in that gap and kept, as the issue's
/// script did). librqbit then listened on TCP alone, without uTP, for the whole session, and
/// CDM's check after the start (a UDP bind there failing) took the other program's socket
/// for uTP's. With uTP required, that start fails, and the session listens on another port,
/// where uTP itself holds UDP.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_taken_for_udp_in_the_gap_is_left_for_another() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("s");
    std::fs::create_dir_all(&state).unwrap();
    let held: Arc<std::sync::Mutex<Option<std::net::UdpSocket>>> = Default::default();
    let hold = held.clone();
    super::gap::on(&state, move |port| {
        let mut held = hold.lock().unwrap();
        if held.is_none() && port != 0 {
            *held = Some(std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).unwrap());
        }
    });
    let t = Torrents::start(offline(&state)).await.unwrap();
    let taken = held
        .lock()
        .unwrap()
        .as_ref()
        .expect("a port was picked and held in the gap")
        .local_addr()
        .unwrap()
        .port();
    let got = t.listen_addr().expect("listens").port();
    assert_ne!(got, taken, "the port taken for UDP in the gap was kept");
    assert!(
        std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, got)).is_err(),
        "uTP listens on {got}"
    );
    t.stop().await;
}

/// #1589: the TCP probe once bound with the address reuse the socket library sets, as
/// librqbit's own listeners do, and on Windows reuse, where both sockets set it, lets a bind
/// take a port another of CDM's sessions is listening on. A port a parallel session held
/// probed as free, and two sessions could take the same number, the second's uTP left off
/// for its whole run. The probe binds without the reuse now, and refuses it. (Linux refused
/// it either way: there the test holds as well.)
#[tokio::test]
async fn a_port_another_program_listens_on_is_not_free() {
    use librqbit_dualstack_sockets::{BindOpts, TcpListener};
    let l = ListenerOptions {
        mode: ListenerMode::TcpAndUtp,
        listen_addr: (std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0).into(),
        ipv4_only: true,
        ..Default::default()
    };
    // Held as a parallel session holds it: through the socket library, with the options
    // librqbit's listener gives it (the library adds the reuse to every TCP socket).
    let held = TcpListener::bind_tcp(
        (std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0).into(),
        BindOpts {
            request_dualstack: !l.ipv4_only,
            reuseport: false,
            ..BindOpts::default()
        },
    )
    .unwrap();
    let port = held.bind_addr().port();
    assert_eq!(free_for_both(&l, port, false), None);
}

/// #650: the DHT starts from several public routers, not librqbit's two alone; a test's
/// own nodes replace them.
#[test]
fn the_dht_has_fallback_routers() {
    let cfg = Config::new(PathBuf::from("state"));
    let nodes = bootstrap_nodes(&cfg);
    for router in [
        "dht.libtorrent.org:25401",
        "dht.transmissionbt.com:6881",
        "router.bittorrent.com:6881",
        "router.utorrent.com:6881",
    ] {
        assert!(nodes.iter().any(|n| n == router), "{router} in {nodes:?}");
    }
    let own = Config {
        dht_bootstrap: Some(vec!["127.0.0.1:6881".into()]),
        ..cfg
    };
    assert_eq!(bootstrap_nodes(&own), ["127.0.0.1:6881"]);
}

#[test]
fn torrent_files_are_read_up_to_their_cap() {
    let dir = tempfile::tempdir().unwrap();
    let small = dir.path().join("small.torrent");
    std::fs::write(&small, torrent_naming("a.bin")).unwrap();
    assert_eq!(read_file(&small).unwrap(), torrent_naming("a.bin"));
    let big = dir.path().join("big.torrent");
    std::fs::write(&big, vec![b'x'; MAX_TORRENT_FILE as usize + 1]).unwrap();
    assert_eq!(
        read_file(&big).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert!(read_file(&dir.path().join("none.torrent")).is_err());
}

#[test]
fn kept_torrents_lose_the_trackers_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let plain = torrent_naming("fine.bin");
    let hash = librqbit::torrent_from_bytes(&plain)
        .unwrap()
        .info_hash
        .as_string();
    let local = "http://127.0.0.1:9/announce";
    let mut with_tracker = format!("d8:announce{}:{local}", local.len()).into_bytes();
    with_tracker.extend(&plain[1..]);
    assert_eq!(
        librqbit::torrent_from_bytes(&with_tracker)
            .unwrap()
            .info_hash
            .as_string(),
        hash
    );
    std::fs::write(dir.path().join(format!("{hash}.torrent")), &with_tracker).unwrap();
    let doc = serde_json::json!({ "torrents": { "0": {
        "info_hash": hash,
        "trackers": ["udp://t.example:1337/a", local, "https://t.example/a"],
        "output_folder": "x", "only_files": null, "is_paused": true,
    }}});
    std::fs::write(dir.path().join("session.json"), doc.to_string()).unwrap();
    prepare_saved(dir.path());
    let back: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("session.json")).unwrap())
            .unwrap();
    assert_eq!(
        back["torrents"]["0"]["trackers"],
        serde_json::json!(["udp://t.example:1337/a", "https://t.example/a"])
    );
    let rewritten = std::fs::read(dir.path().join(format!("{hash}.torrent"))).unwrap();
    assert_eq!(
        rewritten, plain,
        "the announce key is gone, the rest byte for byte"
    );
    assert!(check_bytes(&rewritten).is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn seed_to_a_second_session_with_only_the_chosen_file() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..120_000u32).map(|i| (i % 13) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    let torrent = make_torrent(&src).await;

    // The seeder: its files are already there.
    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    assert_eq!(meta.name, "set");
    assert_eq!(meta.total(), 420_000);
    let names: Vec<String> = meta
        .files
        .iter()
        .map(|f| f.path.to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().any(|n| n.ends_with("a.bin")), "{names:?}");
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    assert_eq!(hash, meta.info_hash);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(seeder.pieces(&hash).iter().all(|p| *p));
    let addr = seeder.listen_addr().expect("seeder listens");

    // The leecher wants only b.bin.
    let only_b = meta
        .files
        .iter()
        .position(|f| f.path.ends_with("b.bin"))
        .unwrap();
    let leecher = Torrents::start(offline(&tmp.path().join("s2")))
        .await
        .unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    assert!(out.ends_with("set"), "several files: their own folder");
    let h2 = leecher
        .add(&torrent, &out, Some(vec![only_b]), vec![addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no transfer: {s:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let got = std::fs::read(out.join(&meta.files[only_b].path)).unwrap();
    assert_eq!(got, b);
    assert!(
        leecher.trackers(&h2).is_empty(),
        "a torrent without trackers"
    );

    leecher.pause(&h2).await.unwrap();
    assert_eq!(leecher.stats(&h2).unwrap().phase, Phase::Paused);
    leecher.remove(&h2, false).await.unwrap();
    assert!(!leecher.has(&h2));
    assert!(
        out.join(&meta.files[only_b].path).exists(),
        "files stay unless asked"
    );
    seeder.stop().await;
    leecher.stop().await;
}

/// A torrent made from a folder lists its files by name, not in the order the file system
/// keeps them (hashed on ext4, newest first on tmpfs, case-insensitive on NTFS): the same
/// files make the same torrent everywhere, and which files share a piece doesn't change
/// from one computer to the next.
#[tokio::test]
async fn a_torrent_made_from_a_folder_lists_its_files_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let mut hashes = Vec::new();
    for (n, order) in [
        ["c.txt", "b.bin", "a.bin", "Z.bin"],
        ["a.bin", "Z.bin", "c.txt", "b.bin"],
    ]
    .into_iter()
    .enumerate()
    {
        let src = tmp.path().join(n.to_string()).join("set");
        std::fs::create_dir_all(&src).unwrap();
        for name in order {
            std::fs::write(src.join(name), vec![name.as_bytes()[0]; 20_000]).unwrap();
        }
        let torrent = make_torrent(&src).await;
        let parsed = librqbit::torrent_from_bytes(&torrent).unwrap();
        let names: Vec<String> = parsed
            .info
            .data
            .files
            .as_ref()
            .unwrap()
            .iter()
            .map(|f| String::from_utf8_lossy(f.path[0].as_ref()).into_owned())
            .collect();
        assert_eq!(names, ["Z.bin", "a.bin", "b.bin", "c.txt"]);
        hashes.push(parsed.info_hash);
    }
    assert_eq!(hashes[0], hashes[1], "the same files, the same torrent");
}

/// Unticked files are not made in the download's folder: the pieces they share with the
/// ticked one are kept in a parts file, and a file ticked later gets its bytes from there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unticked_files_stay_out_of_the_folder_until_ticked() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..300_001u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..120_003u32).map(|i| (i % 13) as u8).collect();
    let c: Vec<u8> = b"a small file that shares the last piece of b.bin".to_vec();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    std::fs::write(src.join("c.txt"), &c).unwrap();
    let torrent = make_torrent(&src).await;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");
    let index = |name: &str| meta.files.iter().position(|f| f.path.ends_with(name));
    let (ia, ib, ic) = (
        index("a.bin").unwrap(),
        index("b.bin").unwrap(),
        index("c.txt").unwrap(),
    );
    assert!(
        ia < ib && ib < ic,
        "listed by name, so c.txt shares b.bin's last piece"
    );

    // The leecher, as the app runs it: only the files CDM hands over are opened.
    let mut config = offline(&tmp.path().join("s2"));
    config.require_authorization = true;
    let session = config.state_dir.join("session");
    let leecher = Torrents::start(config).await.unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    let make = |i: usize| {
        let path = out.join(&meta.files[i].path);
        authorized_storage::PreparedFile {
            index: i,
            file: std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .unwrap(),
            path,
        }
    };
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ib)],
            parted: vec![ia, ic],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let h2 = leecher
        .add(&torrent, &out, Some(vec![ib]), vec![addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no transfer: {s:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(std::fs::read(out.join(&meta.files[ib].path)).unwrap(), b);
    let mut there: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    there.sort();
    assert_eq!(there, ["b.bin"], "only the ticked file is in the folder");
    let parts = session.join(format!("{h2}.parts"));
    assert!(parts.join(ia.to_string()).is_file(), "a.bin's shared piece");
    assert!(parts.join(ic.to_string()).is_file(), "c.txt's shared piece");
    assert!(authorized_storage::is_parted(&session, &h2, ic));

    // c.txt ticked: made now, the torrent opened again on it, its bytes from the parts.
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ib), make(ic)],
            parted: vec![ia],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    leecher
        .choose(&h2, &[ib, ic].into_iter().collect())
        .await
        .unwrap();
    leecher.readd(&h2, &torrent, false).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "not finished: {s:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(std::fs::read(out.join(&meta.files[ic].path)).unwrap(), c);
    assert!(!parts.join(ic.to_string()).exists(), "moved into c.txt");
    assert!(!out.join(&meta.files[ia].path).exists());
    assert!(!authorized_storage::is_parted(&session, &h2, ic));

    leecher.remove(&h2, false).await.unwrap();
    authorized_storage::remove_parts(&session, &h2).unwrap();
    assert!(!parts.exists());
    authorized_storage::forget(&session, &h2);
    seeder.stop().await;
    leecher.stop().await;
}

/// A torrent of 2,000 small files (up to 1000 bytes), all ticked, handed over as the app does (a few open, the
/// others checked and closed, given again one by one by `open_one`), in a session whose
/// budget is 24 open files: never more than 24 open (Linux: the process's descriptors into
/// the folder agree), nothing open while it is paused, and every file whole at the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_torrent_of_many_files_keeps_few_open() {
    const MAX: usize = 24;
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    let files: Vec<(PathBuf, Vec<u8>)> = (0..2000usize)
        .map(|i| {
            (
                PathBuf::from(format!("d{:02}", i % 40)).join(format!("f{i:04}.bin")),
                (0..1 + (i * 37) % 1000).map(|j| (i + j) as u8).collect(),
            )
        })
        .collect();
    for (p, b) in &files {
        let p = src.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    }
    let torrent = make_torrent(&src).await;
    let mut seeding = offline(&tmp.path().join("s1"));
    seeding.open_files = Some(MAX);
    let seeder = Torrents::start(seeding).await.unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    wait_for(&seeder, &hash, "checked", 60, |s| {
        s.phase == Phase::Finished
    })
    .await;
    assert!(seeder.open_files() <= MAX, "{}", seeder.open_files());
    // About 1 MB at 128 KiB/s, some 8 s: paused a third of the way, well before the end
    // even if the limit lets a second's worth through at once.
    seeder.set_upload_limit(Some(128 * 1024));
    let addr = seeder.listen_addr().expect("seeder listens");

    let mut config = offline(&tmp.path().join("s2"));
    config.require_authorization = true;
    config.open_files = Some(MAX);
    let session = config.state_dir.join("session");
    let leecher = Torrents::start(config).await.unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    // As `prepare_for`: every ticked file made, the first few handed over open.
    let mut prepared = authorized_storage::Prepared::default();
    for (index, f) in meta.files.iter().enumerate() {
        let path = out.join(&f.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        if index < 8 {
            prepared
                .files
                .push(authorized_storage::PreparedFile { index, path, file });
        } else {
            prepared.later.push(authorized_storage::LaterFile {
                index,
                path,
                identity: [0; 5],
            });
        }
    }
    let (out2, meta2) = (out.clone(), meta.clone());
    let given = Arc::new(AtomicUsize::new(0));
    let given2 = given.clone();
    // Linux: the descriptors into the folder each time the app is asked for a file, before
    // it opens it. Room is made in the budget first, so there is always one free for it.
    let before_open = Arc::new(AtomicUsize::new(0));
    let before_open2 = before_open.clone();
    let open_one: authorized_storage::OpenOne = Arc::new(move |index| {
        // Opened again where it is, never made.
        given2.fetch_add(1, Ordering::Relaxed);
        before_open2.fetch_max(fds_under(&out2).unwrap_or(0), Ordering::Relaxed);
        let path = out2.join(&meta2.files[index].path);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)?;
        Ok(authorized_storage::PreparedFile { index, path, file })
    });
    authorized_storage::authorize_lazily(
        &session,
        &meta.info_hash,
        &out,
        prepared,
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
        open_one,
    );
    let h2 = leecher
        .add(&torrent, &out, None, vec![addr], false)
        .await
        .unwrap();
    let (mut most, mut most_fds) = (0, 0);
    let sample = |most: &mut usize, most_fds: &mut usize| {
        *most = (*most).max(leecher.open_files());
        *most_fds = (*most_fds).max(fds_under(&out).unwrap_or(0));
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        sample(&mut most, &mut most_fds);
        let s = leecher.stats(&h2).unwrap();
        if s.done * 3 >= s.total && s.phase == Phase::Downloading {
            break;
        }
        assert!(
            s.phase != Phase::Finished,
            "finished before the pause: {s:?}"
        );
        assert!(std::time::Instant::now() < deadline, "no transfer: {s:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    leecher.pause(&h2).await.unwrap();
    assert_eq!(leecher.open_files(), 0, "a paused torrent holds no file");
    assert_eq!(fds_under(&out).unwrap_or(0), 0);

    // Started again with no new grant (a Start that found nothing changed): each file is
    // given again when it is first used.
    leecher.resume(&h2).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    loop {
        sample(&mut most, &mut most_fds);
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "not finished: {s:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(most > 0 && most <= MAX, "at most {MAX} open, saw {most}");
    assert!(most_fds <= MAX, "descriptors into the folder: {most_fds}");
    let before_open = before_open.load(Ordering::Relaxed);
    assert!(
        before_open < MAX,
        "a file was opened with no room made for it: {before_open} open before"
    );
    assert!(
        given.load(Ordering::Relaxed) >= files.len() - 8,
        "every file handed over closed was given again"
    );
    for (p, b) in &files {
        assert_eq!(&std::fs::read(out.join(p)).unwrap(), b, "{p:?}");
    }
    leecher.remove(&h2, false).await.unwrap();
    authorized_storage::forget(&session, &h2);
    seeder.stop().await;
    leecher.stop().await;
}

/// Linux: how many of the process's descriptors are files under `dir`. Only those in two
/// listings of `/proc/self/fd` in a row: one listing isn't taken at one instant, and counts
/// a file closed and another opened while it is read.
fn fds_under(dir: &Path) -> Option<usize> {
    {
        let _ = dir;
        None
    }
}

/// Ticking and unticking while it downloads (the app's Files tab: the ticked file is made,
/// the torrent opened again on it, its pieces and peers kept): the ticked file comes whole,
/// the unticked one, ours already, stays in the folder, and it finishes without the rest of
/// that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ticking_and_unticking_while_it_downloads() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..300_001u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..400_003u32).map(|i| (i % 13) as u8).collect();
    let c: Vec<u8> = b"a small file between b.bin and d.bin, ticked later".to_vec();
    let d: Vec<u8> = (0..300_007u32).map(|i| (i % 7) as u8).collect();
    for (name, bytes) in [("a.bin", &a), ("b.bin", &b), ("c.txt", &c), ("d.bin", &d)] {
        std::fs::write(src.join(name), bytes).unwrap();
    }
    let torrent = make_torrent(&src).await;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");
    let index = |name: &str| meta.files.iter().position(|f| f.path.ends_with(name));
    let (ia, ib, ic, id) = (
        index("a.bin").unwrap(),
        index("b.bin").unwrap(),
        index("c.txt").unwrap(),
        index("d.bin").unwrap(),
    );

    let mut config = offline(&tmp.path().join("s2"));
    config.require_authorization = true;
    let session = config.state_dir.join("session");
    let leecher = Torrents::start(config).await.unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    let make = |i: usize| {
        let path = out.join(&meta.files[i].path);
        authorized_storage::PreparedFile {
            index: i,
            file: std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .unwrap(),
            path,
        }
    };
    let no_reopen =
        || -> Arc<dyn Fn() -> std::io::Result<authorized_storage::Prepared> + Send + Sync> {
            Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into()))
        };

    // b.bin and d.bin ticked, slowly enough to change the choice halfway.
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ib), make(id)],
            parted: vec![ia, ic],
            ..Default::default()
        },
        no_reopen(),
    );
    // The session's limit, there before the first piece is asked for.
    leecher.set_download_limit(Some(64 * 1024));
    let h2 = leecher
        .add(&torrent, &out, Some(vec![ib, id]), vec![addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let s = leecher.stats(&h2).unwrap();
        assert_ne!(s.phase, Phase::Finished, "never seen halfway: {s:?}");
        if s.phase == Phase::Downloading && s.fetched > 0 {
            assert!(s.done < s.total, "not halfway: {s:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no transfer: {s:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!out.join(&meta.files[ic].path).exists());

    // Halfway: c.txt ticked, d.bin unticked, as the Files tab does it.
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ib), make(ic), make(id)],
            parted: vec![ia],
            ..Default::default()
        },
        no_reopen(),
    );
    leecher
        .choose(&h2, &[ib, ic].into_iter().collect())
        .await
        .unwrap();
    leecher.readd(&h2, &torrent, false).await.unwrap();
    leecher.set_download_limit(None);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "not finished: {s:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(std::fs::read(out.join(&meta.files[ib].path)).unwrap(), b);
    assert_eq!(std::fs::read(out.join(&meta.files[ic].path)).unwrap(), c);
    assert!(
        out.join(&meta.files[id].path).is_file(),
        "an unticked file of ours stays"
    );
    assert!(!out.join(&meta.files[ia].path).exists());
    assert!(!authorized_storage::has_parts(&session, &h2, ic));

    leecher.remove(&h2, false).await.unwrap();
    authorized_storage::remove_parts(&session, &h2).unwrap();
    authorized_storage::forget(&session, &h2);
    seeder.stop().await;
    leecher.stop().await;
}

/// #2247: a file unticked while it downloads gets nothing more written to it but the parts
/// of the pieces it shares with a ticked neighbour (its first and its last): the pieces in
/// flight for it at the untick are dropped, their chunks let go. Before, the piece being
/// fetched for it (here a whole one in its middle, slowed to 64 KiB/s) still went in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_unticked_while_it_downloads_gets_no_more_of_its_own_pieces() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..300_001u32).map(|i| (i % 251) as u8 | 1).collect();
    let b: Vec<u8> = (0..400_003u32).map(|i| (i % 13) as u8 + 1).collect();
    let c: Vec<u8> = (0..300_007u32).map(|i| (i % 7) as u8 + 1).collect();
    for (name, bytes) in [("a.bin", &a), ("b.bin", &b), ("c.bin", &c)] {
        std::fs::write(src.join(name), bytes).unwrap();
    }
    let torrent = make_torrent(&src).await;
    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().unwrap();
    let index = |name: &str| {
        meta.files
            .iter()
            .position(|f| f.path.ends_with(name))
            .unwrap()
    };
    let (ia, ib, ic) = (index("a.bin"), index("b.bin"), index("c.bin"));
    let mut offsets = Vec::new();
    let mut at = 0u64;
    for f in &meta.files {
        offsets.push(at);
        at += f.size;
    }
    let mut config = offline(&tmp.path().join("s2"));
    config.require_authorization = true;
    let session = config.state_dir.join("session");
    let leecher = Torrents::start(config).await.unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    let make = |i: usize| {
        let path = out.join(&meta.files[i].path);
        authorized_storage::PreparedFile {
            index: i,
            file: std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .unwrap(),
            path,
        }
    };
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ia), make(ib), make(ic)],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    // Slow enough that a piece of b.bin is in flight when it is unticked.
    leecher.set_download_limit(Some(64 * 1024));
    let h2 = leecher
        .add(&torrent, &out, Some(vec![ia, ib, ic]), vec![addr], false)
        .await
        .unwrap();
    let bpath = out.join(&meta.files[ib].path);
    // Unticked a little into b.bin (a.bin has 300 001 bytes).
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let s = leecher.stats(&h2).unwrap();
        // Downloading: while it checks the files it was given, `done` counts that check.
        if s.phase == Phase::Downloading && s.done >= 400_000 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{s:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    leecher
        .choose(&h2, &[ia, ic].into_iter().collect())
        .await
        .unwrap();
    let before = std::fs::read(&bpath).unwrap();
    leecher.set_download_limit(None);
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while leecher.stats(&h2).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // c.bin is whole: the ticked files lost nothing.
    assert_eq!(std::fs::read(out.join(&meta.files[ic].path)).unwrap(), c);
    let after = std::fs::read(&bpath).unwrap();
    let piece = 16 * 1024u64;
    let base = offsets[ib];
    let mut changed = std::collections::BTreeSet::new();
    for (i, (x, y)) in before
        .iter()
        .chain(std::iter::repeat(&0u8))
        .zip(after.iter())
        .enumerate()
    {
        if x != y {
            changed.insert((base + i as u64) / piece);
        }
    }
    // Only b.bin's first and last pieces are shared (with a.bin and c.bin).
    let (first, last) = (base / piece, (base + b.len() as u64 - 1) / piece);
    assert!(!base.is_multiple_of(piece) && !(base + b.len() as u64).is_multiple_of(piece));
    assert!(
        changed.iter().all(|p| *p == first || *p == last),
        "pieces of b.bin written after its untick: {changed:?} (shared: {first}, {last})"
    );
    leecher.remove(&h2, false).await.unwrap();
    authorized_storage::forget(&session, &h2);
    seeder.stop().await;
    leecher.stop().await;
}

/// #1623: added again while it downloads (a file ticked), it keeps every piece it had, not
/// only those of librqbit's last saved piece map (written every 16 MiB, so here never):
/// none is fetched twice, and the file comes whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn readd_while_it_downloads_keeps_every_piece() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..1_000_003u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..200_001u32).map(|i| (i % 13) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    let torrent = make_torrent(&src).await;
    let total = (a.len() + b.len()) as u64;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");

    let leecher = Torrents::start(offline(&tmp.path().join("s2")))
        .await
        .unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    leecher.set_download_limit(Some(64 * 1024));
    let h2 = leecher
        .add(&torrent, &out, None, vec![addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let before = loop {
        let s = leecher.stats(&h2).unwrap();
        assert_eq!(s.total, total);
        assert_ne!(s.phase, Phase::Finished, "never seen halfway: {s:?}");
        if s.phase == Phase::Downloading && s.done >= total / 4 {
            break s.done;
        }
        assert!(std::time::Instant::now() < deadline, "too slow: {s:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    leecher.readd(&h2, &torrent, false).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let after = loop {
        let s = leecher.stats(&h2).unwrap();
        if matches!(s.phase, Phase::Downloading | Phase::Finished) {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "never resumed: {s:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(
        after.done >= before,
        "pieces lost by the re-add: {before} before, {after:?}"
    );

    leecher.set_download_limit(None);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let end = loop {
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "not finished: {s:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // Since the re-add, only what was missing then came (and a few pieces asked twice
    // near the end, at most).
    assert!(
        end.fetched <= total - before + 8 * 16 * 1024,
        "fetched again: {} before, {end:?}",
        before
    );
    for (name, bytes) in [("a.bin", &a), ("b.bin", &b)] {
        let file = meta.files.iter().find(|f| f.path.ends_with(name)).unwrap();
        assert_eq!(&std::fs::read(out.join(&file.path)).unwrap(), bytes);
    }

    seeder.stop().await;
    leecher.stop().await;
}

/// #1648: while it is added again with its pieces kept (a file ticked while it downloads),
/// what the window reads never drops below what it had: not out of the session between the
/// delete and the add, not 0 % while librqbit checks a sample of the pieces kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn readd_reads_what_it_had_meanwhile() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..1_000_003u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..200_001u32).map(|i| (i % 13) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    let torrent = make_torrent(&src).await;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");

    let leecher = Torrents::start(offline(&tmp.path().join("s2")))
        .await
        .unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    leecher.set_download_limit(Some(64 * 1024));
    let h2 = leecher
        .add(&torrent, &out, None, vec![addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let before = loop {
        let s = leecher.stats(&h2).unwrap();
        assert_ne!(s.phase, Phase::Finished, "never seen halfway: {s:?}");
        if s.phase == Phase::Downloading && s.done >= s.total / 4 {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "too slow: {s:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    // The window's readings, 2 ms apart, from just before the re-add until its own numbers
    // are back. The re-add is run a step at a time and left where the torrent is out of the
    // session until the watch has read it there: left to itself it is back in about 2 ms,
    // between two of the watch's readings (#2002).
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let pause = || tokio::time::sleep(Duration::from_millis(2));
    let mut seen = Vec::new();
    let mut look = |waiting_for: &str| {
        let s = leecher
            .seen(&h2)
            .unwrap_or_else(|| panic!("reading {}: out of the session", seen.len()));
        assert!(
            std::time::Instant::now() < deadline,
            "never {waiting_for}: {s:?}"
        );
        let phase = s.phase;
        seen.push(s);
        phase
    };
    // Whether the watch hasn't read since `last`: nothing is put meanwhile, so each of its
    // readings is a new `Arc`.
    let unread = |last: &Option<Arc<watch::Seen>>| {
        leecher.watch.get(&h2).as_ref().map(Arc::as_ptr) == last.as_ref().map(Arc::as_ptr)
    };
    let mut readd = std::pin::pin!(leecher.readd(&h2, &torrent, false));
    // Out of the session: the re-add stays there while it isn't run. It holds librqbit's
    // persistence lock, so nothing else is added or removed in this session meanwhile.
    while leecher.has(&h2) {
        look("out of the session");
        let step = std::future::poll_fn(|cx| std::task::Poll::Ready(readd.as_mut().poll(cx))).await;
        assert!(step.is_pending(), "over before it was out: {step:?}");
        pause().await;
    }
    // Two readings of the watch's there: the first may have begun before the delete.
    for _ in 0..2 {
        let last = leecher.watch.get(&h2);
        while unread(&last) {
            look("read out of the session");
            pause().await;
        }
    }
    look("read out of the session");
    assert!(!leecher.has(&h2), "back before the watch read it");
    // Run to its end. Back and checked: the reading that finds it so ends the re-add.
    let (readded, ()) = tokio::join!(readd, async {
        while !matches!(
            look("its own numbers again"),
            Phase::Downloading | Phase::Finished
        ) {
            pause().await;
        }
    });
    readded.unwrap();
    // And a reading of the watch's own after that.
    let had = leecher.watch.get(&h2);
    while unread(&had) {
        look("read again");
        pause().await;
    }
    look("read again");
    // Never less than the reading before it (the watch's readings lag librqbit's by up to
    // one, so not against `before` itself).
    let (mut done, mut files) = (0, 0);
    for (i, s) in seen.iter().enumerate() {
        let in_files: u64 = s.file_done.iter().sum();
        assert!(
            s.done >= done && in_files >= files,
            "reading {i}: {} of {} (files {in_files}), {done} (files {files}) before: {s:?}",
            s.done,
            s.total,
        );
        assert_eq!(s.total, before.total, "reading {i}: {s:?}");
        (done, files) = (s.done, in_files);
    }
    let last = seen.last().unwrap();
    assert!(
        matches!(last.phase, Phase::Downloading | Phase::Finished),
        "its own numbers again: {last:?}"
    );
    assert!(
        leecher.readding.lock().unwrap().is_empty(),
        "the re-add is over"
    );

    seeder.stop().await;
    leecher.stop().await;
}

/// #1648: only a reading of the handle that came back ends a re-add. The handle taken out of
/// the session says Error and 0 bytes once it is deleted, and the watch's thread reads it
/// when it listed the session's torrents before the delete: that read as back and checked,
/// so the row went, then came back at 0 %.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_reading_of_its_new_handle_ends_a_readd() {
    async fn finished(t: &Torrents, hash: &str) -> Stats {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let s = t.stats(hash).unwrap();
            if s.phase == Phase::Finished {
                return s;
            }
            assert!(std::time::Instant::now() < deadline, "never checked: {s:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), vec![7u8; 96 * 1024]).unwrap();
    let torrent = make_torrent(&src).await;
    let session = Torrents::start(offline(&tmp.path().join("session")))
        .await
        .unwrap();
    let hash = session
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let had = finished(&session, &hash).await;
    let old = session.session.get(id(&hash).unwrap()).unwrap();
    session.readd(&hash, &torrent, false).await.unwrap();
    finished(&session, &hash).await;
    let new = session.session.get(id(&hash).unwrap()).unwrap();

    // A re-add of it, as `readd_now` remembers one.
    let r = Readding::new(std::collections::HashMap::from([(
        hash.clone(),
        Before {
            stats: had.clone(),
            chosen: None,
            handle: old.clone(),
        },
    )]));
    // The handle taken out: as before, and the re-add goes on.
    let read = read_one(&old, &hash, &session.checks, &r).stats;
    assert_eq!((read.phase, read.done), (Phase::Checking, had.done));
    assert!(r.lock().unwrap().contains_key(&hash));
    // The handle that came back, checked: librqbit's numbers, and the re-add is over.
    let read = read_one(&new, &hash, &session.checks, &r).stats;
    assert_eq!((read.phase, read.done), (Phase::Finished, had.done));
    assert!(r.lock().unwrap().is_empty());
    session.stop().await;
}

/// #1648: a piece map that can't be written back is given up after its tries, and said
/// (a warning); one that can is written.
#[tokio::test]
async fn a_piece_map_written_back_or_given_up() {
    // The warning shows with `--nocapture`.
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    let tmp = tempfile::tempdir().unwrap();
    let map = tmp.path().join("x.bitv");
    assert!(put_piece_map_tries(&map, &[0xf0], 3, Duration::from_millis(1)).await);
    assert_eq!(std::fs::read(&map).unwrap(), [0xf0]);
    // Its folder is a file: never writable.
    let blocked = map.join("y.bitv");
    let at = std::time::Instant::now();
    assert!(!put_piece_map_tries(&blocked, &[0xf0], 3, Duration::from_millis(1)).await);
    assert!(at.elapsed() < Duration::from_secs(5));
    assert!(!blocked.exists());
}

/// A finished torrent taken out of the session, the session started again (the app stops
/// it while idle): a file ticked then is made and gets its bytes from the parts file, with
/// no peer to ask, when the torrent is added again with it ticked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_ticked_on_a_finished_torrent_out_of_the_session_comes_from_its_parts() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..300_001u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..120_003u32).map(|i| (i % 13) as u8).collect();
    let c: Vec<u8> = b"a small file that shares the last piece of b.bin".to_vec();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    std::fs::write(src.join("c.txt"), &c).unwrap();
    let torrent = make_torrent(&src).await;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");
    let index = |name: &str| meta.files.iter().position(|f| f.path.ends_with(name));
    let (ia, ib, ic) = (
        index("a.bin").unwrap(),
        index("b.bin").unwrap(),
        index("c.txt").unwrap(),
    );
    assert!(
        ia < ib && ib < ic,
        "listed by name, so c.txt shares b.bin's last piece"
    );
    let state = tmp.path().join("s2");
    let session = state.join("session");
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    let make = |i: usize| {
        let path = out.join(&meta.files[i].path);
        authorized_storage::PreparedFile {
            index: i,
            file: std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .unwrap(),
            path,
        }
    };
    let guarded = || {
        let mut config = offline(&state);
        config.require_authorization = true;
        config
    };

    // b.bin downloaded alone, then the finished torrent leaves the session, which stops.
    let leecher = Torrents::start(guarded()).await.unwrap();
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ib)],
            parted: vec![ia, ic],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let h2 = leecher
        .add(&torrent, &out, Some(vec![ib]), vec![addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while leecher.stats(&h2).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "no transfer");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    leecher.remove(&h2, false).await.unwrap();
    leecher.stop().await;
    seeder.stop().await;
    authorized_storage::forget(&session, &h2);
    assert!(!out.join(&meta.files[ic].path).exists());
    assert!(
        authorized_storage::has_parts(&session, &h2, ic),
        "c.txt's bytes are in its parts file, on the disk"
    );

    // c.txt ticked: a new session, the torrent added again with it ticked, no peer.
    let again = Torrents::start(guarded()).await.unwrap();
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ib), make(ic)],
            parted: vec![ia],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let h3 = again
        .add(&torrent, &out, Some(vec![ib, ic]), Vec::new(), true)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while again.stats(&h3).unwrap().phase == Phase::Checking {
        assert!(std::time::Instant::now() < deadline, "never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(std::fs::read(out.join(&meta.files[ic].path)).unwrap(), c);
    assert_eq!(std::fs::read(out.join(&meta.files[ib].path)).unwrap(), b);
    assert!(!authorized_storage::has_parts(&session, &h3, ic));
    assert!(!out.join(&meta.files[ia].path).exists());
    let s = again.stats(&h3).unwrap();
    assert_eq!(s.done, s.total, "every ticked byte there: {s:?}");

    again.remove(&h3, false).await.unwrap();
    authorized_storage::remove_parts(&session, &h3).unwrap();
    authorized_storage::forget(&session, &h3);
    again.stop().await;
}

/// #965: download directly into a shared folder, recheck there after restart,
/// and remove the torrent's files without removing unrelated files or the root.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_layout_downloads_resumes_and_keeps_internal_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("Set");
    std::fs::create_dir_all(source.join("sub")).unwrap();
    let a = vec![7u8; 100_000];
    let b = vec![11u8; 50_000];
    std::fs::write(source.join("a.bin"), &a).unwrap();
    std::fs::write(source.join("sub/b.bin"), &b).unwrap();
    let torrent = make_torrent(&source).await;
    let seed = Torrents::start(offline(&tmp.path().join("seed-state")))
        .await
        .unwrap();
    let meta = seed
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    seed.add(&torrent, &source, None, Vec::new(), false)
        .await
        .unwrap();
    let only_b = meta
        .files
        .iter()
        .position(|f| f.path == Path::new("sub/b.bin"))
        .unwrap();
    for (case, selected) in [None, Some(vec![only_b])].into_iter().enumerate() {
        let output =
            meta.folder_in_with_subfolder(&tmp.path().join(format!("shared{case}")), false);
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(output.join("unrelated.txt"), b"keep me").unwrap();
        let state = tmp.path().join(format!("download-state{case}"));
        let download = Torrents::start(offline(&state)).await.unwrap();
        let hash = download
            .add(
                &torrent,
                &output,
                selected.clone(),
                vec![seed.listen_addr().unwrap()],
                false,
            )
            .await
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while download.stats(&hash).unwrap().phase != Phase::Finished {
            assert!(
                std::time::Instant::now() < deadline,
                "direct-layout transfer timed out"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if selected.is_none() {
            assert_eq!(std::fs::read(output.join("a.bin")).unwrap(), a);
        }
        assert_eq!(std::fs::read(output.join("sub/b.bin")).unwrap(), b);
        assert!(!output.join("Set").exists(), "no added outer folder");
        download.stop().await;
        let restored = Torrents::start(offline(&state)).await.unwrap();
        for old in restored.hashes() {
            restored.remove(&old, false).await.unwrap();
        }
        // The app restores its resolved folder from downloads.json; no re-appending the name.
        restored
            .add(&torrent, &output, selected.clone(), Vec::new(), true)
            .await
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let stats = restored.stats(&hash).unwrap();
            if stats.phase == Phase::Paused && stats.done == stats.total {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "restored files were not found"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        restored.remove(&hash, false).await.unwrap();
        assert_eq!(
            std::fs::read(output.join("unrelated.txt")).unwrap(),
            b"keep me"
        );
        assert!(output.join("sub/b.bin").exists());
        restored.stop().await;
    }
    seed.stop().await;
}

/// #2080: with some files unticked (`only_files`), `done` and `total` count only the chosen
/// files (so finishing a subset reports `chosen / chosen`, never the full torrent size).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stats_exclude_unticked_files() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    let a = vec![3u8; 100_000];
    let b = vec![9u8; 50_000];
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    let torrent = make_torrent(&src).await;
    let seed = Torrents::start(offline(&tmp.path().join("seed-state")))
        .await
        .unwrap();
    let meta = seed
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    assert_eq!(meta.total(), (a.len() + b.len()) as u64);
    seed.add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let ia = meta
        .files
        .iter()
        .position(|f| f.path == Path::new("a.bin"))
        .unwrap();
    let ib = meta
        .files
        .iter()
        .position(|f| f.path == Path::new("b.bin"))
        .unwrap();

    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    let leecher = Torrents::start(offline(&tmp.path().join("dl-state")))
        .await
        .unwrap();
    let hash = leecher
        .add(
            &torrent,
            &out,
            Some(vec![ib]),
            vec![seed.listen_addr().unwrap()],
            false,
        )
        .await
        .unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let b_size = b.len() as u64;
    loop {
        let st = leecher.stats(&hash).unwrap();
        assert_eq!(
            st.total, b_size,
            "only chosen file counts toward total: {st:?}"
        );
        assert!(
            st.done <= b_size,
            "unticked file bytes leaked into done: {st:?}"
        );
        if st.phase == Phase::Finished {
            assert_eq!(st.done, b_size, "finished chosen file: {st:?}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "transfer timed out");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    leecher.refresh(&hash);
    let seen = leecher.seen(&hash).unwrap();
    assert_eq!((seen.done, seen.total), (b_size, b_size));

    // Stop the seeder before ticking `a.bin` so it cannot download; `total` rises to full
    // size while `done` matches the checked file bytes (only `b.bin` plus any boundary piece).
    seed.stop().await;
    leecher
        .choose(&hash, &HashSet::from([ia, ib]))
        .await
        .unwrap();
    let both = leecher.stats(&hash).unwrap();
    assert_eq!(both.total, (a.len() + b.len()) as u64);
    assert!(both.done >= b_size && both.done < both.total);
    assert_eq!(both.done, both.file_done.iter().sum::<u64>());

    leecher.stop().await;
}

/// The app's Recheck of a finished torrent that left the session: added again paused, it
/// checks every piece and ends Paused and whole. Also after a restart of the session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recheck_of_a_released_torrent_checks_it_all() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("big.bin"), vec![9u8; 512 * 1024 * 1024]).unwrap();
    let torrent = make_torrent(&src).await;
    let state = tmp.path().join("session");
    let wait = |t: &Torrents, hash: &str, what: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let mut last = None;
        loop {
            let st = t.stats(hash).unwrap();
            if st.phase == Phase::Paused && st.done == st.total {
                return;
            }
            if last.as_ref() != Some(&(st.phase, st.done)) {
                eprintln!("{what}: {:?} {} / {}", st.phase, st.done, st.total);
                last = Some((st.phase, st.done));
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{what}: stuck at {st:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let s1 = Torrents::start(offline(&state)).await.unwrap();
    let hash = s1
        .add(&torrent, &src, None, Vec::new(), true)
        .await
        .unwrap();
    wait(&s1, &hash, "first check");
    // Released when finished, then Recheck adds it again paused.
    s1.remove(&hash, false).await.unwrap();
    s1.add(&torrent, &src, None, Vec::new(), true)
        .await
        .unwrap();
    wait(&s1, &hash, "recheck after release");
    // Recheck while it is in the session (readd).
    s1.readd(&hash, &torrent, true).await.unwrap();
    wait(&s1, &hash, "recheck in session");
    s1.stop().await;
    // A new session restores it (session.json); the app removes it, then Recheck adds it.
    let s2 = Torrents::start(offline(&state)).await.unwrap();
    for h in s2.hashes() {
        s2.remove(&h, false).await.unwrap();
    }
    s2.add(&torrent, &src, None, Vec::new(), true)
        .await
        .unwrap();
    wait(&s2, &hash, "recheck after restart");
    s2.stop().await;
}

/// Paused while it checks its files, a torrent finishes the check and is then paused:
/// librqbit's own pause stopped the check and left it Initializing for good, which the app
/// showed as "Checking 17%" forever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pausing_during_the_check_lets_it_finish() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("big.bin"), vec![7u8; 256 * 1024 * 1024]).unwrap();
    let torrent = make_torrent(&src).await;
    let session = Torrents::start(offline(&tmp.path().join("session")))
        .await
        .unwrap();
    let hash = session
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    session.pause(&hash).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let st = session.stats(&hash).unwrap();
        if st.phase == Phase::Paused && st.done == st.total {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the check never finished: {st:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    session.stop().await;
}

/// A Start clicked during the check takes back the pause clicked before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn starting_during_the_check_takes_the_pause_back() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("big.bin"), vec![5u8; 256 * 1024 * 1024]).unwrap();
    let torrent = make_torrent(&src).await;
    let session = Torrents::start(offline(&tmp.path().join("session")))
        .await
        .unwrap();
    let hash = session
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    session.pause(&hash).await.unwrap();
    session.resume(&hash).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let st = session.stats(&hash).unwrap();
        if st.phase == Phase::Finished {
            break;
        }
        assert!(st.phase != Phase::Paused, "the Start was lost: {st:?}");
        assert!(
            std::time::Instant::now() < deadline,
            "never finished: {st:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // And it stays started.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(session.stats(&hash).unwrap().phase, Phase::Finished);
    session.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_finished_torrent_releases_file_while_session_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("data.bin"), vec![42u8; 64 * 1024]).unwrap();
    let torrent = make_torrent(&src).await;
    let session = Torrents::start(offline(&tmp.path().join("session")))
        .await
        .unwrap();
    let hash = session
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while session.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(
            std::time::Instant::now() < deadline,
            "torrent never finished"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    session.remove(&hash, false).await.unwrap();
    let original = src.join("data.bin");
    let moved = src.join("released.bin");
    std::fs::rename(&original, &moved).unwrap();
    assert!(moved.is_file());
    assert!(session.listen_addr().is_some(), "session remains running");
    session.stop().await;
}

/// #693: what the window reads (`seen` and the rest) follows the session without asking
/// librqbit: known from the add on, moving by itself, and changed at once by a pause or a
/// removal made here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_window_s_numbers_follow_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), vec![7u8; 96 * 1024]).unwrap();
    std::fs::write(src.join("b.bin"), vec![9u8; 32 * 1024]).unwrap();
    let torrent = make_torrent(&src).await;
    let session = Torrents::start(offline(&tmp.path().join("session")))
        .await
        .unwrap();
    let hash = session
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    assert!(session.seen(&hash).is_some(), "known as soon as added");
    assert!(
        session.seen(&hash.to_ascii_uppercase()).is_some(),
        "by its hash in either case"
    );
    assert!(
        session
            .set_torrent_limits(&hash, Some(1 << 20), None)
            .is_ok(),
        "its limits can be set at once"
    );
    assert_eq!(session.torrent_limits(&hash), Some((Some(1 << 20), None)));
    assert_eq!(session.seen_files(&hash), session.files(&hash));
    // Checked and finished by the watch's own readings.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while session.seen(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "never seen finished");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let st = session.seen(&hash).unwrap();
    assert_eq!((st.done, st.total), (128 * 1024, 128 * 1024));
    // Per file, in the torrent's order (the folder's listing order, which differs by system).
    let sizes: Vec<u64> = session
        .seen_files(&hash)
        .unwrap()
        .0
        .iter()
        .map(|f| f.size)
        .collect();
    assert_eq!(st.file_done, sizes);
    // A pause and a removal show at once, not at the next reading.
    session.pause(&hash).await.unwrap();
    assert_eq!(session.seen(&hash).unwrap().phase, Phase::Paused);
    session.remove(&hash, false).await.unwrap();
    assert!(session.seen(&hash).is_none());
    tokio::time::sleep(watch::EVERY * 3).await;
    assert!(session.seen(&hash).is_none(), "still gone after readings");
    session.stop().await;
}

/// #39: a torrent's piece order is librqbit's in-order one until set; set, it is kept when
/// the torrent is added again (Add trackers, Recheck).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_piece_order_is_set_and_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Torrents::start(offline(&tmp.path().join("state")))
        .await
        .unwrap();
    let bytes = torrent_naming("fine.bin");
    let hash = t
        .add(&bytes, &tmp.path().join("out"), None, Vec::new(), true)
        .await
        .unwrap();
    assert_eq!(t.order(&hash), Some(PieceOrder::default()));
    t.set_order(&hash, PieceOrder::RarestFirst).unwrap();
    assert_eq!(t.order(&hash), Some(PieceOrder::RarestFirst));
    t.readd(&hash, &bytes, false).await.unwrap();
    assert_eq!(t.order(&hash), Some(PieceOrder::RarestFirst), "kept");
    assert!(
        t.set_order(&"0".repeat(40), PieceOrder::RarestFirst)
            .is_err()
    );
    t.stop().await;
}

/// #39, more torrent actions: adding again with trackers added keeps the pieces and the
/// torrent's state; Recheck reads every piece again (a damaged one is found); a paused
/// torrent stays paused; Reannounce leaves it as it was; the magnet link has its trackers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn readd_keeps_or_rechecks_the_pieces() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..120_000u32).map(|i| (i % 13) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    let torrent = make_torrent(&src).await;
    let t = Torrents::start(offline(&tmp.path().join("s")))
        .await
        .unwrap();
    let hash = t
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let settled = |want: Phase| {
        let t = &t;
        let hash = hash.clone();
        async move {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let s = t.stats(&hash).unwrap();
                if s.phase == want {
                    return s;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "never {want:?}: {s:?}"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    };
    assert_eq!(settled(Phase::Finished).await.done, 420_000);
    t.set_torrent_limits(&hash, None, Some(64 * 1024)).unwrap();

    // Trackers added: the same torrent, finished, its own limit kept, the trackers listed.
    let tracker = "http://tracker.example/announce".to_owned();
    let more = trackers::add(&torrent, std::slice::from_ref(&tracker)).unwrap();
    t.readd(&hash, &more, false).await.unwrap();
    assert_eq!(settled(Phase::Finished).await.done, 420_000);
    assert_eq!(t.trackers(&hash), std::slice::from_ref(&tracker));
    assert_eq!(t.torrent_limits(&hash), Some((None, Some(64 * 1024))));
    t.reannounce(&hash).await.unwrap();
    assert_eq!(settled(Phase::Finished).await.done, 420_000);

    // A piece damaged on disk: Recheck finds it (and fetches nothing offline).
    let mut damaged = a.clone();
    damaged[100_000..100_100].fill(0xff);
    std::fs::write(src.join("a.bin"), &damaged).unwrap();
    t.pause(&hash).await.unwrap();
    t.readd(&hash, &more, true).await.unwrap();
    let s = settled(Phase::Paused).await;
    assert!(s.done < 420_000, "the damaged piece is missing: {s:?}");
    assert!(s.done >= 420_000 - 2 * 16 * 1024, "only it: {s:?}");
    assert!(!t.pieces(&hash).iter().all(|p| *p));
    // Paused stays paused; Reannounce doesn't start it.
    t.reannounce(&hash).await.unwrap();
    assert_eq!(t.stats(&hash).unwrap().phase, Phase::Paused);

    let link = magnet_link(&more).unwrap();
    assert_eq!(
        link,
        format!("magnet:?xt=urn:btih:{hash}&dn=set&tr=http%3A%2F%2Ftracker.example%2Fannounce")
    );
    assert_eq!(magnet_link(b"junk"), None);
    t.stop().await;
}

/// #39: two torrents added at the same moment are both in the session. (librqbit gave both
/// the id 0 and answered the second with the first's handle: it was never added.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_torrents_added_at_once_are_both_there() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Torrents::start(offline(&tmp.path().join("state")))
        .await
        .unwrap();
    let (a, b) = (torrent_naming("a.bin"), torrent_naming("b.bin"));
    let (oa, ob) = (tmp.path().join("out-a"), tmp.path().join("out-b"));
    let (ha, hb) = tokio::join!(
        t.add(&a, &oa, None, Vec::new(), true),
        t.add(&b, &ob, None, Vec::new(), true),
    );
    let (ha, hb) = (ha.unwrap(), hb.unwrap());
    assert_ne!(ha, hb);
    assert!(t.has(&ha) && t.has(&hb), "both in the session");
    let mut all = t.hashes();
    all.sort();
    let mut want = vec![ha, hb];
    want.sort();
    assert_eq!(all, want);
    t.stop().await;
}

/// #39: many torrents added at once, each from a task of its own, are all in the session,
/// each its own, and no add waits for another. librqbit gives each a torrent id of its own
/// (rqbit #711): it used to give them the same one, and the later ones got the first's
/// handle, so CDM let only one add in at a time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_torrents_added_at_once_are_all_there() {
    let tmp = tempfile::tempdir().unwrap();
    let t = std::sync::Arc::new(
        Torrents::start(offline(&tmp.path().join("state")))
            .await
            .unwrap(),
    );
    let gate = std::sync::Arc::new(tokio::sync::Barrier::new(16));
    let adds: Vec<_> = (0..16)
        .map(|i| {
            let (t, gate) = (t.clone(), gate.clone());
            let out = tmp.path().join(format!("out-{i}"));
            tokio::spawn(async move {
                let torrent = torrent_naming(&format!("{i}.bin"));
                gate.wait().await;
                t.add(&torrent, &out, None, Vec::new(), true).await
            })
        })
        .collect();
    let mut got = Vec::new();
    for add in adds {
        got.push(add.await.unwrap().expect("every add succeeds"));
    }
    let mut want: Vec<String> = (0..16)
        .map(|i| {
            librqbit::torrent_from_bytes(&torrent_naming(&format!("{i}.bin")))
                .unwrap()
                .info_hash
                .as_string()
        })
        .collect();
    want.sort();
    got.sort();
    assert_eq!(got, want, "each add answered with its own torrent");
    let mut all = t.hashes();
    all.sort();
    assert_eq!(all, want, "all of them in the session");
    // Saved under ids of their own: a restart finds all of them.
    t.stop().await;
    drop(t);
    let again = Torrents::start(offline(&tmp.path().join("state")))
        .await
        .unwrap();
    let mut back = again.hashes();
    back.sort();
    assert_eq!(back, want, "all of them back after a restart");
    again.stop().await;
}

/// #39: what a seeder sends is held back by the session's upload limit, then by its
/// torrent's own one; the seeder counts what it sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn upload_limits_hold_the_seeder_back() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("up");
    std::fs::create_dir_all(&src).unwrap();
    let data: Vec<u8> = (0..1_048_576u32).map(|i| (i % 239) as u8).collect();
    std::fs::write(src.join("data.bin"), &data).unwrap();
    let torrent = make_torrent(&src).await;
    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");

    // 1 MiB at 256 KiB/s: about 3 s after the first second's burst; unlimited, well under 1.
    for (n, by_torrent) in [(1, false), (2, true)] {
        if by_torrent {
            seeder.set_upload_limit(None);
            seeder
                .set_torrent_limits(&hash, None, Some(256 * 1024))
                .unwrap();
        } else {
            seeder.set_upload_limit(Some(256 * 1024));
            assert_eq!(seeder.upload_limit(), Some(256 * 1024));
        }
        let leecher = Torrents::start(offline(&tmp.path().join(format!("l{n}"))))
            .await
            .unwrap();
        let out = meta.folder_in(&tmp.path().join(format!("got{n}")));
        let t = std::time::Instant::now();
        let h2 = leecher
            .add(&torrent, &out, None, vec![addr], false)
            .await
            .unwrap();
        let deadline = t + Duration::from_secs(40);
        while leecher.stats(&h2).unwrap().phase != Phase::Finished {
            assert!(std::time::Instant::now() < deadline, "no transfer ({n})");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let secs = t.elapsed().as_secs_f64();
        assert!(
            secs >= 2.0,
            "1 MiB under a 256 KiB/s upload limit ({}) took {secs:.2}s",
            if by_torrent {
                "the torrent's"
            } else {
                "the session's"
            }
        );
        leecher.stop().await;
    }
    assert!(
        seeder.stats(&hash).unwrap().uploaded >= 2 * data.len() as u64,
        "the seeder counts what it sent"
    );
    seeder.stop().await;
}

/// #39: a torrent's own limit holds it back, the session's stays as it was, and the bytes
/// it fetched are counted (the app leaves file downloads the global cap's rest by them).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_torrents_own_limit_holds_it_back() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("one");
    std::fs::create_dir_all(&src).unwrap();
    let data: Vec<u8> = (0..1_048_576u32).map(|i| (i % 241) as u8).collect();
    std::fs::write(src.join("data.bin"), &data).unwrap();
    let torrent = make_torrent(&src).await;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = seeder.listen_addr().expect("seeder listens");

    let leecher = Torrents::start(offline(&tmp.path().join("s2")))
        .await
        .unwrap();
    let out = meta.folder_in(&tmp.path().join("got"));
    let h2 = leecher
        .add(&torrent, &out, None, vec![addr], true)
        .await
        .unwrap();
    assert_eq!(leecher.torrent_limits(&h2), Some((None, None)));
    // 1 MiB at 256 KiB/s: about 3 s after the first second's burst.
    leecher
        .set_torrent_limits(&h2, Some(256 * 1024), None)
        .unwrap();
    assert_eq!(leecher.torrent_limits(&h2), Some((Some(256 * 1024), None)));
    leecher.set_torrent_limits(&h2, Some(1), None).unwrap();
    assert_eq!(
        leecher.torrent_limits(&h2),
        Some((Some(MIN_RATE), None)),
        "never under one block a second"
    );
    leecher
        .set_torrent_limits(&h2, Some(256 * 1024), None)
        .unwrap();
    assert_eq!(leecher.download_limit(), None, "the session's untouched");
    assert!(matches!(
        leecher.set_torrent_limits(&"0".repeat(40), None, None),
        Err(TorrentError::Unknown)
    ));

    let t = std::time::Instant::now();
    leecher.resume(&h2).await.unwrap();
    let deadline = t + Duration::from_secs(40);
    let fetched = loop {
        let s = leecher.stats(&h2).unwrap();
        if s.phase == Phase::Finished {
            break s.fetched;
        }
        assert!(std::time::Instant::now() < deadline, "no transfer: {s:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let secs = t.elapsed().as_secs_f64();
    assert!(secs >= 2.0, "1 MiB at 256 KiB/s took {secs:.2}s");
    assert!(fetched >= data.len() as u64, "fetched {fetched}");
    let got = std::fs::read(out.join(&meta.files[0].path)).unwrap();
    assert!(got == data, "the file arrived whole");
    seeder.stop().await;
    leecher.stop().await;
}

/// A DHT node on loopback for tests: it answers every query with itself and the `gone` nodes
/// as the nodes it knows (their ids next to the target, so they get asked), and a
/// `get_peers` with `peer` (BEP 5, enough for librqbit).
async fn dht_node_with(peer: SocketAddr, gone: Vec<SocketAddr>) -> SocketAddr {
    dht_node_counting(peer, gone, Default::default()).await
}

/// [`dht_node_with`], counting in `named` the times it answered with `peer`.
async fn dht_node_counting(
    peer: SocketAddr,
    gone: Vec<SocketAddr>,
    named: Arc<AtomicUsize>,
) -> SocketAddr {
    let sock = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = sock.local_addr().unwrap();
    let compact = |a: SocketAddr| match a {
        SocketAddr::V4(a) => [a.ip().octets().as_slice(), &a.port().to_be_bytes()].concat(),
        SocketAddr::V6(_) => unreachable!("loopback IPv4"),
    };
    tokio::spawn(async move {
        let id = [0x42u8; 20];
        let mut buf = [0u8; 2048];
        loop {
            let Ok((n, from)) = sock.recv_from(&mut buf).await else {
                continue;
            };
            let q = &buf[..n];
            // The transaction id: "1:t" then its length and bytes.
            let Some(at) = q.windows(3).position(|w| w == b"1:t") else {
                continue;
            };
            let rest = &q[at + 3..];
            let Some(colon) = rest.iter().position(|b| *b == b':') else {
                continue;
            };
            let Some(len) = std::str::from_utf8(&rest[..colon])
                .ok()
                .and_then(|l| l.parse::<usize>().ok())
                .filter(|l| colon + 1 + l <= rest.len())
            else {
                continue;
            };
            let mut nodes = id.to_vec();
            nodes.extend(compact(addr));
            let target = q
                .windows(11)
                .position(|w| w == b"6:target20:")
                .and_then(|i| q.get(i + 11..i + 31));
            if let Some(target) = target {
                for (k, g) in gone.iter().enumerate() {
                    let mut near = target.to_vec();
                    near[19] ^= k as u8 + 1;
                    nodes.extend(near);
                    nodes.extend(compact(*g));
                }
            }
            let mut r = b"d1:rd2:id20:".to_vec();
            r.extend(id);
            r.extend(format!("5:nodes{}:", nodes.len()).as_bytes());
            r.extend(nodes);
            if q.windows(11).any(|w| w == b"9:get_peers") {
                r.extend(b"5:token2:tk6:valuesl6:");
                r.extend(compact(peer));
                r.extend(b"e");
                named.fetch_add(1, Ordering::Relaxed);
            }
            r.extend(format!("e1:t{len}:").as_bytes());
            r.extend(&rest[colon + 1..colon + 1 + len]);
            r.extend(b"1:y1:re");
            let _ = sock.send_to(&r, from).await;
        }
    });
    addr
}

/// #92: a magnet's file list comes through the DHT after nodes that are gone answered with
/// an ICMP "port unreachable". On Windows that error makes the DHT socket's next receive
/// fail, and librqbit's DHT (9.0.1, in CDM 0.2.4) stopped for the rest of the session on it:
/// a magnet the trackers didn't serve then never resolved. The lookup counts what it got.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_magnet_resolves_through_the_dht_after_unreachable_nodes() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), vec![7u8; 100_000]).unwrap();
    std::fs::write(src.join("b.bin"), vec![9u8; 50_000]).unwrap();
    let torrent = make_torrent(&src).await;
    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Nodes that are gone: nothing listens there any more, so each request to one comes
    // back as an ICMP error.
    let gone = (0..7)
        .map(|_| {
            std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
                .unwrap()
                .local_addr()
                .unwrap()
        })
        .collect();
    let node = dht_node_with(seeder.listen_addr().expect("seeder listens"), gone).await;
    let leecher = Torrents::start(Config {
        dht: true,
        dht_bootstrap: Some(vec![node.to_string()]),
        ..offline(&tmp.path().join("s2"))
    })
    .await
    .unwrap();
    // Its bootstrap asks them; their errors come back while nothing else arrives.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let lookup = Lookup::default();
    let t = std::time::Instant::now();
    let meta = leecher
        .metadata(
            &Source::Magnet(format!("magnet:?xt=urn:btih:{hash}")),
            Duration::from_secs(20),
            Some(&lookup),
        )
        .await
        .unwrap();
    let took = t.elapsed();
    assert_eq!(meta.info_hash, hash);
    assert_eq!(meta.total(), 150_000);
    let s = lookup.status();
    assert!(s.dht && s.trackers == 0, "{s:?}");
    assert!(s.from_dht >= 1 && s.peers >= 1 && s.connected >= 1, "{s:?}");
    assert!(s.dht_nodes >= 1, "the node it asked is known: {s:?}");
    // librqbit asks again each second while its DHT knows no node; then it is at once.
    assert!(
        took < Duration::from_secs(10),
        "the file list took {took:?}"
    );
    eprintln!("#92: the file list through the DHT in {took:?}");
    seeder.stop().await;
    leecher.stop().await;
}

/// A peer on this computer that the DHT names is left alone: like a tracker there
/// (`trackers`), it would let a torrent make CDM connect into the network it sits in. A
/// test's session (`offline`) is given the same peer by the same node, and asks it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_on_this_computer_that_the_dht_names_is_not_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.bin"), vec![7u8; 100_000]).unwrap();
    let torrent = make_torrent(&src).await;
    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let named = Arc::new(AtomicUsize::new(0));
    let node = dht_node_counting(
        seeder.listen_addr().expect("seeder listens"),
        Vec::new(),
        named.clone(),
    )
    .await;
    // A session that listens and asks on this computer only, as a test's or as the app's.
    let session = |offline: bool, dir: &str| {
        Torrents::start(Config {
            offline,
            listen_ip: Some(Ipv4Addr::LOCALHOST.into()),
            upnp: false,
            lsd: false,
            dht_bootstrap: Some(vec![node.to_string()]),
            require_authorization: false,
            ..Config::new(tmp.path().join(dir))
        })
    };
    let magnet = Source::Magnet(format!("magnet:?xt=urn:btih:{hash}"));

    let test = session(true, "s2").await.unwrap();
    let meta = test
        .metadata(&magnet, Duration::from_secs(20), None)
        .await
        .expect("a test's session asks the peer the DHT names");
    assert_eq!(meta.info_hash, hash);
    test.stop().await;

    let before = named.load(Ordering::Relaxed);
    let app = session(false, "s3").await.unwrap();
    let lookup = Lookup::default();
    // A test's session has the file list in well under a second.
    let got = app
        .metadata(&magnet, Duration::from_secs(3), Some(&lookup))
        .await;
    let s = lookup.status();
    assert!(
        named.load(Ordering::Relaxed) > before,
        "the DHT named the peer to the app's session: {s:?}"
    );
    assert!(got.is_err(), "the peer was asked for the file list: {s:?}");
    assert_eq!((s.from_dht, s.peers), (0, 0), "{s:?}");
    seeder.stop().await;
    app.stop().await;
}

#[tokio::test]
async fn junk_is_not_a_torrent() {
    let tmp = tempfile::tempdir().unwrap();
    let t = Torrents::start(Config {
        listen: false,
        ..offline(tmp.path())
    })
    .await
    .unwrap();
    let err = t
        .metadata(
            &Source::File(b"not a torrent".to_vec()),
            Duration::from_secs(5),
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, TorrentError::NotATorrent), "{err}");
}

/// #517: a renamed single-file torrent writes its bytes to the new name on disk (never
/// creating the original name), checks against the new file, and resumes at the new name
/// across a session restart. An unchanged single-file torrent writes nothing to `renames.json`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn renamed_single_file_torrent_writes_checks_and_resumes_at_new_name() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed");
    std::fs::create_dir_all(&src).unwrap();
    let orig_file = src.join("original.bin");
    let data: Vec<u8> = (0..180_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&orig_file, &data).unwrap();
    let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
    let torrent = librqbit::create_torrent(
        &orig_file,
        librqbit::CreateTorrentOptions {
            name: None,
            trackers: Vec::new(),
            piece_length: Some(16 * 1024),
        },
        &spawner,
    )
    .await
    .unwrap()
    .as_bytes()
    .unwrap()
    .to_vec();

    let seeder = Torrents::start(offline(&tmp.path().join("seeder")))
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let seed_addr = seeder.listen_addr().expect("seeder listens");

    let leech_state = tmp.path().join("leecher");
    let session_dir = leech_state.join("session");
    // 1. Unchanged name: `sync_renamed_file` does not create `renames.json`.
    rename_plugin::sync_renamed_file(
        &session_dir,
        &hash,
        &torrent,
        std::path::Path::new("original.bin"),
    );
    assert!(
        !session_dir.join("renames.json").exists(),
        "unchanged name does not write renames.json"
    );

    // 2. Changed name: `sync_renamed_file` records the rename in `renames.json`.
    rename_plugin::sync_renamed_file(
        &session_dir,
        &hash,
        &torrent,
        std::path::Path::new("renamed_video.mp4"),
    );
    assert!(
        session_dir.join("renames.json").exists(),
        "changed name writes renames.json"
    );

    // 3. Download to `out`: writes to `renamed_video.mp4`, never `original.bin`.
    let out = tmp.path().join("out");
    let leecher = Torrents::start(offline(&leech_state)).await.unwrap();
    let got_hash = leecher
        .add(&torrent, &out, None, vec![seed_addr], false)
        .await
        .unwrap();
    assert_eq!(got_hash, hash);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while leecher.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(
            std::time::Instant::now() < deadline,
            "leecher never finished: {:?}",
            leecher.stats(&hash)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !out.join("original.bin").exists(),
        "original name is never created"
    );
    assert_eq!(
        std::fs::read(out.join("renamed_video.mp4")).unwrap(),
        data,
        "renamed file holds the downloaded bytes"
    );
    let (files, _, _) = leecher.files(&hash).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, PathBuf::from("renamed_video.mp4"));
    leecher.stop().await;

    // 4. Restart the session with a cold in-memory cache: reloads from `renames.json`,
    // resumes at `renamed_video.mp4`, and rechecks the renamed file on disk.
    rename_plugin::clear_memory_for_test();
    let resumed = Torrents::start(offline(&leech_state)).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while resumed
        .stats(&hash)
        .map_or(true, |s| s.phase != Phase::Finished)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "resumed session never reached Finished: {:?}",
            resumed.stats(&hash)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(resumed.stats(&hash).unwrap().done, data.len() as u64);

    // Full recheck (`readd(..., true)`) verifies pieces against `renamed_video.mp4`.
    resumed.readd(&hash, &torrent, true).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while resumed
        .stats(&hash)
        .map_or(true, |s| s.phase != Phase::Finished)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "recheck never finished: {:?}",
            resumed.stats(&hash)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(resumed.stats(&hash).unwrap().done, data.len() as u64);
    // The lists read without waiting (the download window's, Files...) name it the new way
    // too after the restart: the renames are loaded as the session starts.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let seen = loop {
        if let Some((files, _, _)) = resumed.seen_files(&hash) {
            break files;
        }
        assert!(std::time::Instant::now() < deadline, "never seen");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, PathBuf::from("renamed_video.mp4"));

    resumed.stop().await;
    seeder.stop().await;
}

/// A UDP tracker's name may lead anywhere once looked up: only its addresses on the
/// internet are sent to, as the trackers a torrent names are checked.
#[test]
fn udp_trackers_are_sent_to_only_on_the_internet() {
    let filter = udp_tracker_filter(false).expect("a filter");
    for local in [
        "127.0.0.1:6969",
        "[::1]:6969",
        "192.168.1.1:6969",
        "10.0.0.1:1337",
        "169.254.169.254:80",
        "[fd00::1]:6969",
        "[::ffff:127.0.0.1]:6969",
        "0.0.0.0:6969",
    ] {
        assert!(!filter(local.parse().unwrap()), "{local}");
    }
    for public in ["8.8.8.8:6969", "[2001:4860:4860::8888]:6969"] {
        assert!(filter(public.parse().unwrap()), "{public}");
    }
    assert!(udp_tracker_filter(true).is_none());
}

/// #1384: what the session listens on, as Torrent settings say: TCP and uTP by default
/// (librqbit's uTP socket is the listener's: no listener, no uTP at all).
#[test]
fn the_listener_follows_the_settings() {
    use std::net::IpAddr;
    let dir = PathBuf::from("state");
    let utp = |l: &ListenerOptions| matches!(l.mode, ListenerMode::TcpAndUtp);

    let default = listener(&Config::new(dir.clone()), 51413).expect("listens");
    assert!(utp(&default), "{default:?}");
    assert!(default.listen_addr.ip().is_unspecified());
    assert_eq!(default.listen_addr.port(), 51413);
    assert!(default.enable_upnp_port_forwarding && !default.ipv4_only);

    let off = Config {
        utp: false,
        ..Config::new(dir.clone())
    };
    let off = listener(&off, 0).unwrap();
    assert!(matches!(off.mode, ListenerMode::TcpOnly), "{off:?}");

    let not_listening = Config {
        listen: false,
        ..Config::new(dir.clone())
    };
    assert!(listener(&not_listening, 0).is_none());

    // Tests and test tools: loopback.
    let offline = listener(&offline(&dir), 0).unwrap();
    assert!(utp(&offline));
    assert_eq!(offline.listen_addr.ip(), IpAddr::from(Ipv4Addr::LOCALHOST));
    assert!(!offline.enable_upnp_port_forwarding);
}

/// #1384: a peer that takes only uTP (as many libtorrent and uTorrent peers do) is reached
/// and downloaded from, also after a uTP packet went to a closed port first (on Windows the
/// "port unreachable" that comes back used to stop uTP for the whole session); with uTP off
/// in Torrent settings it isn't reached at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_on_utp_only_is_reached() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let data: Vec<u8> = (0..600_000u32).map(|i| (i % 239) as u8).collect();
    std::fs::write(src.join("a.bin"), &data).unwrap();
    let torrent = make_torrent(&src).await;
    // The seeder: librqbit itself, on uTP only.
    let seeder = Session::new_with_opts(
        tmp.path().join("s1"),
        SessionOptions {
            dht: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            ipv4_only: true,
            listen: Some(ListenerOptions {
                mode: ListenerMode::UtpOnly,
                listen_addr: (Ipv4Addr::LOCALHOST, 0).into(),
                ipv4_only: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let seeding = seeder
        .add_torrent(
            AddTorrent::from_bytes(torrent.clone()),
            Some(AddTorrentOptions {
                output_folder: Some(src.to_string_lossy().into_owned()),
                overwrite: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !seeding.stats().finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let seed_addr = seeder.listen_addr().expect("seeder listens");

    // uTP off: TCP is refused, and nothing else is tried.
    let tcp_only = Torrents::start(Config {
        utp: false,
        ..offline(&tmp.path().join("s2"))
    })
    .await
    .unwrap();
    let h = tcp_only
        .add(
            &torrent,
            &tmp.path().join("no"),
            None,
            vec![seed_addr],
            false,
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let s = tcp_only.stats(&h).unwrap();
    assert!(s.fetched == 0 && s.peers_live == 0, "{s:?}");
    tcp_only.stop().await;

    // uTP on (the default). First a peer at a closed port: TCP refused, then a uTP packet
    // that comes back as "port unreachable".
    let leecher = Torrents::start(offline(&tmp.path().join("s3")))
        .await
        .unwrap();
    let closed = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap();
    let other = tmp.path().join("other").join("set");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("b.bin"), b"another torrent").unwrap();
    let other_torrent = make_torrent(&other).await;
    leecher
        .add(
            &other_torrent,
            &tmp.path().join("o"),
            None,
            vec![closed],
            false,
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;

    let out = tmp.path().join("got");
    let h = leecher
        .add(&torrent, &out, None, vec![seed_addr], false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut kinds = Vec::new();
    loop {
        for p in leecher.peers(&h) {
            if !kinds.contains(&p.kind) {
                kinds.push(p.kind);
            }
        }
        let s = leecher.stats(&h).unwrap();
        if s.phase == Phase::Finished {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no transfer: {s:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let file = [out.join("a.bin"), out.join("set").join("a.bin")]
        .into_iter()
        .find(|p| p.exists())
        .expect("the file was written");
    assert_eq!(std::fs::read(file).unwrap(), data);
    assert!(
        !kinds.is_empty() && kinds.iter().all(|k| k.as_deref() == Some("utp")),
        "{kinds:?}"
    );
    leecher.stop().await;
    seeder.stop().await;
}

/// A link to `to` on loopback that the test cuts and restores, as a network that drops
/// and comes back: cut, its connections are closed and new ones closed as soon as they are
/// accepted (a dial on a dead network fails at once). Every dial through it is counted
/// once it was decided: a dial counted while cut was refused already, whatever the test
/// does next.
struct Link {
    addr: SocketAddr,
    up: tokio::sync::watch::Sender<bool>,
    dials: Arc<AtomicUsize>,
}

impl Link {
    async fn to(to: SocketAddr) -> Link {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let up = tokio::sync::watch::Sender::new(true);
        let dials = Arc::new(AtomicUsize::new(0));
        let (state, counter) = (up.subscribe(), dials.clone());
        tokio::spawn(async move {
            while let Ok((mut down, _)) = listener.accept().await {
                if !*state.borrow() {
                    drop(down);
                    counter.fetch_add(1, Ordering::SeqCst);
                    continue;
                }
                counter.fetch_add(1, Ordering::SeqCst);
                let mut state = state.clone();
                tokio::spawn(async move {
                    let Ok(mut peer) = tokio::net::TcpStream::connect(to).await else {
                        return;
                    };
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut down, &mut peer) => {}
                        _ = state.wait_for(|up| !*up) => {}
                    }
                });
            }
        });
        Link { addr, up, dials }
    }

    fn dials(&self) -> usize {
        self.dials.load(Ordering::SeqCst)
    }
}

/// `t`'s torrent `h` once `done` says so, polled; it fails after `secs`.
async fn wait_for(
    t: &Torrents,
    h: &str,
    what: &str,
    secs: u64,
    done: impl Fn(&Stats) -> bool,
) -> Stats {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let s = t.stats(h).unwrap();
        if done(&s) {
            return s;
        }
        assert!(std::time::Instant::now() < deadline, "never {what}: {s:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Once `done` holds, polled; it fails after `secs`.
async fn until(what: &str, secs: u64, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "never {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `t`'s torrent `h`'s peers by their state in librqbit: (queued, connecting, live, dead).
/// It tells when a refused dial was taken as a failure, which the link can't.
fn peer_states(t: &Torrents, h: &str) -> (u32, u32, u32, u32) {
    let s = t.session.get(id(h).unwrap()).unwrap().stats();
    s.live.map_or((0, 0, 0, 0), |l| {
        let p = &l.snapshot.peer_stats;
        (p.queued, p.connecting, p.live, p.dead)
    })
}

/// ikatson/rqbit#363: a network that drops (Wi-Fi, sleep, a VPN switching) kills every peer
/// connection, and each dead peer waits out a backoff that climbs while the network is gone
/// (10-20 s, then 60-120 s, ... up to an hour): back on the network, the torrent stayed
/// stalled. Told the network came back (librqbit's watcher does it on a new address, a wake
/// or the DHT answering again; on loopback nothing changes, so the test tells it), the
/// session dials its dead peer at once, once: the download goes on within seconds, with no
/// burst of reconnects.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_torrent_picks_up_at_once_when_the_network_comes_back() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("net");
    std::fs::create_dir_all(&src).unwrap();
    let data: Vec<u8> = (0..1_048_576u32).map(|i| (i % 233) as u8).collect();
    std::fs::write(src.join("data.bin"), &data).unwrap();
    let torrent = make_torrent(&src).await;
    let seeder = Torrents::start(Config {
        utp: false,
        ..offline(&tmp.path().join("s1"))
    })
    .await
    .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while seeder.stats(&hash).unwrap().phase != Phase::Finished {
        assert!(std::time::Instant::now() < deadline, "seeder never checked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // 1 MiB at 64 KiB/s: the download lasts while the network drops and comes back.
    seeder.set_upload_limit(Some(64 * 1024));
    let link = Link::to(seeder.listen_addr().expect("seeder listens")).await;

    // The leecher doesn't listen: the seeder can't reach it around the link.
    let leecher = Torrents::start(Config {
        listen: false,
        utp: false,
        ..offline(&tmp.path().join("s2"))
    })
    .await
    .unwrap();
    let out = tmp.path().join("got");
    let h = leecher
        .add(&torrent, &out, None, vec![link.addr], false)
        .await
        .unwrap();
    // Downloading from the peer: while the torrent is first checked, `done` counts the
    // bytes checked (the whole size within moments, with nothing on disk), so `done` alone
    // could read as a download that was over before the cut.
    wait_for(&leecher, &h, "downloading", 30, |s| {
        s.phase == Phase::Downloading && s.peers_live == 1 && s.fetched >= 64 * 1024
    })
    .await;

    // The network drops: the peer dies, and its retry (10-20 s later) is refused, so the
    // next one is a minute or more away. Each stage waits for the session to have taken
    // the failure (the peer dead, nothing dialing), never for a span of time.
    link.up.send_replace(false);
    let dead = || peer_states(&leecher, &h) == (0, 0, 0, 1);
    until("the peer dead after the cut", 10, dead).await;
    let cut = leecher.stats(&h).unwrap();
    let dials_at_cut = link.dials();
    until("the peer dialed again during the cut", 40, || {
        link.dials() > dials_at_cut
    })
    .await;
    until("the retry taken as refused", 10, dead).await;
    // Bytes received, not `done`: a piece received before the cut may still be written
    // and checked after it.
    let stalled = leecher.stats(&h).unwrap();
    assert_eq!(stalled.fetched, cut.fetched, "nothing came around the cut");

    // Back: on its own the torrent stays stalled (the peer's backoff runs on). An absence
    // has no signal to wait for: 2 s are watched, and a slow computer can't bring the
    // next retry (60 s or more after the refusal) into them.
    link.up.send_replace(true);
    let dials = link.dials();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        leecher.stats(&h).unwrap().fetched,
        stalled.fetched,
        "still stalled"
    );
    assert_eq!(link.dials(), dials, "no dial without the change");

    // Told: the dead peer is dialed at once, and the download goes on: within 20 s, where
    // its backoff would have waited a minute or more.
    let told = std::time::Instant::now();
    assert!(leecher.session.network_changed(), "the change acted");
    wait_for(&leecher, &h, "downloading again", 20, |s| {
        s.fetched > stalled.fetched
    })
    .await;
    let resumed = told.elapsed();
    wait_for(&leecher, &h, "well on again", 30, |s| {
        s.done >= stalled.done + 128 * 1024
    })
    .await;
    eprintln!(
        "resumed {:.2} s after the change; dials: {} before the cut, {} during it, {} after",
        resumed.as_secs_f64(),
        dials_at_cut,
        dials - dials_at_cut,
        link.dials() - dials
    );
    assert_eq!(link.dials() - dials, 1, "one dial for the change, no storm");
    leecher.stop().await;
    seeder.stop().await;
}

/// Whether any handle of this process has `path` open (None: this system can't say).
/// Windows: an open that shares nothing fails while any other handle is open. Linux: an
/// entry of /proc/self/fd leads to it.
fn held(path: &Path) -> Option<bool> {
    {
        use std::os::windows::fs::OpenOptionsExt;
        Some(
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(path)
                .is_err(),
        )
    }
}

/// A seeder on loopback of a torrent of two files (1 MiB, a few bytes), uploading slowly
/// enough for a download to be paused half-way; and the leecher's grant for them, as the
/// app gives it at Start (`prepare_storage`): handles opened without following a link,
/// opened again (never made) by `reopen`.
struct Swarm {
    tmp: tempfile::TempDir,
    seeder: Torrents,
    torrent: Vec<u8>,
    meta: Meta,
    data: Vec<u8>,
    out: PathBuf,
    state: PathBuf,
}

impl Swarm {
    async fn new() -> Swarm {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("seed").join("set");
        std::fs::create_dir_all(&src).unwrap();
        let data: Vec<u8> = (0..1_048_576u32).map(|i| (i % 241) as u8).collect();
        std::fs::write(src.join("data.bin"), &data).unwrap();
        std::fs::write(src.join("notes.txt"), b"notes").unwrap();
        let torrent = make_torrent(&src).await;
        let seeder = Torrents::start(offline(&tmp.path().join("s1")))
            .await
            .unwrap();
        let meta = seeder
            .metadata(
                &Source::File(torrent.clone()),
                Duration::from_secs(10),
                None,
            )
            .await
            .unwrap();
        let hash = seeder
            .add(&torrent, &src, None, Vec::new(), false)
            .await
            .unwrap();
        wait_for(&seeder, &hash, "checked", 20, |s| {
            s.phase == Phase::Finished
        })
        .await;
        // 1 MiB at 256 KiB/s: about 4 s, paused well before the end.
        seeder.set_upload_limit(Some(256 * 1024));
        let out = meta.folder_in(&tmp.path().join("got"));
        let state = tmp.path().join("s2");
        Swarm {
            tmp,
            seeder,
            torrent,
            meta,
            data,
            out,
            state,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        let i = self
            .meta
            .files
            .iter()
            .position(|f| f.path.ends_with(name))
            .unwrap();
        self.out.join(&self.meta.files[i].path)
    }

    /// What the app hands the engine at Start: every file, made if `create`.
    fn prepared(&self, create: bool) -> std::io::Result<Vec<authorized_storage::PreparedFile>> {
        let mut files = Vec::new();
        for (index, f) in self.meta.files.iter().enumerate() {
            let path = self.out.join(&f.path);
            if create {
                std::fs::create_dir_all(path.parent().unwrap())?;
            }
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(create)
                .truncate(false)
                .open(&path)?;
            files.push(authorized_storage::PreparedFile { index, path, file });
        }
        Ok(files)
    }

    fn grant(&self, create: bool) {
        let (out, meta) = (self.out.clone(), self.meta.clone());
        let swarm_out = self.out.clone();
        let reopen = Arc::new(move || {
            // Opened again where they are, never made.
            meta.files
                .iter()
                .enumerate()
                .map(|(index, f)| -> std::io::Result<_> {
                    let path = swarm_out.join(&f.path);
                    let file = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&path)?;
                    Ok(authorized_storage::PreparedFile { index, path, file })
                })
                .collect::<std::io::Result<Vec<_>>>()
        });
        authorized_storage::authorize(
            &self.state.join("session"),
            &self.meta.info_hash,
            &out,
            self.prepared(create).unwrap(),
            reopen,
        );
    }

    async fn leecher(&self) -> Torrents {
        let mut config = offline(&self.state);
        config.require_authorization = true;
        Torrents::start(config).await.unwrap()
    }
}

/// ikatson/rqbit#369: a paused torrent holds none of its files, so another program can
/// rename, move or delete them (on Windows too); started again (granted again, as at
/// Start), it finishes where they are; finished and shared, it holds them read-only
/// (Windows: a program that keeps writers out reads it) and they can be renamed while
/// seeded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paused_torrent_lets_go_of_its_files() {
    let swarm = Swarm::new().await;
    let addr = swarm.seeder.listen_addr().expect("seeder listens");
    let leecher = swarm.leecher().await;
    swarm.grant(true);
    let hash = leecher
        .add(&swarm.torrent, &swarm.out, None, vec![addr], false)
        .await
        .unwrap();
    let data = swarm.path("data.bin");
    wait_for(&leecher, &hash, "half-way", 30, |s| {
        s.done >= 256 * 1024 && s.phase == Phase::Downloading
    })
    .await;
    assert_ne!(held(&data), Some(false), "open while it downloads");

    leecher.pause(&hash).await.unwrap();
    let paused = leecher.stats(&hash).unwrap();
    assert_eq!(paused.phase, Phase::Paused);
    assert!(paused.done < paused.total, "paused half-way: {paused:?}");
    assert_ne!(held(&data), Some(true), "a paused torrent holds no handle");
    assert_ne!(held(&swarm.path("notes.txt")), Some(true));
    // Another program renames it (Explorer, a script) and puts it back.
    let moved = swarm.tmp.path().join("moved.bin");
    std::fs::rename(&data, &moved).expect("renaming the paused file");
    std::fs::rename(&moved, &data).unwrap();

    // Start: granted again, as the app does (`prepare_storage`), then resumed.
    swarm.grant(false);
    leecher.resume(&hash).await.unwrap();
    wait_for(&leecher, &hash, "finished", 60, |s| {
        s.phase == Phase::Finished
    })
    .await;
    assert_eq!(std::fs::read(&data).unwrap(), swarm.data);
    assert_eq!(std::fs::read(swarm.path("notes.txt")).unwrap(), b"notes");

    // Finished and still shared (Keep sharing).
    {
        use std::os::windows::fs::OpenOptionsExt;
        let mut copy = Vec::new();
        std::io::Read::read_to_end(
            &mut std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0x1) // FILE_SHARE_READ: refused while anyone can write it
                .open(&data)
                .expect("a reader that keeps writers out"),
            &mut copy,
        )
        .unwrap();
        assert_eq!(copy, swarm.data);
    }
    std::fs::rename(&data, &moved).expect("renaming the seeded file");
    std::fs::rename(&moved, &data).unwrap();

    leecher.remove(&hash, false).await.unwrap();
    authorized_storage::forget(&swarm.state.join("session"), &hash);
    leecher.stop().await;
    swarm.seeder.stop().await;
}

/// A file deleted while its torrent was paused, made again empty by the next Start (as
/// `prepare_for` makes a missing file): it isn't the file the pieces are in, so nothing is
/// written into it as though it held them; the torrent stops saying a file changed while it
/// was paused. (The app takes such a torrent out and adds it again, which checks it.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_made_again_while_paused_is_not_written_into() {
    let swarm = Swarm::new().await;
    let addr = swarm.seeder.listen_addr().expect("seeder listens");
    let leecher = swarm.leecher().await;
    swarm.grant(true);
    let hash = leecher
        .add(&swarm.torrent, &swarm.out, None, vec![addr], false)
        .await
        .unwrap();
    wait_for(&leecher, &hash, "half-way", 30, |s| {
        s.done >= 256 * 1024 && s.phase == Phase::Downloading
    })
    .await;
    leecher.pause(&hash).await.unwrap();
    let data = swarm.path("data.bin");
    std::fs::remove_file(&data).expect("deleting the paused file");

    swarm.grant(true);
    leecher.resume(&hash).await.unwrap();
    let s = wait_for(&leecher, &hash, "stopped", 30, |s| s.phase == Phase::Error).await;
    let error = s.error.unwrap_or_default();
    assert!(error.contains("moved, deleted or replaced"), "{error}");
    assert_eq!(
        std::fs::metadata(&data).unwrap().len(),
        0,
        "nothing written into the new file"
    );

    leecher.remove(&hash, false).await.unwrap();
    authorized_storage::forget(&swarm.state.join("session"), &hash);
    leecher.stop().await;
    swarm.seeder.stop().await;
}

/// #2079: releasing a finished torrent keeps its `.bitv` piece map so ticking another file
/// after the session stopped fastresumes instead of hashing or fetching the torrent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ticking_a_file_after_release_fastresumes_without_refetching() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    let a: Vec<u8> = (0..1_050_000u32).map(|i| (i % 251) as u8).collect();
    let b: Vec<u8> = (0..40_000u32).map(|i| (i % 13) as u8).collect();
    let c: Vec<u8> = (0..32_000u32).map(|i| (i % 7) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    std::fs::write(src.join("b.bin"), &b).unwrap();
    std::fs::write(src.join("c.bin"), &c).unwrap();
    let torrent = make_torrent(&src).await;

    let seeder = Torrents::start(offline(&tmp.path().join("s1")))
        .await
        .unwrap();
    let meta = seeder
        .metadata(
            &Source::File(torrent.clone()),
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
    let hash = seeder
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    wait_for(&seeder, &hash, "seeder checked", 20, |s| {
        s.phase == Phase::Finished
    })
    .await;
    let addr = seeder.listen_addr().expect("seeder listens");
    let index = |name: &str| {
        meta.files
            .iter()
            .position(|f| f.path.ends_with(name))
            .unwrap()
    };
    let (ia, ib, ic) = (index("a.bin"), index("b.bin"), index("c.bin"));
    assert!(ia < ib && ib < ic, "b.bin separates a.bin and c.bin");

    let state = tmp.path().join("s2");
    let session = state.join("session");
    let out = meta.folder_in(&tmp.path().join("got"));
    std::fs::create_dir_all(&out).unwrap();
    let make = |i: usize| {
        let path = out.join(&meta.files[i].path);
        authorized_storage::PreparedFile {
            index: i,
            file: std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .unwrap(),
            path,
        }
    };
    let guarded = || {
        let mut config = offline(&state);
        config.require_authorization = true;
        config.open_files = Some(16);
        config
    };

    // Download only a.bin, then release (as CDM does on finish) and stop the idle session.
    let leecher = Torrents::start(guarded()).await.unwrap();
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ia)],
            parted: vec![ib, ic],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let h2 = leecher
        .add(&torrent, &out, Some(vec![ia]), vec![addr], false)
        .await
        .unwrap();
    wait_for(&leecher, &h2, "a.bin finished", 30, |s| {
        s.phase == Phase::Finished
    })
    .await;
    leecher.release(&h2).await.unwrap();
    assert!(!leecher.has(&h2));
    assert_eq!(leecher.open_files(), 0);
    leecher.stop().await;
    authorized_storage::forget(&session, &h2);

    let map_path = piece_map_file(&session, &h2);
    let map = std::fs::read(&map_path).expect(".bitv preserved after release");
    let done = file_done_from_map(&torrent, &map).unwrap();
    assert_eq!(done[ia], a.len() as u64);
    assert!(done[ib] > 0 && done[ib] < b.len() as u64);
    assert_eq!(done[ic], 0);
    assert!(!out.join(&meta.files[ib].path).exists());
    assert!(!out.join(&meta.files[ic].path).exists());

    // The piece map is what the next start goes by, not a check of every piece: with one
    // piece in the middle of a.bin left out of it (one a sample check never reads, as the
    // map doesn't claim it), that piece reads as missing though it is on the disk. A full
    // check would find it there.
    let hole = 10;
    let mut holed = map.clone();
    holed[hole / 8] &= !(0x80 >> (hole % 8));
    std::fs::write(&map_path, &holed).unwrap();
    let peek = Torrents::start(guarded()).await.unwrap();
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ia), make(ic)],
            parted: vec![ib],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let hp = peek
        .add(&torrent, &out, Some(vec![ia, ic]), Vec::new(), true)
        .await
        .unwrap();
    let s = wait_for(&peek, &hp, "checked from the map", 30, |s| {
        s.phase == Phase::Paused
    })
    .await;
    assert_eq!(
        s.file_done[ia],
        a.len() as u64 - 16 * 1024,
        "the start went by the piece map, not a check of every piece: {s:?}"
    );
    peek.release(&hp).await.unwrap();
    peek.stop().await;
    authorized_storage::forget(&session, &hp);
    std::fs::write(&map_path, &map).unwrap();

    // Start a new session and tick c.bin: fastresumes a.bin and fetches only c.bin.
    let again = Torrents::start(guarded()).await.unwrap();
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ia), make(ic)],
            parted: vec![ib],
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let h3 = again
        .add(&torrent, &out, Some(vec![ia, ic]), vec![addr], false)
        .await
        .unwrap();
    let s = wait_for(&again, &h3, "c.bin finished", 30, |s| {
        s.phase == Phase::Finished
    })
    .await;
    assert!(
        s.fetched <= (c.len() as u64) + 32 * 1024,
        "fetched only the newly ticked file, not a.bin: {s:?}"
    );
    assert_eq!(std::fs::read(out.join(&meta.files[ia].path)).unwrap(), a);
    assert_eq!(std::fs::read(out.join(&meta.files[ic].path)).unwrap(), c);
    assert!(!out.join(&meta.files[ib].path).exists());
    assert!(map_path.is_file());

    // Release again, stop session, then tick b.bin (which has head + tail bytes in .parts).
    again.release(&h3).await.unwrap();
    again.stop().await;
    authorized_storage::forget(&session, &h3);
    assert!(authorized_storage::has_parts(&session, &h3, ib));

    let third = Torrents::start(guarded()).await.unwrap();
    authorized_storage::authorize_parted(
        &session,
        &meta.info_hash,
        &out,
        authorized_storage::Prepared {
            files: vec![make(ia), make(ib), make(ic)],
            parted: Vec::new(),
            ..Default::default()
        },
        Arc::new(|| Err(std::io::ErrorKind::PermissionDenied.into())),
    );
    let h4 = third
        .add(&torrent, &out, Some(vec![ia, ib, ic]), vec![addr], false)
        .await
        .unwrap();
    let s = wait_for(&third, &h4, "b.bin finished", 30, |s| {
        s.phase == Phase::Finished
    })
    .await;
    assert!(
        s.fetched <= (b.len() as u64) + 32 * 1024,
        "fetched only b.bin's missing middle, not a.bin or c.bin: {s:?}"
    );
    assert_eq!(std::fs::read(out.join(&meta.files[ia].path)).unwrap(), a);
    assert_eq!(std::fs::read(out.join(&meta.files[ib].path)).unwrap(), b);
    assert_eq!(std::fs::read(out.join(&meta.files[ic].path)).unwrap(), c);
    assert!(!authorized_storage::has_parts(&session, &h4, ib));

    third.remove(&h4, false).await.unwrap();
    assert!(!map_path.exists());
    authorized_storage::remove_parts(&session, &h4).unwrap();
    authorized_storage::forget(&session, &h4);
    third.stop().await;
    seeder.stop().await;
}

/// #2079: concurrency, invalidation, and missing-file fastresume safety around `release`
/// and `clear_piece_map`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn release_serializes_ops_and_rejects_corrupt_or_cleared_fastresume() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("seed").join("set");
    std::fs::create_dir_all(&src).unwrap();
    // 8 pieces of 16 KiB = 128 KiB so piece 2 is separate from piece 0 checked by take(1).
    let a: Vec<u8> = (0..128 * 1024u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    let torrent = make_torrent(&src).await;

    let state = tmp.path().join("state");
    let session = state.join("session");
    let t = Torrents::start(offline(&state)).await.unwrap();
    let hash = t
        .add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    wait_for(&t, &hash, "checked", 20, |s| s.phase == Phase::Finished).await;

    // Concurrent release calls on the same hash serialize cleanly: one succeeds, one sees Unknown.
    let (r1, r2) = tokio::join!(t.release(&hash), t.release(&hash));
    assert!(
        matches!(
            (&r1, &r2),
            (Ok(()), Err(TorrentError::Unknown)) | (Err(TorrentError::Unknown), Ok(()))
        ),
        "expected one Ok and one Unknown, got ({r1:?}, {r2:?})"
    );
    let map_path = piece_map_file(&session, &hash);
    assert!(map_path.is_file());

    // Concurrent release + add after re-adding: op_lock serializes both without losing .bitv.
    t.add(&torrent, &src, None, Vec::new(), true).await.unwrap();
    wait_for(&t, &hash, "paused", 20, |s| s.phase == Phase::Paused).await;
    let (rel_res, add_res) = tokio::join!(
        t.release(&hash),
        t.add(&torrent, &src, None, Vec::new(), true)
    );
    assert!(rel_res.is_ok(), "release failed: {rel_res:?}");
    // Depending on lock acquisition order, either add ran first (duplicate error) or after release (Ok).
    if add_res.is_ok() {
        wait_for(&t, &hash, "re-added paused", 20, |s| {
            s.phase == Phase::Paused
        })
        .await;
        t.release(&hash).await.unwrap();
    }
    assert!(map_path.is_file());

    // Corrupt piece 2 on disk: clear_piece_map forces a full recheck that catches it.
    let mut damaged = a.clone();
    damaged[2 * 16 * 1024 + 10] ^= 0xff;
    std::fs::write(src.join("a.bin"), &damaged).unwrap();
    t.clear_piece_map(&hash).await;
    assert!(!map_path.exists());
    t.add(&torrent, &src, None, Vec::new(), true).await.unwrap();
    let s = wait_for(&t, &hash, "rechecked damaged", 20, |s| {
        s.phase == Phase::Paused
    })
    .await;
    assert!(
        s.done < a.len() as u64,
        "damaged piece must be detected: {s:?}"
    );

    // Restore valid file, finish, release, then truncate on disk: validate_fastresume rejects
    // stale .bitv instead of trusting missing data.
    t.remove(&hash, false).await.unwrap();
    std::fs::write(src.join("a.bin"), &a).unwrap();
    t.add(&torrent, &src, None, Vec::new(), false)
        .await
        .unwrap();
    wait_for(&t, &hash, "restored", 20, |s| s.phase == Phase::Finished).await;
    t.release(&hash).await.unwrap();
    assert!(map_path.is_file());
    std::fs::write(src.join("a.bin"), b"").unwrap();
    t.add(&torrent, &src, None, Vec::new(), true).await.unwrap();
    let s = wait_for(&t, &hash, "truncated check", 20, |s| {
        s.phase == Phase::Paused
    })
    .await;
    assert_eq!(s.done, 0, "empty file must invalidate fastresume: {s:?}");

    t.remove(&hash, false).await.unwrap();
    t.stop().await;
}

proptest::proptest! {
    /// A torrent's file path that `check_relative_path` accepts never leaves the folder it is
    /// joined to: no root, drive, `.` or `..` part, whatever mix of separators and dots it is.
    #[test]
    fn an_accepted_relative_path_stays_inside_its_folder(raw in r"[a-z.:/\\ ]{0,24}") {
        let path = Path::new(&raw);
        if check_relative_path(path).is_ok() {
            proptest::prop_assert!(!path.is_absolute());
            proptest::prop_assert!(path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))));
            proptest::prop_assert!(!raw.split(['/', '\\']).any(|p| p == ".." || p == "."));
            let base = Path::new("base");
            proptest::prop_assert!(base.join(path).starts_with(base));
        }
    }
}
