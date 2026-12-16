use super::*;

/// The toolbar button's list (#1496): the question within bounds, as the app reads it, and
/// never one that would bring an older app's window up.
#[test]
fn the_download_lists_question_is_bounded() {
    let ask: Message = serde_json::from_str(&format!(
        r#"{{"recent": {{"filter": "sideways", "search": "  {}  ", "limit": 100000, "have": ["zip", "", "{}"], "px": 400}}}}"#,
        "é".repeat(300),
        "k".repeat(41)
    ))
    .unwrap();
    let cmd = recent_command(ask.recent.as_ref().unwrap());
    let r = cmd.recent.as_ref().unwrap();
    assert_eq!(r.filter, "all");
    assert_eq!(r.search.chars().count(), SEARCH_MAX);
    assert_eq!(r.limit, cdm_ipc::RECENT_MAX);
    assert_eq!(r.have, ["zip"]);
    assert_eq!(r.px, 64);
    assert!(cmd.startup && cmd.wants_reply());
    let small = recent_command(&cdm_ipc::RecentAsk {
        filter: "failed".into(),
        px: 1,
        ..Default::default()
    });
    assert_eq!(small.recent.as_ref().unwrap().filter, "failed");
    assert_eq!(small.recent.unwrap().px, 16);
}

/// The app's answers to the list and its buttons, and what their absence means: never a
/// `why` (the extension would take the browser for not connected), the app's state instead.
#[test]
fn the_download_lists_answers() {
    use cdm_ipc::SendError;
    let list = r#"{"downloads":[{"id":3,"file":"a.zip","url":"https://x/a.zip","path":"C:\\d\\a.zip","status":"Complete","size":5,"downloaded":5,"speed":0,"added":null,"category":"Compressed","exists":true,"icon":"zip"}],"counts":{"all":1,"running":0,"done":1,"failed":0},"running":0,"speed":0,"icons":{"zip":"data:image/png;base64,AA=="},"share":true}"#;
    let r = recent_reply(Ok(list.into()));
    assert!(r.ok && r.app_state.is_none() && r.why.is_none());
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["recent"]["downloads"][0]["exists"], true);
    assert_eq!(json["recent"]["icons"]["zip"], "data:image/png;base64,AA==");
    assert_eq!(json["recent"]["share"], true);
    for (got, state) in [
        (Err(SendError::NotRunning("x".into())), "off"),
        (Ok("ok".to_owned()), "old"),
        (Ok("timeout".to_owned()), "busy"),
        (Ok("denied".to_owned()), "old"),
        (
            Ok(r#"{"error":"no such download","code":"gone"}"#.to_owned()),
            "old",
        ),
    ] {
        let r = recent_reply(got);
        assert!(!r.ok && r.why.is_none() && r.recent.is_none());
        assert_eq!(r.app_state, Some(state));
        let r = act_reply(match state {
            "off" => Err(SendError::NotRunning("x".into())),
            "busy" => Ok("timeout".into()),
            _ => Ok("ok".into()),
        });
        assert_eq!((r.ok, r.app_state), (false, Some(state)));
    }
    let done = act_reply(Ok(r#"{"done":true}"#.into()));
    assert!(done.ok && done.act.as_ref().unwrap().done);
    let missing = act_reply(Ok(r#"{"done":false,"why":"missing"}"#.into()));
    assert!(!missing.ok && missing.app_state.is_none() && missing.why.is_none());
    assert_eq!(missing.act.unwrap().why.as_deref(), Some("missing"));
    // An action the list doesn't have is refused here, the app never asked.
    let odd = recent_act(
        &cdm_ipc::RecentAct {
            act: "format-disk".into(),
            id: 1,
        },
        "Chrome",
    );
    assert_eq!(odd.why, Some("refused"));
}

/// The messages reach the list's code, not the download path (which would refuse them for
/// having no address).
#[test]
fn the_download_lists_messages_are_read() {
    let m: Message =
        serde_json::from_str(r#"{"downloadAct": {"act": "open", "id": 7}, "v": "0.5.0"}"#).unwrap();
    assert_eq!(
        m.download_act,
        Some(cdm_ipc::RecentAct {
            act: "open".into(),
            id: 7
        })
    );
    let m: Message = serde_json::from_str(r#"{"recent": {"limit": 5}}"#).unwrap();
    assert_eq!(m.recent.unwrap().limit, 5);
}

/// The store's extension and the one loaded unpacked connect and are served, and no other: the
/// manifest's allowed_origins and the host's own caller check agree.
#[test]
fn the_store_and_unpacked_extensions_are_the_ones_allowed() {
    let manifest = chromium_manifest(&this_program().unwrap());
    for id in [
        "hjgmhnockeogapagnokmmfeamghhjkgf",
        "oogbclbbninliongijffeeggalppliok",
    ] {
        let o = format!("chrome-extension://{id}/");
        assert!(
            manifest["allowed_origins"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(o)),
            "{manifest}"
        );
        assert!(our_caller(&[o]));
    }
    assert!(!our_caller(&[
        "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/".into()
    ]));
}

#[test]
fn web_and_ftp_links_are_downloadable() {
    assert!(downloadable("https://x.org/a.zip") && downloadable("FTP://x.org/a.iso"));
    assert!(downloadable("ftps://x/a") && downloadable("ftpes://x/a"));
    assert!(!downloadable("file:///C:/a") && !downloadable("javascript:alert(1)"));
}

#[test]
fn magnet_links_require_explicit_request() {
    let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x";
    assert!(is_magnet(magnet));
    assert!(is_magnet("MAGNET:?xt=urn:btih:abc"));
    assert!(!is_magnet("magnet:") && !is_magnet("magnet:abc"));
    assert!(!is_magnet("https://x.org/a.torrent") && !is_magnet(""));
    assert!(!downloadable(magnet));
    let rules = cdm_ipc::capture::CaptureRules::default();
    let implicit = Message {
        url: magnet.into(),
        ..Default::default()
    };
    let r = answer(implicit, &rules);
    assert!(!r.ok && r.why == Some("refused"));
}

#[test]
fn only_our_extension_in_either_browser() {
    let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    for id in chromium_ids() {
        assert!(our_caller(&s(&[&format!("chrome-extension://{id}/")])));
    }
    assert!(!our_caller(&s(&["chrome-extension://someoneelse/"])));
    assert!(!our_caller(&s(&[r"C:\x\host.json", "evil@example.com"])));
    assert!(!our_caller(&[]));
}

#[test]
fn options_decide_what_is_taken() {
    let mut rules = cdm_ipc::capture::CaptureRules::default();
    let ua = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36";
    let msg = |url: &str, name: &str| Message {
        url: url.into(),
        filename: Some(name.into()),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    // The browser off in Options.
    rules.browsers = vec![("Google Chrome".into(), false)];
    let r = answer(
        msg(
            "https://example.com/a.zip",
            "C:\\Users\\u\\Downloads\\a.zip",
        ),
        &rules,
    );
    assert!(!r.ok && r.error.unwrap().contains("Browser"));
    // The rules themselves.
    let r = answer(
        Message {
            rules: true,
            ..Default::default()
        },
        &rules,
    );
    assert!(r.ok && r.capture == Some(true));
    assert_eq!(file_name_of(&msg("https://x.org/f/b.rar?x=1", "")), "b.rar");
    // Right-click → Download with Custom Download Manager: any link, whatever Options say.
    let mut page = msg("https://example.com/page.html", "");
    assert!(verdict(&page, &rules).is_err());
    page.explicit = true;
    assert!(verdict(&page, &rules).is_ok());
    rules.advanced_integration = false;
    assert!(verdict(&page, &rules).is_ok());
}

#[test]
fn the_video_button_asks_the_rules() {
    let ua = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36";
    let mut rules = cdm_ipc::capture::CaptureRules {
        video_panel_sites: "*.quiet.test".into(),
        ..Default::default()
    };
    let ask = |page: &str| Message {
        panel: true,
        url: page.into(),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    assert!(answer(ask("https://videos.test/watch"), &rules).ok);
    assert!(!answer(ask("https://www.quiet.test/watch"), &rules).ok);
    // #532: a player embedded from another site, in a tab on a listed site.
    let embedded = Message {
        referrer: Some("https://www.quiet.test/post".into()),
        ..ask("https://videos.test/embed/1")
    };
    assert!(!answer(embedded, &rules).ok);
    rules.video_panel = false;
    assert!(!answer(ask("https://videos.test/watch"), &rules).ok);
    // Clicked where it's off (the page was open before the change): refused, nothing sent.
    let click = Message {
        video: true,
        url: "https://videos.test/watch".into(),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    let r = answer(click, &rules);
    assert!(!r.ok && r.error.unwrap().contains("off"));
    // The toolbar button's media list asks for a stream explicitly (#38): taken wherever the
    // button is off, the manifest fetched as from its page with the cookies its server gets.
    let listed = Message {
        video: true,
        explicit: true,
        url: "https://www.quiet.test/watch".into(),
        src: Some("https://cdn.test/v/master.m3u8?t=1".into()),
        title: Some("A talk about download managers".into()),
        cookies: Some("cdn=1".into()),
        cookie_jar: vec![cdm_ipc::BrowserCookie {
            name: "cdn".into(),
            value: "1".into(),
            domain: ".cdn.test".into(),
            path: "/".into(),
            ..Default::default()
        }],
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    let cmd = video_command(&listed, &rules, browser(&listed)).unwrap();
    assert_eq!(
        cmd.video_page.as_deref(),
        Some("https://cdn.test/v/master.m3u8?t=1")
    );
    assert_eq!(cmd.referer.as_deref(), Some("https://www.quiet.test/watch"));
    assert_eq!(cmd.cookies.as_deref(), Some("cdn=1"));
    assert_eq!(
        cmd.cookie_jar, listed.cookie_jar,
        "each cookie with its domain"
    );
    assert_eq!(cmd.user_agent.as_deref(), Some(ua));
    // The page's title goes with it (#345): the app names a video yt-dlp knows only by its
    // address (here `master`) after it.
    assert_eq!(
        cmd.video_title.as_deref(),
        Some("A talk about download managers")
    );
    // With a page too: the app keeps yt-dlp's title unless it is only the address's.
    let page_only = Message {
        video: true,
        explicit: true,
        url: "https://www.quiet.test/watch".into(),
        title: Some("A talk about download managers".into()),
        ..Default::default()
    };
    let cmd = video_command(&page_only, &rules, browser(&page_only)).unwrap();
    assert_eq!(
        cmd.video_page.as_deref(),
        Some("https://www.quiet.test/watch")
    );
    assert_eq!(
        cmd.video_title.as_deref(),
        Some("A talk about download managers")
    );
    // A blank title is none.
    let blank = Message {
        video: true,
        explicit: true,
        url: "https://www.quiet.test/watch".into(),
        src: Some("https://cdn.test/v/master.m3u8".into()),
        title: Some("   ".into()),
        ..Default::default()
    };
    let cmd = video_command(&blank, &rules, browser(&blank)).unwrap();
    assert_eq!(cmd.video_title, None);
    // From the wire: the extension's `title`.
    let m: Message = serde_json::from_str(
        r#"{"video":true,"explicit":true,"url":"https://a.test/w","src":"https://cdn.test/hls/index.m3u8","title":"Clip"}"#,
    )
    .unwrap();
    assert_eq!(
        video_command(&m, &rules, browser(&m))
            .unwrap()
            .video_title
            .as_deref(),
        Some("Clip")
    );
    // Never a page that isn't on the web.
    let local = Message {
        url: "file:///C:/x.html".into(),
        ..listed
    };
    assert!(video_command(&local, &rules, browser(&local)).is_err());
    // From the wire: the extension's camelCase names.
    let m: Message =
        serde_json::from_str(r#"{"hideSite":"tube.test","openOptions":false}"#).unwrap();
    assert_eq!(m.hide_site.as_deref(), Some("tube.test"));
}

#[test]
fn the_buttons_file_show_and_turn_on_reach_the_app() {
    let ua = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36";
    let rules = cdm_ipc::capture::CaptureRules::default();
    // #703: a plain file is downloaded as one, its page the referrer.
    let m: Message = serde_json::from_str(&format!(
        r#"{{"video":true,"url":"https://videos.test/p","src":"https://cdn.test/a.mp4","direct":true,"userAgent":"{ua}"}}"#
    ))
    .unwrap();
    let cmd = video_command(&m, &rules, browser(&m)).unwrap();
    assert!(cmd.video_direct);
    assert_eq!(cmd.video_page.as_deref(), Some("https://cdn.test/a.mp4"));
    assert_eq!(cmd.referer.as_deref(), Some("https://videos.test/p"));
    assert_eq!(cmd.mime, None);
    // #800: with the type its server said, which names a script's answer at once.
    let m: Message = serde_json::from_str(&format!(
        r#"{{"video":true,"url":"https://videos.test/p","src":"https://cdn.test/stream.php?id=1","direct":true,"mime":"video/mp4","title":"Talk","userAgent":"{ua}"}}"#
    ))
    .unwrap();
    let cmd = video_command(&m, &rules, browser(&m)).unwrap();
    assert_eq!(
        (cmd.mime.as_deref(), cmd.video_title.as_deref()),
        (Some("video/mp4"), Some("Talk"))
    );
    // `direct` without a file of its own is the page, as before.
    let m: Message = serde_json::from_str(&format!(
        r#"{{"video":true,"url":"https://videos.test/p","direct":true,"userAgent":"{ua}"}}"#
    ))
    .unwrap();
    assert!(!video_command(&m, &rules, browser(&m)).unwrap().video_direct);
    // "Show" and "Turn on": no `url`, so an older host refuses them and does nothing.
    let m: Message = serde_json::from_str(
        r#"{"showDownload":"https://videos.test/watch?v=1","showSite":"videos.test"}"#,
    )
    .unwrap();
    assert!(m.url.is_empty() && !m.video);
    assert_eq!(m.show_site.as_deref(), Some("videos.test"));
    assert_eq!(
        m.show_download.as_deref(),
        Some("https://videos.test/watch?v=1")
    );
}

/// `hello` and `rules` say the host and its app have the quality menu; nothing else does.
#[test]
fn the_quality_menu_is_announced() {
    let rules = cdm_ipc::capture::CaptureRules::default();
    let ua = Some("Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36".into());
    for m in [
        Message {
            hello: true,
            user_agent: ua.clone(),
            ..Default::default()
        },
        Message {
            rules: true,
            user_agent: ua.clone(),
            ..Default::default()
        },
    ] {
        let json = serde_json::to_string(&answer(m, &rules)).unwrap();
        assert!(json.contains(r#""videoLookup":true"#), "{json}");
    }
    let asked = answer(
        Message {
            panel: true,
            url: "https://videos.test/watch".into(),
            user_agent: ua,
            ..Default::default()
        },
        &rules,
    );
    let json = serde_json::to_string(&asked).unwrap();
    assert!(
        !json.contains("videoLookup") && !json.contains("lookup"),
        "{json}"
    );
}

/// #900: a stream goes with the Referer and Origin its page's player sent for it (the
/// extension's `fetchedWith`), in the menu's look-up and the window's click alike; without
/// them (an older extension), or with what isn't a web address, the page is its Referer and
/// no Origin goes. Only for a stream or file: a page looked up keeps its own referrer.
#[test]
fn a_stream_goes_with_the_referer_and_origin_the_browser_sent() {
    let rules = cdm_ipc::capture::CaptureRules::default();
    let page = "https://anime.test/watch/12";
    let src = "https://cdn.video.test/manifest/x.m3u8?sec=abc";
    let fetched = r#""fetchedWith":{"referer":"https://player.video.test/","origin":"https://player.video.test"}"#;
    let lookup = |extra: &str, src: &str| -> cdm_ipc::Command {
        let m: Message = serde_json::from_str(&format!(
            r#"{{"videoLookup":{{"page":"{page}","src":"{src}","referrer":"https://search.test/"}}{extra}}}"#
        ))
        .unwrap();
        menu_command(MenuAsk::Lookup, &m, &rules, "").unwrap()
    };
    let click = |extra: &str, src: &str| -> cdm_ipc::Command {
        let m: Message = serde_json::from_str(&format!(
            r#"{{"video":true,"url":"{page}","src":"{src}","referrer":"https://search.test/"{extra}}}"#
        ))
        .unwrap();
        video_command(&m, &rules, "").unwrap()
    };
    for cmd in [
        lookup(&format!(",{fetched}"), src),
        click(&format!(",{fetched}"), src),
    ] {
        assert_eq!(cmd.referer.as_deref(), Some("https://player.video.test/"));
        assert_eq!(cmd.origin.as_deref(), Some("https://player.video.test"));
    }
    // An older extension: from the page, no Origin.
    for cmd in [lookup("", src), click("", src)] {
        assert_eq!(cmd.referer.as_deref(), Some(page));
        assert_eq!(cmd.origin, None);
    }
    // Not web addresses (a header's line break, the browser's "null" origin): left out.
    let odd = r#","fetchedWith":{"referer":"https://x.test/\r\nX-Evil: 1","origin":"null"}"#;
    for cmd in [lookup(odd, src), click(odd, src)] {
        assert_eq!(cmd.referer.as_deref(), Some(page));
        assert_eq!(cmd.origin, None);
    }
    // No stream (a player playing from blob:): the page is looked up, with its own referrer.
    for cmd in [
        lookup(&format!(",{fetched}"), "blob:https://anime.test/1"),
        click(&format!(",{fetched}"), "blob:https://anime.test/1"),
    ] {
        assert_eq!(cmd.referer.as_deref(), Some("https://search.test/"));
        assert_eq!(cmd.origin, None);
    }
}

/// The Google account a YouTube tab used (the extension's `googleAccount`) goes with the
/// menu's look-up and the window's click alike: another signed-in account than the first, or
/// a brand channel, which yt-dlp would never pick by itself. The first account's own channel
/// adds nothing; a page id that could break the header it goes in drops the whole account.
#[test]
fn a_youtube_tabs_google_account_goes_with_its_video() {
    let rules = cdm_ipc::capture::CaptureRules::default();
    let page = "https://www.youtube.com/watch?v=2s8ryZpSkwc";
    let lookup = |extra: &str| -> cdm_ipc::Command {
        let m: Message =
            serde_json::from_str(&format!(r#"{{"videoLookup":{{"page":"{page}"}}{extra}}}"#))
                .unwrap();
        menu_command(MenuAsk::Lookup, &m, &rules, "").unwrap()
    };
    let click = |extra: &str| -> cdm_ipc::Command {
        let m: Message =
            serde_json::from_str(&format!(r#"{{"video":true,"url":"{page}"{extra}}}"#)).unwrap();
        video_command(&m, &rules, "").unwrap()
    };
    let account = |auth_user, page_id: Option<&str>| {
        Some(cdm_ipc::GoogleAccount {
            auth_user,
            page_id: page_id.map(str::to_owned),
        })
    };
    for (extra, want) in [
        (r#","googleAccount":{"authUser":3}"#, account(3, None)),
        (
            r#","googleAccount":{"authUser":0,"pageId":"113456789012345678901"}"#,
            account(0, Some("113456789012345678901")),
        ),
        (r#","googleAccount":{"authUser":0}"#, None),
        (
            r#","googleAccount":{"authUser":1,"pageId":"1\r\nX-Evil: 1"}"#,
            None,
        ),
        ("", None),
    ] {
        assert_eq!(lookup(extra).google_account, want, "{extra}");
        assert_eq!(click(extra).google_account, want, "{extra}");
    }
}

/// The quality menu's three messages, as the extension sends them (camelCase, no `url` of
/// their own), become the app's questions, each with `startup` (an older app opens nothing).
#[test]
fn the_quality_menus_messages_become_the_apps_questions() {
    let rules = cdm_ipc::capture::CaptureRules::default();
    let m: Message = serde_json::from_str(
        r#"{"videoLookup":{"page":"https://videos.test/watch?v=1","src":"https://cdn.test/v/master.m3u8?sig=1",
            "title":"  A talk about download managers  ","referrer":"https://search.test/","storeId":"firefox-container-2"},
          "cookies":"a=1","cookieJar":[{"name":"a","value":"1","domain":".cdn.test","path":"/","hostOnly":false}],
          "private":true,"userAgent":"Mozilla/5.0 Firefox/145.0","brands":[],"v":"0.4.0"}"#,
    )
    .unwrap();
    assert_eq!(m.url, "", "no address of its own: an older host refuses it");
    assert_eq!(menu_ask(&m), Some(MenuAsk::Lookup));
    let cmd = menu_command(MenuAsk::Lookup, &m, &rules, browser(&m)).unwrap();
    assert!(cmd.startup && cmd.wants_reply());
    assert_eq!(
        cmd.video_lookup,
        Some(cdm_ipc::VideoLookup {
            silent: false,
            address: "https://cdn.test/v/master.m3u8?sig=1".into(),
            title: Some("A talk about download managers".into()),
            store_id: Some("firefox-container-2".into()),
        }),
        "the video's own stream, with its page's title"
    );
    assert_eq!(
        cmd.referer.as_deref(),
        Some("https://videos.test/watch?v=1"),
        "fetched as from its page"
    );
    assert_eq!(
        cmd.page_url.as_deref(),
        Some("https://videos.test/watch?v=1"),
        "the page it was picked on goes too: the same video picked again is known by it"
    );
    assert_eq!(cmd.cookies.as_deref(), Some("a=1"));
    assert_eq!(cmd.cookie_jar.len(), 1);
    assert_eq!(cmd.cookie_jar[0].domain, ".cdn.test");
    assert_eq!(cmd.user_agent.as_deref(), Some("Mozilla/5.0 Firefox/145.0"));
    assert!(cmd.private);
    assert!(
        cmd.video_page.is_none() && cmd.url.is_none() && cmd.video_title.is_none(),
        "never the window's click nor a download"
    );
    // A page alone: yt-dlp's to look up, from the page's own referrer; its title goes too
    // (the app keeps yt-dlp's unless it is only the address's).
    let page: Message = serde_json::from_str(
        r#"{"videoLookup":{"page":"https://videos.test/watch?v=1","src":"blob:https://videos.test/x",
            "title":"A talk","referrer":"https://search.test/"}}"#,
    )
    .unwrap();
    let cmd = menu_command(MenuAsk::Lookup, &page, &rules, browser(&page)).unwrap();
    let ask = cmd.video_lookup.unwrap();
    assert_eq!(ask.address, "https://videos.test/watch?v=1");
    assert_eq!(ask.title.as_deref(), Some("A talk"));
    assert_eq!(ask.store_id, None);
    assert_eq!(cmd.referer.as_deref(), Some("https://search.test/"));
    // A long title is cut.
    let long = Message {
        video_lookup: Some(LookupAsk {
            page: "https://videos.test/w".into(),
            src: Some("https://cdn.test/v.mp4".into()),
            title: Some("x".repeat(1000)),
            ..Default::default()
        }),
        ..Default::default()
    };
    let cmd = menu_command(MenuAsk::Lookup, &long, &rules, "").unwrap();
    assert_eq!(cmd.video_lookup.unwrap().title.unwrap().len(), TITLE_MAX);
    // How it goes.
    let poll: Message = serde_json::from_str(r#"{"videoPoll":{"token":"abc"}}"#).unwrap();
    assert_eq!(menu_ask(&poll), Some(MenuAsk::Poll));
    let cmd = menu_command(MenuAsk::Poll, &poll, &rules, "").unwrap();
    assert_eq!(cmd.video_poll.as_deref(), Some("abc"));
    assert!(cmd.startup && cmd.wants_reply());
    // The choice, with the tab's private window and cookie store.
    let pick: Message = serde_json::from_str(
        r#"{"videoPick":{"token":"abc","choice":2,"storeId":"firefox-private"},"private":true}"#,
    )
    .unwrap();
    assert_eq!(menu_ask(&pick), Some(MenuAsk::Pick));
    let cmd = menu_command(MenuAsk::Pick, &pick, &rules, "").unwrap();
    assert_eq!(
        cmd.video_pick,
        Some(cdm_ipc::VideoPick {
            token: "abc".into(),
            choice: 2,
            store_id: Some("firefox-private".into()),
        })
    );
    assert!(cmd.private && cmd.startup && cmd.wants_reply());
    // No token: answered without asking the app.
    let blank: Message = serde_json::from_str(r#"{"videoPoll":{"token":" "}}"#).unwrap();
    assert_eq!(
        menu_command(MenuAsk::Poll, &blank, &rules, "").err(),
        Some(cdm_ipc::api::lookup::GONE)
    );
    let blank: Message = serde_json::from_str(r#"{"videoPick":{"choice":1}}"#).unwrap();
    assert_eq!(
        menu_command(MenuAsk::Pick, &blank, &rules, "").err(),
        Some(cdm_ipc::api::lookup::USE_WINDOW)
    );
    assert_eq!(menu_ask(&Message::default()), None);
}

/// Where the button is off, or for a page not on the web, the menu is answered at once
/// (`off`, `use-window`), in `lookup` and never as a `why`.
#[test]
fn the_quality_menu_follows_options() {
    let ua = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36";
    let mut rules = cdm_ipc::capture::CaptureRules {
        video_panel_sites: "*.quiet.test".into(),
        ..Default::default()
    };
    let look = |page: &str| Message {
        video_lookup: Some(LookupAsk {
            page: page.into(),
            ..Default::default()
        }),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    let state = |r: Reply| {
        assert!(r.ok && r.why.is_none() && r.error.is_none());
        r.lookup.unwrap().state
    };
    assert_eq!(
        state(answer(look("https://www.quiet.test/w"), &rules)),
        "off"
    );
    assert_eq!(
        state(answer(look("file:///C:/x.html"), &rules)),
        "use-window"
    );
    assert_eq!(state(answer(look(""), &rules)), "use-window");
    rules.video_panel = false;
    assert_eq!(state(answer(look("https://videos.test/w"), &rules)), "off");
    let json = serde_json::to_string(&answer(look("https://videos.test/w"), &rules)).unwrap();
    assert_eq!(json, r#"{"ok":true,"lookup":{"state":"off"}}"#);
}

/// The app's answer passes through; its absence, or a line that isn't one, says what the
/// contract says: the window for a look-up or a choice, `pending` or `gone` for a question.
#[test]
fn answers_that_are_not_the_apps() {
    use cdm_ipc::SendError;
    use cdm_ipc::api::lookup;
    let line = |s: &str| Ok::<String, SendError>(s.to_owned());
    let a = menu_answer(
        MenuAsk::Lookup,
        line(r#"{"state":"pending","token":"t1"}"#),
        "",
    );
    assert_eq!(
        (a.state.as_str(), a.token.as_deref()),
        ("pending", Some("t1"))
    );
    let a = menu_answer(
        MenuAsk::Poll,
        line(
            r#"{"state":"ready","token":"t1","title":"A talk","choices":[{"label":"720p mp4","ext":"mp4","size":null}]}"#,
        ),
        "t1",
    );
    assert_eq!(a.state, lookup::READY);
    assert_eq!(a.choices[0].ext, "mp4");
    assert_eq!(
        menu_answer(MenuAsk::Pick, line(r#"{"state":"queued"}"#), "").state,
        lookup::QUEUED
    );
    let not_answers = [
        "ok",
        "denied",
        "gone",
        "too-large",
        "",
        r#"{"error":"no such download","code":"gone"}"#,
    ];
    for got in not_answers {
        for ask in [MenuAsk::Lookup, MenuAsk::Pick] {
            assert_eq!(
                menu_answer(ask, line(got), "").state,
                lookup::USE_WINDOW,
                "{ask:?} {got}"
            );
        }
    }
    // `timeout`: the app has the command and will act on it. The choice downloads soon (the
    // Download video window would download it again), the look-up runs (another window
    // would run a second yt-dlp).
    assert_eq!(
        menu_answer(MenuAsk::Pick, line("timeout"), "").state,
        lookup::SENT
    );
    assert_eq!(
        menu_answer(MenuAsk::Pick, line("timeout\n"), "").state,
        lookup::SENT
    );
    assert_eq!(
        menu_answer(MenuAsk::Lookup, line("timeout"), "").state,
        lookup::BUSY
    );
    for err in [
        SendError::NotRunning("no data dir".into()),
        SendError::Refused("connection reset".into()),
    ] {
        assert_eq!(
            menu_answer(MenuAsk::Lookup, Err(err), "").state,
            lookup::USE_WINDOW
        );
    }
    assert_eq!(
        menu_answer(MenuAsk::Pick, Err(SendError::NotRunning("x".into())), "").state,
        lookup::USE_WINDOW
    );
    // A question: the app only too busy is asked again; anything else, the look-up is gone.
    let busy = menu_answer(MenuAsk::Poll, line("timeout"), "t1");
    assert_eq!(
        (busy.state.as_str(), busy.token.as_deref()),
        ("pending", Some("t1"))
    );
    for got in ["ok", "denied", "gone", "too-large", ""] {
        assert_eq!(
            menu_answer(MenuAsk::Poll, line(got), "t1").state,
            lookup::GONE
        );
    }
    assert_eq!(
        menu_answer(MenuAsk::Poll, Err(SendError::NotRunning("x".into())), "t1").state,
        lookup::GONE
    );
    // As the extension reads it.
    let json = serde_json::to_string(&Reply::lookup(menu_answer(MenuAsk::Lookup, line("ok"), "")))
        .unwrap();
    assert_eq!(json, r#"{"ok":true,"lookup":{"state":"use-window"}}"#);
}

/// A question waits while the look-up runs, asking the app every 100 ms, and answers as soon
/// as it is ready, or `pending` after 1.5 s; whether a choice is sound alone reaches the
/// browser as the app says it.
#[test]
fn a_question_waits_for_the_look_up() {
    use cdm_ipc::SendError;
    use cdm_ipc::api::lookup;
    let ready = r#"{"state":"ready","token":"t1","title":"A talk","choices":[{"label":"720p MP4","ext":"mp4","size":null,"audio":false},{"label":"Audio only MP3 320 kbps","ext":"mp3","size":null,"audio":true}]}"#;
    // A clock of the test's own: asking every 20 ms, the answer is ready at the third
    // question, 40 ms in.
    let now = std::cell::Cell::new(Duration::ZERO);
    let elapsed = || now.get();
    let sleep = |d: Duration| now.set(now.get() + d);
    let mut asked = 0;
    let answer = until_settled_on(
        || {
            asked += 1;
            let got = if asked < 3 {
                r#"{"state":"pending","token":"t1"}"#
            } else {
                ready
            };
            menu_answer(MenuAsk::Poll, Ok::<String, SendError>(got.into()), "t1")
        },
        POLL_WAIT,
        Duration::from_millis(20),
        elapsed,
        sleep,
    );
    assert_eq!((answer.state.as_str(), asked), (lookup::READY, 3));
    assert_eq!(now.get(), Duration::from_millis(40));
    let json = serde_json::to_string(&Reply::lookup(answer)).unwrap();
    assert!(
        json.contains(r#""ext":"mp4","size":null,"audio":false"#)
            && json.contains(r#""ext":"mp3","size":null,"audio":true"#),
        "{json}"
    );
    // Still running after the wait: `pending`, having asked every tenth of a second (at 0,
    // 100, 200 and 300 ms) and never waited past the 300 ms.
    now.set(Duration::ZERO);
    let mut asked = 0;
    let answer = until_settled_on(
        || {
            asked += 1;
            cdm_ipc::api::VideoLookupAnswer::pending("t1")
        },
        Duration::from_millis(300),
        Duration::from_millis(100),
        elapsed,
        sleep,
    );
    assert_eq!(answer.state, lookup::PENDING);
    assert_eq!(asked, 4);
    assert_eq!(now.get(), Duration::from_millis(300));
    // Anything else at once, without waiting.
    now.set(Duration::ZERO);
    let mut asked = 0;
    let gone = until_settled_on(
        || {
            asked += 1;
            cdm_ipc::api::VideoLookupAnswer::of(lookup::GONE)
        },
        POLL_WAIT,
        POLL_EVERY,
        elapsed,
        sleep,
    );
    assert_eq!(now.get(), Duration::ZERO);
    assert_eq!((gone.state.as_str(), asked), (lookup::GONE, 1));
}

#[test]
fn look_up_log_lines_keep_private_windows_out() {
    let open = lookup_line(
        "Mozilla Firefox",
        "https://cdn.test/v/master.m3u8?sig=secret",
        false,
        "pending",
    );
    assert_eq!(
        open,
        "browser integration: Mozilla Firefox looked up the qualities of a video on cdn.test: pending"
    );
    let private = lookup_line("", "https://secret.test/v.mp4", true, "use-window");
    assert!(!private.contains("secret") && private.contains("private window"));
    assert!(private.starts_with("browser integration: a browser "));
    assert!(!lookup_line("", "https://x.test/\n", false, "a\nb").contains('\n'));
}

#[test]
fn the_browsers_whole_context_reaches_the_app() {
    let m: Message = serde_json::from_str(
        r#"{"url":"https://x.test/get?id=1","finalUrl":"https://cdn.test/f/abc","filename":"C:\\dl\\report.pdf",
            "size":12345,"mime":"application/pdf","post":"token=abc","postType":"application/x-www-form-urlencoded",
            "private":true,"userAgent":"UA","brands":["Brave"],"v":"0.2.5"}"#,
    )
    .unwrap();
    assert_eq!(browser(&m), "Brave Browser");
    let c = to_command(m);
    assert_eq!(
        c.url.as_deref(),
        Some("https://x.test/get?id=1"),
        "the address asked for"
    );
    assert_eq!(c.final_url.as_deref(), Some("https://cdn.test/f/abc"));
    assert_eq!(
        c.name.as_deref(),
        Some("report.pdf"),
        "without the browser's folder"
    );
    assert_eq!(
        (c.size, c.mime.as_deref()),
        (Some(12345), Some("application/pdf"))
    );
    assert_eq!(c.post.as_deref(), Some("token=abc"));
    assert_eq!(
        c.post_type.as_deref(),
        Some("application/x-www-form-urlencoded")
    );
    assert!(c.private);
    // No form: no Content-Type for one.
    let m: Message =
        serde_json::from_str(r#"{"url":"https://x.test/a.zip","postType":"text/plain","size":0}"#)
            .unwrap();
    let c = to_command(m);
    assert_eq!((c.post_type, c.size, c.final_url), (None, None, None));
}

#[test]
fn redirects_are_checked_at_both_ends() {
    let rules = cdm_ipc::capture::CaptureRules {
        torrent_handler: Some(false),
        ..Default::default()
    };
    let ua = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36";
    let mut m = Message {
        url: "https://example.com/get/a".into(),
        final_url: Some("https://cdn.example.com/a.torrent".into()),
        filename: Some("a".into()),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    assert_eq!(
        verdict(&m, &rules),
        Err(cdm_ipc::capture::Declined::Torrents)
    );
    m.explicit = true;
    assert_eq!(
        verdict(&m, &rules),
        Ok(()),
        "asked for: Options don't apply"
    );
    m.explicit = false;
    m.final_url = Some("https://cdn.example.com/a.zip".into());
    assert_eq!(verdict(&m, &rules), Ok(()));
}

#[test]
fn rules_say_everything_the_extension_needs() {
    let mut rules = cdm_ipc::capture::CaptureRules::default();
    let hello = || Message {
        hello: true,
        user_agent: Some("Mozilla/5.0 Chrome/145.0 Safari/537.36 Edg/145.0".into()),
        ..Default::default()
    };
    let r = answer(hello(), &rules);
    assert!(r.ok && r.capture == Some(true));
    assert_eq!(r.version, Some(env!("CARGO_PKG_VERSION")));
    rules.browsers = vec![("Microsoft Edge".into(), false)];
    assert_eq!(
        answer(hello(), &rules).capture,
        Some(false),
        "this browser off"
    );
    // The wire names.
    let json = serde_json::to_string(&answer(hello(), &rules)).unwrap();
    assert!(json.contains("\"capture\":false"));
}

#[test]
fn a_refusal_says_which_rule() {
    let rules = cdm_ipc::capture::CaptureRules {
        browsers: vec![("Microsoft Edge".into(), false)],
        ..Default::default()
    };
    let msg = |url: &str, name: &str, ua: &str| Message {
        url: url.into(),
        filename: Some(name.into()),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    let edge = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0";
    let r = answer(msg("https://x.test/a.zip", "a.zip", edge), &rules);
    assert_eq!(r.declined, Some("browser"));
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains(r#""declined":"browser""#), "{json}");
    // The rules say why nothing is taken from this browser.
    let hello = Message {
        hello: true,
        user_agent: Some(edge.into()),
        ..Default::default()
    };
    let json = serde_json::to_string(&answer(hello, &rules)).unwrap();
    assert!(json.contains(r#""capture":false"#) && json.contains(r#""captureOff":"browser""#));
}

#[test]
fn a_torrent_stays_with_the_browser_while_torrent_settings_leave_torrents_alone() {
    // #1058: a tracker's download.php serving a .torrent (Content-Disposition's name).
    let ua = "Mozilla/5.0 (Windows NT 10.0) Chrome/141.0.0.0 Safari/537.36";
    let msg = |name: &str, mime: &str| Message {
        url: "https://tracker.test/download.php?id=42".into(),
        filename: Some(name.into()),
        mime: Some(mime.into()),
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    let mut rules = cdm_ipc::capture::CaptureRules {
        torrent_handler: Some(false),
        ..Default::default()
    };
    let r = answer(msg("Show.S01.torrent", "application/x-bittorrent"), &rules);
    assert_eq!(
        (r.ok, r.why, r.declined),
        (false, Some("options"), Some("torrents"))
    );
    // Only its type says so (named as another listed type): the app would open Add torrent.
    assert_eq!(
        verdict(&msg("Show.S01.bin", "application/x-bittorrent"), &rules),
        Err(cdm_ipc::capture::Declined::Torrents)
    );
    // Asked for (the right-click menu): taken.
    let explicit = Message {
        explicit: true,
        ..msg("Show.S01.torrent", "application/x-bittorrent")
    };
    assert_eq!(verdict(&explicit, &rules), Ok(()));
    // Other types as before.
    assert_eq!(verdict(&msg("a.zip", "application/zip"), &rules), Ok(()));
    // The rules tell the extension, which leaves one alone without asking.
    let hello = || Message {
        hello: true,
        user_agent: Some(ua.into()),
        ..Default::default()
    };
    let json = serde_json::to_string(&answer(hello(), &rules)).unwrap();
    assert!(json.contains(r#""torrents":false"#), "{json}");
    // On: taken as before.
    rules.torrent_handler = Some(true);
    assert_eq!(
        verdict(&msg("Show.S01.torrent", "application/x-bittorrent"), &rules),
        Ok(())
    );
    assert_eq!(
        verdict(&msg("Show.S01.bin", "application/x-bittorrent"), &rules),
        Ok(())
    );
    let json = serde_json::to_string(&answer(hello(), &rules)).unwrap();
    assert!(json.contains(r#""torrents":true"#), "{json}");
    // Not decided yet (an app that hasn't started since its update): taken, as before.
    rules.torrent_handler = None;
    assert_eq!(
        verdict(&msg("Show.S01.torrent", "application/x-bittorrent"), &rules),
        Ok(())
    );
    // The log says why.
    assert!(
        notice_reason("torrents").contains("Options > Torrents"),
        "{}",
        notice_reason("torrents")
    );
}

#[test]
fn the_extensions_own_refusals_are_only_noted() {
    let rules = cdm_ipc::capture::CaptureRules::default();
    let raw = r#"{"declined":{"why":"file-type","site":"x.test","name":"p.png"},"userAgent":"UA","brands":[],"v":"0.3.0"}"#;
    let m: Message = serde_json::from_str(raw).unwrap();
    assert_eq!(
        m.declined,
        Some(Notice {
            why: "file-type".into(),
            site: "x.test".into(),
            name: "p.png".into()
        })
    );
    // No address of its own: an older host, which knows no `declined`, refuses it as an
    // address it can't download, and hands nothing over.
    assert!(!downloadable(&m.url));
    let r = answer(m, &rules);
    assert!(r.ok && r.error.is_none(), "noted, nothing delivered");
    assert_eq!(
        notice_reason("browser"),
        cdm_ipc::capture::Declined::Browser.reason()
    );
    assert!(notice_reason("site-access").contains("site access"));
    assert_eq!(notice_reason("x\ny"), r#""x y""#);
}

#[test]
fn log_lines_name_what_was_left_and_why() {
    let reason = cdm_ipc::capture::Declined::Browser.reason();
    assert_eq!(
        left_line("Waterfox", "x.test", "p.png", reason, false),
        "browser integration: Waterfox keeps p.png from x.test: Options > Browser: CDM doesn't take this browser's downloads"
    );
    // A private window's download is never named; nor can a name break the line.
    let private = left_line("Google Chrome", "secret.test", "s.zip", reason, true);
    assert!(!private.contains("secret") && private.contains("private window"));
    assert!(!left_line("", "x.test", "a\nb.zip", reason, false).contains('\n'));
    assert!(
        left_line("", "", "", reason, false)
            .starts_with("browser integration: a browser keeps a download:")
    );
}

#[test]
fn older_extensions_messages_still_work() {
    // As the Chrome Web Store's 0.2.4 extension sends a download (no browser name from
    // getBrowserInfo, no notices), and as 0.2.4's own extension did (no brands, no version).
    let rules = cdm_ipc::capture::CaptureRules::default();
    for raw in [
        r#"{"url":"https://x.test/a.zip","finalUrl":"","referrer":"https://x.test/","cookies":"","filename":"a.zip","size":1048576,"mime":"application/zip","userAgent":"Mozilla/5.0 Chrome/141.0.0.0 Safari/537.36","brands":["Not:A-Brand","Chromium","Google Chrome"],"v":"0.2.4"}"#,
        r#"{"url":"https://x.test/a.zip","referrer":"https://x.test/","cookies":"","userAgent":"Mozilla/5.0 Chrome/141.0.0.0 Safari/537.36","filename":"a.zip"}"#,
    ] {
        let m: Message = serde_json::from_str(raw).unwrap();
        assert_eq!(verdict(&m, &rules), Ok(()), "{raw}");
        assert_eq!(to_command(m).name.as_deref(), Some("a.zip"));
    }
}

/// #607: the page the download was started from goes to the app whole, a web page's address
/// only; an older extension's message has none.
#[test]
fn the_page_a_download_came_from_goes_whole() {
    let page = |raw: &str| {
        let m: Message = serde_json::from_str(raw).unwrap();
        to_command(m).page_url
    };
    assert_eq!(
        page(
            r#"{"url":"https://cdn.test/a.zip","referrer":"https://site.test/","pageUrl":"https://site.test/files?id=7"}"#
        )
        .as_deref(),
        Some("https://site.test/files?id=7")
    );
    assert_eq!(
        page(r#"{"url":"https://cdn.test/a.zip","referrer":"https://site.test/"}"#),
        None
    );
    for odd in [
        "",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "about:blank",
    ] {
        let raw = format!(r#"{{"url":"https://cdn.test/a.zip","pageUrl":"{odd}"}}"#);
        assert_eq!(page(&raw), None, "{odd}");
    }
    let long = format!(
        r#"{{"url":"https://cdn.test/a.zip","pageUrl":"https://site.test/{}"}}"#,
        "a".repeat(PAGE_MAX)
    );
    assert_eq!(page(&long), None);
}

#[test]
fn framing_round_trip() {
    let mut buf = Vec::new();
    write_message(&mut buf, br#"{"url":"https://x/a.zip"}"#).unwrap();
    assert_eq!(&buf[..4], &25u32.to_le_bytes());
    let mut r = &buf[..];
    assert_eq!(
        read_message(&mut r).unwrap().unwrap().unwrap(),
        br#"{"url":"https://x/a.zip"}"#
    );
    assert!(
        read_message(&mut r).unwrap().is_none(),
        "clean end of input"
    );
}

#[test]
fn huge_messages_are_read_past_and_said() {
    let big = 2usize << 20;
    let mut input = (big as u32).to_le_bytes().to_vec();
    input.extend(vec![b'x'; big]);
    write_message(&mut input, br#"{"rules":true}"#).unwrap();
    let mut r = &input[..];
    assert_eq!(read_message(&mut r).unwrap(), Some(Err(big)));
    assert!(
        matches!(read_message(&mut r).unwrap(), Some(Ok(_))),
        "the next one reads"
    );
}

/// A message exactly as large as the host takes is read; one byte more is refused (the
/// extension's parts of a page's links are cut to fit this, background.js `MESSAGE_MAX`).
#[test]
fn a_message_at_the_limit_is_read() {
    for (len, taken) in [
        (cdm_ipc::MAX_MESSAGE, true),
        (cdm_ipc::MAX_MESSAGE + 1, false),
    ] {
        let mut input = (len as u32).to_le_bytes().to_vec();
        input.extend(vec![b' '; len]);
        let mut r = &input[..];
        let got = read_message(&mut r).unwrap().unwrap();
        assert_eq!(got.is_ok(), taken, "{len} bytes");
    }
}

/// The extension's cookies with their domains, as `cookies.getAll` names them (its other
/// fields ignored), reach the app; an older extension's message has none.
#[test]
fn cookies_keep_their_domains() {
    let m: Message = serde_json::from_str(
        r#"{"url":"https://music.youtube.com/watch?v=x","cookies":"SID=1; pref=2","userAgent":"UA",
          "cookieJar":[{"name":"SID","value":"1","domain":".youtube.com","hostOnly":false,"path":"/","secure":true,"httpOnly":true,"sameSite":"lax","session":false,"expirationDate":1893456000.5,"storeId":"0"},
                       {"name":"pref","value":"2","domain":"music.youtube.com","hostOnly":true,"path":"/","secure":false,"session":true}]}"#,
    )
    .unwrap();
    let c = to_command(m);
    assert_eq!(c.cookies.as_deref(), Some("SID=1; pref=2"));
    assert_eq!(
        c.cookie_jar,
        [
            cdm_ipc::BrowserCookie {
                name: "SID".into(),
                value: "1".into(),
                domain: ".youtube.com".into(),
                host_only: false,
                path: "/".into(),
                secure: true,
                expires: Some(1893456000.5),
            },
            cdm_ipc::BrowserCookie {
                name: "pref".into(),
                value: "2".into(),
                domain: "music.youtube.com".into(),
                host_only: true,
                path: "/".into(),
                secure: false,
                expires: None,
            },
        ]
    );
    // To the app and back (its command line): the same.
    let line = serde_json::to_string(&c).unwrap();
    let back: cdm_ipc::Command = serde_json::from_str(&line).unwrap();
    assert_eq!(back.cookie_jar, c.cookie_jar);
    let old: Message =
        serde_json::from_str(r#"{"url":"https://x/a.zip","cookies":"a=1"}"#).unwrap();
    let c = to_command(old);
    assert!(c.cookie_jar.is_empty());
    assert!(!serde_json::to_string(&c).unwrap().contains("cookie_jar"));
}

/// #1540: a file's hand-off with the cookies of each host its download went through in the
/// browser (the link's, the redirect's, where it ended; a partitioned one with its
/// `partitionKey`, which the app doesn't need): all reach the app with their domains, with
/// where it ended.
#[test]
fn a_files_cookies_for_each_host_reach_the_app() {
    let m: Message = serde_json::from_str(
        r#"{"url":"https://site.test/get?id=1","finalUrl":"https://files.cdn.test/f/a.zip","cookies":"sid=1","filename":"a.zip",
          "cookieJar":[{"name":"sid","value":"1","domain":"site.test","hostOnly":true,"path":"/","secure":true},
                       {"name":"gate","value":"2","domain":".cdn.test","hostOnly":false,"path":"/","secure":true},
                       {"name":"part","value":"3","domain":"files.cdn.test","hostOnly":true,"path":"/f","secure":true,"partitionKey":{"topLevelSite":"https://site.test"}}]}"#,
    )
    .unwrap();
    let c = to_command(m);
    assert_eq!(
        c.final_url.as_deref(),
        Some("https://files.cdn.test/f/a.zip")
    );
    assert_eq!(c.cookies.as_deref(), Some("sid=1"));
    let hosts: Vec<_> = c
        .cookie_jar
        .iter()
        .map(|k| {
            (
                k.name.as_str(),
                k.domain.as_str(),
                k.host_only,
                k.path.as_str(),
            )
        })
        .collect();
    assert_eq!(
        hosts,
        [
            ("sid", "site.test", true, "/"),
            ("gate", ".cdn.test", false, "/"),
            ("part", "files.cdn.test", true, "/f"),
        ]
    );
}

#[test]
fn message_to_command() {
    let m: Message = serde_json::from_str(
        r#"{"url":"https://x/a.zip","referrer":"https://x/","cookies":"a=1","userAgent":"UA","filename":""}"#,
    )
    .unwrap();
    let c = to_command(m);
    // The download the browser hands over carries its provenance; an explicit add doesn't.
    assert!(c.browser_handoff);
    let explicit: Message =
        serde_json::from_str(r#"{"url":"https://x/a.zip","explicit":true}"#).unwrap();
    assert!(!to_command(explicit).browser_handoff);
    assert_eq!(c.url.as_deref(), Some("https://x/a.zip"));
    assert_eq!(c.referer.as_deref(), Some("https://x/"));
    assert_eq!(c.cookies.as_deref(), Some("a=1"));
    assert_eq!(c.user_agent.as_deref(), Some("UA"));
    assert_eq!(
        c.name, None,
        "empty filename means: let Custom Download Manager decide"
    );
    assert!(!c.later && !c.silent);
    assert_eq!(c.video_title, None);
}

/// #948: a name that is only the address's (Chromium's, for a video its rule made a
/// download) still passes Options' file types, and reaches the app as no name, so CDM names
/// the file from the server's answer (its Content-Disposition).
#[test]
fn a_guessed_name_is_checked_but_not_given() {
    let rules = cdm_ipc::capture::CaptureRules::default();
    let raw = r#"{"url":"https://cdn.test/v/main.mp4","filename":"C:\\dl\\main.mp4","nameGuessed":true,"mime":"video/mp4","userAgent":"Mozilla/5.0 Chrome/141.0.0.0 Safari/537.36"}"#;
    let m: Message = serde_json::from_str(raw).unwrap();
    assert!(m.name_guessed);
    assert_eq!(verdict(&m, &rules), Ok(()));
    let c = to_command(m);
    assert_eq!(c.name, None);
    assert_eq!(c.mime.as_deref(), Some("video/mp4"));
    // An address without the type's extension: Options check the browser's name.
    let typed = r#"{"url":"https://cdn.test/v/stream","filename":"stream.mp4","nameGuessed":true,"userAgent":"Mozilla/5.0 Chrome/141.0.0.0 Safari/537.36"}"#;
    let m: Message = serde_json::from_str(typed).unwrap();
    assert_eq!(verdict(&m, &rules), Ok(()));
    assert_eq!(to_command(m).name, None);
    // Without the flag (the browser's own name, or an older extension): kept.
    let named = raw.replace(r#""nameGuessed":true,"#, "");
    let m: Message = serde_json::from_str(&named).unwrap();
    assert_eq!(to_command(m).name.as_deref(), Some("main.mp4"));
}

/// #800: a page's media from the toolbar button's list goes with its page's title (for a
/// file whose address names nothing), trimmed and cut; a blank one is none.
#[test]
fn a_media_files_page_title_goes_with_it() {
    let m: Message = serde_json::from_str(
        r#"{"url":"https://x/remote_control.php?id=1","mime":"video/mp4","title":"  A talk  "}"#,
    )
    .unwrap();
    let c = to_command(m);
    assert_eq!(c.video_title.as_deref(), Some("A talk"));
    assert_eq!(c.mime.as_deref(), Some("video/mp4"));
    let long = format!(r#"{{"url":"https://x/a","title":"{}"}}"#, "t".repeat(400));
    let c = to_command(serde_json::from_str(&long).unwrap());
    assert_eq!(c.video_title.unwrap().len(), TITLE_MAX);
    let blank: Message = serde_json::from_str(r#"{"url":"https://x/a","title":" "}"#).unwrap();
    assert_eq!(to_command(blank).video_title, None);
}

/// The popup shows the app's settings and saves them through the host.
#[test]
fn the_popup_reads_and_sets_the_apps_settings() {
    let rules = cdm_ipc::capture::CaptureRules {
        browser_below: 1000,
        ..Default::default()
    };
    let asked: Message = serde_json::from_str(r#"{"rules":true}"#).unwrap();
    let reply = answer(asked, &rules);
    assert_eq!(
        (reply.below, reply.take, reply.video),
        (Some(1000), Some(true), Some(true))
    );
    let off: Message = serde_json::from_str(r#"{"setTake":false,"setVideo":false}"#).unwrap();
    assert_eq!((off.set_take, off.set_video), (Some(false), Some(false)));
    let set: Message = serde_json::from_str(r#"{"setBelow":5}"#).unwrap();
    assert_eq!(set.set_below, Some(5));
}

#[test]
fn small_files_stay_with_the_browser() {
    let rules = cdm_ipc::capture::CaptureRules {
        browser_below: 1000,
        ..Default::default()
    };
    let of = |url: &str, size| Message {
        url: url.into(),
        size,
        ..Default::default()
    };
    let small = Err(cdm_ipc::capture::Declined::Small);
    assert_eq!(
        verdict(&of("https://a.test/a.zip", Some(999)), &rules),
        small
    );
    for size in [Some(1000), Some(0), None] {
        assert_eq!(verdict(&of("https://a.test/a.zip", size), &rules), Ok(()));
    }
    assert_eq!(
        verdict(&of("https://a.test/a.torrent", Some(9)), &rules),
        Ok(())
    );
    let mut asked = of("https://a.test/a.zip", Some(9));
    asked.explicit = true;
    assert_eq!(verdict(&asked, &rules), Ok(()));
}
