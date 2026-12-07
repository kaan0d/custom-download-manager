//! #816: a helper's download that fails says which server it couldn't reach and how
//! (`Error::network`), the release list's first request too. The servers' names are given this
//! computer's addresses, where nothing listens: nothing leaves it.

use cdm_engine::fault::Fault;

// shortcut: assumes nothing listens on 127.0.0.2:443, pick a held port if a machine has one.
fn nothing_there() -> cdm_engine::Options {
    let here: std::net::IpAddr = [127, 0, 0, 2].into();
    cdm_engine::Options {
        hosts: ["api.github.com", "github.com"]
            .map(|h| (h.to_owned(), vec![here]))
            .to_vec(),
        ..cdm_tools::net()
    }
}

#[tokio::test]
async fn ytdlp_names_the_server_and_the_failure() {
    let dir = tempfile::tempdir().unwrap();
    let net = nothing_there();
    let e = cdm_tools::install_latest(dir.path(), &net, None)
        .await
        .expect_err("nothing there");
    assert_eq!(
        e.network(),
        Some(("api.github.com".to_owned(), Fault::Refused)),
        "{e}"
    );
}

/// ffmpeg is installed by CDM on Windows, on every processor (CDM's own build, #2316; elsewhere
/// the system's is used, or one chosen in Helpers). Its first request is for CDM's list of
/// checked builds, on github.com.
#[tokio::test]
async fn ffmpeg_names_the_server_and_the_failure() {
    let dir = tempfile::tempdir().unwrap();
    let net = nothing_there();
    let e = cdm_tools::ffmpeg::install_latest(dir.path(), &net, None)
        .await
        .expect_err("nothing there");
    assert!(matches!(e, cdm_tools::Error::FfmpegList(_)), "{e}");
    assert_eq!(
        e.network(),
        Some(("github.com".to_owned(), Fault::Refused)),
        "{e}"
    );
}
