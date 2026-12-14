use super::*;

/// #2205: what QA saw from Instagram and Vimeo, said in words a person can act on.
#[test]
fn tool_errors_lose_their_command_line_advice() {
    let ig = "yt-dlp failed: [Instagram] DDmBy_zRria: Unable to download webpage: 166326 bytes read (caused by <IncompleteRead(166326 bytes read)>); please report this issue on https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template.";
    let said = lookup_error(ig, false);
    assert!(!said.contains("github"), "{said}");
    assert!(!said.contains("IncompleteRead"), "{said}");
    let vimeo = "yt-dlp failed: [vimeo] 76979871: The web client only works when logged in. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (vimeo) to provide account credentials.";
    let said = lookup_error(vimeo, false);
    assert!(!said.contains("--cookies"), "{said}");
    assert_eq!(
        plain_tool_error(
            "yt-dlp failed: [x] 1: Something broke; please report this issue on https://github.com/yt-dlp/yt-dlp/issues"
        ),
        "yt-dlp failed: [x] 1: Something broke"
    );
    assert_eq!(plain_tool_error("plain words"), "plain words");
}

/// The builder start_video uses must remember a kept row's origin after serde drops its
/// request context; in-session private context and ordinary rows keep their own behavior.
#[test]
fn private_video_cookie_policy_survives_a_restart() {
    let page: url::Url = "https://videos.test/watch".parse().unwrap();
    for private in [false, true] {
        let mut item = crate::model::Item::new(1, page.clone(), PathBuf::from("Clip.mp4"));
        item.video = Some(crate::model::VideoSpec {
            selector: "best".into(),
            subs: Default::default(),
            parts: vec![],
            named: false,
            chapter_files: vec![],
            duration: None,
            part: None,
        });
        item.private_window = private;
        item.context.private = private;
        item.context.cookies = Some("sid=private-secret".into());
        let saved = serde_json::to_string(&item).unwrap();
        assert!(!saved.contains("private-secret"));
        let reloaded: crate::model::Item = serde_json::from_str(&saved).unwrap();
        assert!(!reloaded.context.private);
        assert!(reloaded.context.cookies.is_none());
        let browser = from_item(&reloaded);
        assert_eq!(browser.private, private);
        let (args, file) = browser.args(page.as_str()).unwrap();
        assert!(file.is_none());
        assert_eq!(
            args.iter().any(|a| a == "--no-cookies-from-browser"),
            private
        );
        if private {
            let cmd =
                cdm_tools::proc::ytdlp(std::path::Path::new("yt-dlp"), &[], &args, page.as_str())
                    .unwrap();
            assert!(!cmd.get_args().any(|a| a == "--cookies-from-browser"));
            assert!(!cdm_tools::proc::has_cookies(&args));
        } else {
            assert!(args.is_empty(), "normal rows still allow Options' fallback");
        }
    }
    let mut item = crate::model::Item::new(2, page.clone(), PathBuf::from("Clip.mp4"));
    item.context.private = true;
    assert!(
        !item.private_window,
        "also protect a memory-only private context"
    );
    assert!(
        from_item(&item)
            .args(page.as_str())
            .unwrap()
            .0
            .contains(&"--no-cookies-from-browser".into())
    );
    item.context.cookies = Some("sid=private".into());
    let browser = from_item(&item);
    let (args, file) = browser.args(page.as_str()).unwrap();
    assert!(file.is_some());
    assert!(args.contains(&"--cookies".into()));
    assert!(!args.contains(&"--no-cookies-from-browser".into()));
    assert!(
        from_browser(&item.context).private,
        "fresh private look-ups too"
    );
}

#[test]
fn a_private_video_authentication_error_explains_its_cookie_policy() {
    let refusal = "ERROR: Private video. Sign in to watch.";
    let browser = cdm_tools::proc::FromBrowser {
        private: true,
        ..Default::default()
    };
    let message = request_error(refusal, &browser);
    assert!(message.starts_with(refusal), "{message}");
    assert!(message.contains("Private-window downloads do not use Cookies for video sites"));
    assert!(message.contains("private window"));
    assert!(!request_error(refusal, &Default::default()).contains("Private-window downloads"));
    assert_eq!(private_auth_error("HTTP Error 500"), None);
}

/// #359: a Dailymotion player embedded in another site is looked up at the video's own page,
/// without that site as its Referer (Dailymotion answers 403); any other page keeps it.
#[test]
fn an_embedded_player_taken_to_its_page_drops_the_embedding_sites_referer() {
    let from = |page: &str| {
        let context = cdm_ipc::Command {
            referer: Some("https://news.test/article".into()),
            ..Default::default()
        };
        VideoDialog::for_page(PathBuf::from("v"), page, context)
    };
    let embed = from("https://geo.dailymotion.com/player/x1abc.html?video=x9xyz12");
    assert_eq!(embed.page, "https://www.dailymotion.com/video/x9xyz12");
    assert_eq!(embed.context().referer, None);
    let plain = from("https://player.vimeo.test/video/1");
    assert_eq!(
        plain.context().referer.as_deref(),
        Some("https://news.test/article")
    );
}

/// #317: Cloudflare's check in plain words, saying what to try for each kind of cookies had.
#[test]
fn a_bot_check_says_what_to_try() {
    let check = "yt-dlp failed: [generic] Got HTTP Error 403 caused by Cloudflare anti-bot challenge; try again with --extractor-args \"generic:impersonate\"";
    let none = lookup_error(check, false);
    assert!(none.contains("bot check"), "{none}");
    assert!(none.contains("Download video button"), "{none}");
    let sent = lookup_error(check, true);
    assert!(sent.contains("even with your browser's cookies"), "{sent}");
    assert_eq!(
        lookup_error("yt-dlp failed: Video unavailable", false),
        "yt-dlp failed: Video unavailable"
    );
}

/// #955: a certificate trusted neither by yt-dlp nor by the computer (asked again with its
/// certificates) says what reads HTTPS on the way; an expired one stays yt-dlp's own words.
#[test]
fn an_untrusted_certificate_says_what_may_be_in_the_way() {
    let untrusted = "yt-dlp failed: [youtube] X6ek6j1gTQA: Unable to download API page: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: unable to get local issuer certificate (_ssl.c:1085) (caused by CertificateVerifyError('[SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: unable to get local issuer certificate (_ssl.c:1085)'))";
    let said = lookup_error(untrusted, false);
    assert!(said.contains("antivirus's web filter"), "{said}");
    let expired = "yt-dlp failed: [generic] Unable to download webpage: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: certificate has expired (_ssl.c:1006)";
    assert_eq!(lookup_error(expired, false), expired);
}

/// #229: yt-dlp's sign-in refusal in CDM's words, saying which cookies it had.
#[test]
fn sign_in_errors_in_plain_words() {
    let bot = "yt-dlp failed: [youtube] A1WG3x-Ebpk: Sign in to confirm you're not a bot. Use --cookies-from-browser or --cookies for the authentication.";
    assert!(lookup_error(bot, false).contains("needs you to be signed in"));
    assert!(lookup_error(bot, true).contains("even with your browser's cookies"));
}

fn sub(code: &str, automatic: bool) -> SubChoice {
    SubChoice {
        code: code.into(),
        name: code.into(),
        automatic,
    }
}

fn want(langs: &[&str], automatic: bool) -> Subs {
    Subs {
        langs: langs.iter().map(|l| l.to_string()).collect(),
        automatic,
        embed: false,
    }
}

/// The Subtitles list (#68): None, All the uploader's when they gave two or more, then each
/// language, the automatic ones marked.
#[test]
fn subtitle_list_entries() {
    let subs = [sub("de", false), sub("fr", false), sub("en", true)];
    assert_eq!(
        sub_items(&subs, true),
        ["None", "All the uploader's", "de", "fr", "en, automatic"]
    );
    assert_eq!(sub_items(&subs[2..], true), ["None", "en, automatic"]);
    assert_eq!(sub_items(&[], true), ["None on this page"]);
    assert_eq!(sub_items(&[], false), ["None"]);
}

/// The last video's choice finds its place in the next video's list: the same language
/// (the uploader's first), a variant of it, every uploader's again, or none.
#[test]
fn the_last_choice_is_offered_again() {
    let subs = [sub("de", false), sub("pt-BR", false), sub("en", true)];
    assert_eq!(pick_for(&subs, &Subs::default()), 0);
    assert_eq!(pick_for(&subs, &want(&[ALL_UPLOADERS], false)), 1);
    assert_eq!(pick_for(&subs, &want(&["de"], false)), 2);
    assert_eq!(pick_for(&subs, &want(&["pt"], false)), 3, "pt for pt-BR");
    assert_eq!(
        pick_for(&subs, &want(&["en"], false)),
        4,
        "the automatic one"
    );
    assert_eq!(pick_for(&subs, &want(&["ja"], false)), 0);
    // One uploader's language only: "all" stands for it.
    let one = [sub("fr", false), sub("en", true)];
    assert_eq!(pick_for(&one, &want(&[ALL_UPLOADERS], false)), 1);
}

/// Each entry stands for what yt-dlp is asked.
#[test]
fn entries_ask_for_their_subtitles() {
    let mut d = VideoDialog::blank(PathBuf::from("."));
    d.subs = vec![sub("de", false), sub("fr", false), sub("en-orig", true)];
    d.embed = true;
    let mut at = |i: usize| {
        d.sub_pick = i;
        d.chosen_subs()
    };
    assert!(at(0).langs.is_empty());
    assert_eq!(at(1).langs, [ALL_UPLOADERS]);
    assert_eq!(at(3).langs, ["fr"]);
    let auto = at(4);
    assert_eq!(auto.langs, ["en-orig"]);
    assert!(auto.automatic && auto.embed);
}

/// #345: a stream the browser's button sent (its manifest, which yt-dlp names after its
/// address) is saved under the title of the page that played it; a video yt-dlp titled
/// itself keeps yt-dlp's title.
#[test]
fn a_streams_file_is_named_after_its_page() {
    const STREAM: &str = r#"{"title": "master", "formats": [
        {"format_id": "hls-720", "ext": "mp4", "height": 720, "vcodec": "avc1", "acodec": "mp4a"}]}"#;
    let video = || cdm_tools::resolve::parse(STREAM.as_bytes()).unwrap();
    let src = "https://cdn.test/v/hls/master.m3u8";
    let context = cdm_ipc::Command {
        video_page: Some(src.into()),
        video_title: Some("A talk: about download managers? ".into()),
        ..Default::default()
    };
    let mut d = VideoDialog::for_page(PathBuf::from("."), src, context.clone());
    d.set_video(video());
    assert_eq!(d.name, "A talk_ about download managers_.mp4");
    // No page title came (an older extension, or a page yt-dlp read itself): yt-dlp's.
    let mut d = VideoDialog::for_page(PathBuf::from("."), src, Default::default());
    d.set_video(video());
    assert_eq!(d.name, "master.mp4");
    // The address edited: the browser's title is not for it.
    let mut d = VideoDialog::for_page(PathBuf::from("."), src, context.clone());
    d.page = "https://cdn.test/other/index.m3u8".into();
    d.set_video(video());
    assert_eq!(d.name, "master.mp4");
    // A page yt-dlp read itself: its title, not the browser's.
    const TITLED: &str = r#"{"title": "Its own title", "formats": [
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a"}]}"#;
    let page = "https://videos.test/watch?v=1";
    let mut d = VideoDialog::for_page(PathBuf::from("."), page, context);
    d.set_video(cdm_tools::resolve::parse(TITLED.as_bytes()).unwrap());
    assert_eq!(d.name, "Its own title.mp4");
}

/// The browser's quality menu adds its choice as this window would, untouched: the same
/// file name, and the subtitles it preselects from the last video's choice.
#[test]
fn the_quality_menu_adds_what_the_window_would() {
    const TALK: &str = r#"{"title": "A talk: in Lisbon", "language": "en", "duration": 60, "formats": [
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 29000000},
        {"format_id": "43", "ext": "webm", "height": 480, "vcodec": "vp8", "acodec": "vorbis"},
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "filesize": 61000000}],
        "subtitles": {"de": [{"name": "German"}], "fr": [{"name": "French"}]}}"#;
    let v = cdm_tools::resolve::parse(TALK.as_bytes()).unwrap();
    let page = "https://videos.test/talk";
    let with_title = cdm_ipc::Command {
        video_page: Some(page.into()),
        video_title: Some(" The page's title ".into()),
        ..Default::default()
    };
    let embed = |mut s: Subs| {
        s.embed = true;
        s
    };
    for merge in [false, true] {
        let choices = cdm_tools::resolve::choices(&v, merge);
        assert!(choices.len() >= 2);
        for context in [cdm_ipc::Command::default(), with_title.clone()] {
            for pref in [
                Subs::default(),
                want(&["de"], false),
                embed(want(&["fr"], false)),
                want(&["ja"], false),
                embed(want(&[ALL_UPLOADERS], false)),
            ] {
                let mut d = VideoDialog::for_page(PathBuf::from("."), page, context.clone())
                    .with_subs(pref.clone());
                // As set_video leaves it, with or without ffmpeg (not this computer's):
                // yt-dlp's title is the page's own, which no browser title replaces.
                assert_eq!(page_title(&context, &v, page), None);
                d.video = Some((v.clone(), choices.clone()));
                d.subs = cdm_tools::resolve::sub_choices(&v, "en");
                d.sub_pick = pick_for(&d.subs, &d.pref);
                for (i, c) in choices.iter().enumerate() {
                    d.chosen = i;
                    d.name_from_choice();
                    assert_eq!(
                        subs_for_choice(c, &d.chosen_subs()),
                        default_subs(&v, c, &pref),
                        "{pref:?} {c:?}"
                    );
                    assert_eq!(d.name, file_name(&v.title, c));
                }
            }
        }
    }
    let choices = cdm_tools::resolve::choices(&v, false);
    let mp4 = choices.iter().find(|c| c.ext == "mp4").unwrap();
    let webm = choices.iter().find(|c| c.ext == "webm").unwrap();
    let audio = choices
        .iter()
        .find(|c| cdm_tools::resolve::is_audio(c))
        .unwrap();
    assert_eq!(default_subs(&v, mp4, &want(&["de"], false)).langs, ["de"]);
    let fr = default_subs(&v, webm, &embed(want(&["fr"], false)));
    assert_eq!(fr.langs, ["fr"]);
    assert!(!fr.embed, "a WebM can't hold them: beside it");
    assert!(default_subs(&v, mp4, &embed(want(&["fr"], false))).embed);
    assert!(
        default_subs(&v, audio, &want(&["de"], false))
            .langs
            .is_empty(),
        "none with the sound alone"
    );
    assert!(
        default_subs(&v, mp4, &want(&["ja"], false))
            .langs
            .is_empty(),
        "not on this page: none"
    );
    assert_eq!(file_name(&v.title, mp4), "A talk_ in Lisbon.mp4");
    // Named after its address (`talk`): the page's title, trimmed (#345).
    let hashed = Video {
        title: "talk".into(),
        ..v.clone()
    };
    assert_eq!(
        page_title(&with_title, &hashed, page),
        Some("The page's title")
    );
    assert_eq!(
        page_title(&cdm_ipc::Command::default(), &hashed, page),
        None
    );
}

/// #1351: a player embedded in a frame of another site's page (VOE's on an episode's page),
/// which yt-dlp has no reader for: its generic reader names the video by the frame's own
/// title, and the tab's names it instead. A site's reader's title (YouTube's, in an
/// article's frame) stays.
#[test]
fn an_embedded_player_yt_dlp_reads_generically_is_named_by_the_tabs_title() {
    let frame = "https://player.test/e/dzA1YmtiODgyWDhCQi9NMW85K1Nq";
    let answer = |key: &str| {
        format!(
            r#"{{"title": "Watch file.mp4 - VOE | Content Delivery Network (CDN) & Video Cloud",
                "extractor_key": "{key}",
                "formats": [{{"format_id": "0", "ext": "mp4", "url": "https://cdn.test/v.mp4"}}]}}"#
        )
    };
    let context = cdm_ipc::Command {
        video_title: Some("Renegade Immortal Episodio 167 Sub Español".into()),
        ..Default::default()
    };
    let generic = cdm_tools::resolve::parse(answer("Generic").as_bytes()).unwrap();
    assert!(generic.page_titled);
    let title = page_title(&context, &generic, frame).unwrap();
    assert_eq!(title, "Renegade Immortal Episodio 167 Sub Español");
    let mp4 = Choice {
        ext: "mp4".into(),
        ..Default::default()
    };
    assert_eq!(
        file_name(title, &mp4),
        "Renegade Immortal Episodio 167 Sub Español.mp4"
    );
    // A page's plain `<video>` in the frame: yt-dlp's HTML5 reader, the page's title too.
    let html5 = cdm_tools::resolve::parse(answer("HTML5MediaEmbed").as_bytes()).unwrap();
    assert_eq!(
        page_title(&context, &html5, frame),
        Some("Renegade Immortal Episodio 167 Sub Español")
    );
    // Nothing from the browser: yt-dlp's title stays.
    assert_eq!(
        page_title(&cdm_ipc::Command::default(), &generic, frame),
        None
    );
    // A site yt-dlp has a reader for: its title stays.
    let known = cdm_tools::resolve::parse(answer("Youtube").as_bytes()).unwrap();
    assert!(!known.page_titled);
    assert_eq!(page_title(&context, &known, frame), None);
}

/// #622: a Dropbox page is titled with the file's name, extension and all; the video named
/// by it got the choice's extension once more (`Episode 31.mp4.mp4`).
#[test]
fn a_page_titled_with_the_file_name_names_it_once() {
    let page = "https://www.dropbox.com/s/abc/Episode%2031.mp4?dl=0";
    let v = Video {
        title: "Episode 31".into(),
        duration: None,
        formats: Vec::new(),
        subtitles: Vec::new(),
        automatic: Vec::new(),
        language: None,
        direct: false,
        needs_js_runtime: false,
        page_titled: false,
        picked: Vec::new(),
    };
    let mp4 = Choice {
        ext: "mp4".into(),
        ..Default::default()
    };
    for (title, want) in [
        ("Episode 31.mp4", "Episode 31"),
        (" Episode 31.MKV ", "Episode 31"),
        ("Episode 31.m4a", "Episode 31"),
        // Not a media file's extension: a title as it is.
        ("Episode 31. The end", "Episode 31. The end"),
        ("Report v2.0", "Report v2.0"),
        (".mp4", ".mp4"),
    ] {
        let context = cdm_ipc::Command {
            video_title: Some(title.into()),
            ..Default::default()
        };
        let got = page_title(&context, &v, page).unwrap();
        assert_eq!(got, want, "{title}");
        if want == "Episode 31" {
            assert_eq!(file_name(got, &mp4), "Episode 31.mp4");
        }
    }
}

/// A film whose video plays in another site's player, in a frame (Vimeo's on a film site),
/// as a browser saw it (`tests/data/embedded-player-title.json`): yt-dlp knows the stream
/// the button sends only by its address (`playlist`), and the title the extension sends
/// with it (the tab's, without the site's name: tools/extension/test.mjs) names the video
/// in the window and its file. It was the player frame's own, "Before The - Short Film from
/// Justin Barry on Vimeo".
#[test]
fn a_stream_from_an_embedded_player_is_named_by_the_pages_title() {
    let film: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/data/embedded-player-title.json"
    ))
    .unwrap();
    let text = |k: &str| film[k].as_str().unwrap().to_owned();
    let v = cdm_tools::resolve::parse(film["ytdlp"].to_string().as_bytes()).unwrap();
    assert_eq!(v.title, "playlist");
    let context = cdm_ipc::Command {
        video_title: Some(text("sent")),
        ..Default::default()
    };
    let title = page_title(&context, &v, &text("stream")).unwrap();
    assert_eq!(title, text("sent"));
    let best = &cdm_tools::resolve::choices(&v, true)[0];
    assert_eq!(best.height, Some(2160));
    assert_eq!(file_name(title, best), text("file"));
}

/// #661: a page's address from the clipboard comes a frame or more after the window opens:
/// it fills an empty box only, and only with a web address.
#[test]
fn the_clipboard_fills_only_an_empty_page_box() {
    let (video, _) = dirs();
    let mut d = VideoDialog::blank(video.clone());
    d.fill_from_clipboard(
        " https://video.example/talk 
",
    );
    assert_eq!(d.page, "https://video.example/talk");
    d.fill_from_clipboard("https://video.example/other");
    assert_eq!(
        d.page, "https://video.example/talk",
        "not over what is there"
    );
    let mut d = VideoDialog::blank(video);
    d.fill_from_clipboard("ftp://files.example/a.mp4");
    assert_eq!(d.page, "");
}

/// The Video and Music categories' folders (not made: only their names are compared).
fn dirs() -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join("cdm-611");
    (base.join("Video"), base.join("Music"))
}

/// Download video as the app opens it, a video with a sound-only choice and video ones
/// looked up, without yt-dlp or ffmpeg.
fn looked_up() -> VideoDialog {
    const SAMPLE: &str = r#"{"title": "A talk", "duration": 60, "formats": [
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 2900},
        {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "filesize": 6100}]}"#;
    let (video, _) = dirs();
    let mut d = VideoDialog::for_page(video, "https://video.example/talk", Default::default());
    // No helpers looked for on this computer: no merged qualities.
    d.tools = Some((None, None, None));
    d.looked_up = d.page.clone();
    d.set_video(cdm_tools::resolve::parse(SAMPLE.as_bytes()).unwrap());
    d
}

/// The choices' rows: (a sound-only one, a video one).
fn rows(d: &VideoDialog) -> (usize, usize) {
    let choices = &d.video.as_ref().unwrap().1;
    let sound = choices.iter().position(cdm_tools::resolve::is_audio);
    let video = choices
        .iter()
        .position(|c| !cdm_tools::resolve::is_audio(c));
    (sound.unwrap(), video.unwrap())
}

/// A row clicked in the choices list, as the list does it.
fn choose(d: &mut VideoDialog, row: usize) {
    d.chosen = row;
    d.name_from_choice();
}

/// #1662: Part ticked, its times typed: the download is that part (its share of the size,
/// no subtitles), File name says it and follows the times while it is CDM's, and goes back
/// with Part; a name typed stays. Times that can't be hold Download now.
#[test]
fn a_part_is_added_with_its_name_and_size() {
    let mut d = looked_up();
    let (_, video) = rows(&d);
    choose(&mut d, video);
    assert_eq!((d.part_from.as_str(), d.part_to.as_str()), ("0:00", "1:00"));
    assert_eq!(d.part(), Ok(None));
    d.show_part("0:15", "0:45", true);
    assert_eq!(d.name, "A talk (15s-45s).mp4");
    let Some(VideoOut::One(add)) = d.added() else {
        panic!("a video is added")
    };
    assert_eq!(
        add.part,
        Some(cdm_tools::part::Part {
            from: 15,
            to: 45,
            exact: true
        })
    );
    assert_eq!(add.size, Some(3050), "half of 6100");
    assert!(!add.named, "CDM's name, with the part's words");
    assert!(add.subs.langs.is_empty());
    assert!(add.dest.ends_with("A talk (15s-45s).mp4"));
    // The times change: the name follows.
    d.part_to = "0:50".into();
    d.name_for_part();
    assert_eq!(d.name, "A talk (15s-50s).mp4");
    // Times that can't be: nothing added, the name waits.
    d.part_to = "0:10".into();
    d.name_for_part();
    assert_eq!(d.part(), Err(cdm_tools::part::Problem::Backwards));
    assert!(d.added().is_none());
    assert_eq!(d.name, "A talk (15s-50s).mp4");
    d.part_to = "1:01".into();
    assert_eq!(d.part(), Err(cdm_tools::part::Problem::PastEnd(60)));
    d.part_from = "0:00".into();
    d.part_to = "1:00".into();
    assert_eq!(d.part(), Err(cdm_tools::part::Problem::Whole));
    // Untick: the whole video's name again.
    d.part_on = false;
    d.name_for_part();
    assert_eq!(d.name, "A talk.mp4");
    // A name typed is kept as typed.
    d.part_on = true;
    d.name = "Mine.mp4".into();
    d.part_from = "0:20".into();
    d.name_for_part();
    assert_eq!(d.name, "Mine.mp4");
}

/// #2201: the download chosen after Look up starts from that look-up (its first run doesn't
/// read the page again), for the choice made; not once the address is edited, nor for a part.
#[test]
fn the_download_starts_from_the_windows_look_up() {
    let mut d = looked_up();
    let slot = InfoSlot::new(std::time::Instant::now());
    d.info = Some(slot.clone());
    let (_, video) = rows(&d);
    choose(&mut d, video);
    let chosen = d.video.as_ref().unwrap().1[d.chosen].clone();
    let Some(VideoOut::One(add)) = d.added() else {
        panic!("a video is added")
    };
    let pre = add.preloaded.expect("the look-up goes with the download");
    assert_eq!(pre.selector, chosen.selector);
    assert_eq!(pre.label, chosen.label);
    assert!(
        pre.slot.pending(),
        "the window's own look-up, still pending here"
    );
    drop(slot);
    // A part reads the page itself.
    d.show_part("0:15", "0:45", true);
    let Some(VideoOut::One(add)) = d.added() else {
        panic!("a part is added")
    };
    assert!(add.preloaded.is_none());
    d.part_on = false;
    // An address edited since the look-up: its own look-up when it starts.
    d.page = "https://video.example/other".into();
    if let Some(VideoOut::One(add)) = d.added() {
        assert!(add.preloaded.is_none());
    }
}

/// #1662: the browser's "Download a part from here...": Part ticked, From where the player
/// was, To the end.
#[test]
fn the_browsers_part_starts_where_the_player_was() {
    let cmd = cdm_ipc::Command {
        video_part_from: Some(20),
        ..Default::default()
    };
    let (video, _) = dirs();
    let mut d = VideoDialog::for_page(video, "https://video.example/talk", cmd);
    d.tools = Some((None, None, None));
    d.looked_up = d.page.clone();
    d.set_video(
        cdm_tools::resolve::parse(
            br#"{"title": "A talk", "duration": 60, "formats": [
            {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "filesize": 6100}]}"#,
        )
        .unwrap(),
    );
    assert!(d.part_on);
    assert_eq!((d.part_from.as_str(), d.part_to.as_str()), ("0:20", "1:00"));
    assert_eq!(d.name, "A talk (20s-1m00s).mp4");
}

/// #1076: the video a page declares is what the download keeps (its address, the page as its
/// Referer, the browser's User-Agent, not the page's Cookie header), so the download's own
/// look-up, when it starts, finds that one again; until the address is edited.
#[test]
fn a_declared_video_is_added_at_its_own_address() {
    let page = "https://films.example/films/before";
    let mut d = looked_up();
    d.page = page.into();
    d.from_browser = page.into();
    d.looked_up = page.into();
    d.context = cdm_ipc::Command {
        user_agent: Some("UA".into()),
        cookies: Some("session=1".into()),
        referer: Some("https://search.example/".into()),
        ..Default::default()
    };
    d.declared = Some(Declared {
        address: "https://player.vimeo.com/video/1244858801".into(),
        page: page.into(),
        name: Some("Before".into()),
    });
    let added = |d: &VideoDialog| match d.added() {
        Some(VideoOut::One(add)) => add,
        _ => panic!("a video is added"),
    };
    let add = added(&d);
    assert_eq!(
        add.page.as_str(),
        "https://player.vimeo.com/video/1244858801"
    );
    assert_eq!(add.context.referer.as_deref(), Some(page));
    assert_eq!(add.context.user_agent.as_deref(), Some("UA"));
    assert_eq!(add.context.cookies, None);
    // An address edited since: that address, as typed.
    d.page = "https://films.example/films/other".into();
    let add = added(&d);
    assert_eq!(add.page.as_str(), "https://films.example/films/other");
    assert_eq!(add.context.referer, None);
}

/// #1439: the most compatible choice is said in the user's language, its height as data.
#[test]
fn the_most_compatible_choice_is_labelled() {
    let l = choice_label("Most compatible (H.264 + AAC) · 1080p");
    assert!(l.starts_with("Most compatible (H.264 + AAC) · "), "{l}");
    assert!(l.contains("1080p") && !l.contains("·  "), "{l}");
    // The sample's list has it second, picked by its name for the screenshots.
    let mut d = VideoDialog::blank(PathBuf::from("."));
    // ffmpeg there (never looked for on this computer): the merged qualities.
    let ffmpeg = cdm_tools::Installed {
        version: "test".into(),
        exe: PathBuf::from("ffmpeg"),
    };
    d.tools = Some((None, None, Some(ffmpeg)));
    d.show_sample();
    d.pick("most");
    let (_, choices) = d.video.as_ref().unwrap();
    assert_eq!(d.chosen, 1);
    assert_eq!(choices[1].label, "Most compatible (H.264 + AAC) · 1080p");
    assert!(choices[1].selector.starts_with("299+140/"));
}

/// #1961: a video whose sound comes in several languages has a Sound row, Options' language
/// chosen when it has it; another language chosen keeps the line chosen, in that language.
#[test]
fn a_dubbed_video_offers_its_languages() {
    let mut d = VideoDialog::blank(PathBuf::from("."));
    let ffmpeg = cdm_tools::Installed {
        version: "test".into(),
        exe: PathBuf::from("ffmpeg"),
    };
    d.tools = Some((None, None, Some(ffmpeg)));
    d.show_sample_dubbed();
    let codes: Vec<&str> = d.sound_langs.iter().map(|l| l.code.as_str()).collect();
    assert_eq!(codes, ["en", "ar", "de", "es"]);
    assert!(d.has_sound_row());
    assert_eq!(d.sound_code(), Some("en"));
    d.pick("audio only original m4a");
    d.pick_sound("de");
    let (_, choices) = d.video.as_ref().unwrap();
    let c = &choices[d.chosen];
    assert_eq!(c.label, "Audio only original M4A");
    assert_eq!(c.selector, "140-1/ba[language=de]/ba");
    assert_eq!(c.language.as_deref(), Some("de"));
    // What Download now adds takes that language's sound.
    let Some(VideoOut::One(add)) = d.added() else {
        panic!("one video")
    };
    assert_eq!(add.selector, "140-1/ba[language=de]/ba");
    // A video in one language: no Sound row, as before.
    d.show_sample();
    assert!(d.sound_langs.is_empty());
    assert!(!d.has_sound_row());
}

/// #1102: a typed name too long for its folder (with the files saved beside it while it
/// downloads) holds Download now as it is typed, not failing once started; shortened, it goes.
#[test]
fn a_typed_name_too_long_holds_download_now() {
    let mut d = looked_up();
    let (_, video) = rows(&d);
    choose(&mut d, video);
    assert!(d.name_problem().is_none());
    d.name = format!("{}.mp4", "x".repeat(240));
    assert!(d.name_problem().is_some());
    d.name = format!("{}.mp4", "x".repeat(100));
    assert!(d.name_problem().is_none());
}

#[test]
fn subtitles_only_saves_the_chosen_subtitles_alone() {
    let mut d = VideoDialog::new(PathBuf::from("."));
    d.show_sample();
    d.pick("subtitles only");
    assert!(d.subtitles_only(), "offered when the video has subtitles");
    d.part_on = true;
    d.sub_pick = 0;
    assert!(d.subtitles_problem().is_some(), "none chosen yet");
    d.sub_pick = 2;
    assert!(d.subtitles_problem().is_none());
    assert!(matches!(d.part(), Ok(None)));
    let Some(VideoOut::One(add)) = d.added() else {
        panic!("one download")
    };
    assert_eq!(add.selector, cdm_tools::resolve::SUBS_ONLY);
    assert_eq!(add.subs.langs.len(), 1);
    assert!(!add.subs.embed);
    assert_eq!(add.dest.extension().unwrap(), "srt");
}
