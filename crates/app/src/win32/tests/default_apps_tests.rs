use super::{Handler, default_apps_uri, others};

const CDM: &str = r"C:\Program Files\Custom Download Manager\customdownloadmanager.exe";
const FDM: &str = r"C:\Program Files\Softdeluxe\Free Download Manager\fdm.exe";

fn h(program: Option<&str>, name: Option<&str>) -> Handler {
    Handler {
        program: program.map(str::to_owned),
        name: name.map(str::to_owned),
    }
}

/// #1091: Settings opens at CDM's page, by the hive its registration is in.
#[test]
fn the_settings_page_names_the_registration() {
    assert_eq!(
        default_apps_uri(false),
        "ms-settings:defaultapps?registeredAppUser=Custom%20Download%20Manager"
    );
    assert_eq!(
        default_apps_uri(true),
        "ms-settings:defaultapps?registeredAppMachine=Custom%20Download%20Manager"
    );
}

/// #1091: another program chosen in Default apps for magnet links or .torrent files is named,
/// once; CDM itself (any case) and nothing found are not.
#[test]
fn another_default_is_named_once() {
    let fdm = || h(Some(FDM), Some("Free Download Manager"));
    let ours = || h(Some(&CDM.to_uppercase()), Some("Custom Download Manager"));
    assert_eq!(others(&[fdm(), fdm()], CDM), ["Free Download Manager"]);
    assert_eq!(others(&[fdm(), ours()], CDM), ["Free Download Manager"]);
    assert!(others(&[ours(), ours()], CDM).is_empty());
    assert!(others(&[h(None, None), h(Some(" "), None)], CDM).is_empty());
    // No name from Windows: the program's file.
    let qb = h(Some(r"C:\Program Files\qBittorrent\qbittorrent.exe"), None);
    assert_eq!(
        others(&[fdm(), qb], CDM),
        ["Free Download Manager", "qbittorrent.exe"]
    );
}

/// #1091, run by hand only, as it redirects this process's HKEY_CURRENT_USER, which other
/// tests read: `cargo test -p cdm-app --bin customdownloadmanager scratch_hive -- --ignored
/// --test-threads=1`. `set_torrent_handlers` writes into a scratch key standing for HKCU
/// (RegOverridePredefKey), never the account's own associations: on, the classes and CDM's
/// Default apps registration as Microsoft documents it; off, all of it gone.
#[test]
#[ignore]
fn registers_with_default_apps_in_a_scratch_hive() {
    use super::{
        CAPABILITIES, MAGNET_PROGID, REGISTERED_NAME, TORRENT_PROGID, reg_string,
        registered_for_everyone, set_torrent_handlers,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_NON_VOLATILE, RegCloseKey,
        RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegOverridePredefKey,
    };
    let scratch: Vec<u16> = r"Software\CustomDownloadManagerTest1091"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: a NUL-terminated name; `key` receives the opened handle.
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            scratch.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_ALL_ACCESS,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(created, 0, "scratch key");
    // SAFETY: `key` is open; from here HKEY_CURRENT_USER is the scratch key in this process.
    let overridden = unsafe { RegOverridePredefKey(HKEY_CURRENT_USER, key) };
    assert_eq!(overridden, 0, "not redirected: nothing written");
    let exe = std::env::current_exe().unwrap().display().to_string();
    let everyone = registered_for_everyone(&exe);
    let read = || {
        [
            (r"Software\Classes\magnet\shell\open\command", ""),
            (r"Software\Classes\.torrent", ""),
            (
                r"Software\Classes\CustomDownloadManager.Magnet",
                "URL Protocol",
            ),
            (
                r"Software\Classes\CustomDownloadManager.Magnet\shell\open\command",
                "",
            ),
            (CAPABILITIES, "ApplicationName"),
            (CAPABILITIES, "ApplicationDescription"),
            (
                r"Software\CustomDownloadManager\Capabilities\UrlAssociations",
                "magnet",
            ),
            (
                r"Software\CustomDownloadManager\Capabilities\FileAssociations",
                ".torrent",
            ),
            (r"Software\RegisteredApplications", REGISTERED_NAME),
        ]
        .map(|(k, n)| reg_string(k, n))
    };
    set_torrent_handlers(true);
    let on = read();
    set_torrent_handlers(false);
    let off = read();
    // SAFETY: back to the real HKEY_CURRENT_USER, then the scratch key is removed.
    unsafe {
        RegOverridePredefKey(HKEY_CURRENT_USER, std::ptr::null_mut());
        RegCloseKey(key);
        RegDeleteTreeW(HKEY_CURRENT_USER, scratch.as_ptr());
        RegDeleteKeyW(HKEY_CURRENT_USER, scratch.as_ptr());
    }
    println!("on: {on:#?}\noff: {off:#?}");
    let open = format!("\"{exe}\" \"%1\"");
    assert_eq!(on[0].as_deref(), Some(open.as_str()));
    assert_eq!(on[1].as_deref(), Some(TORRENT_PROGID));
    if !everyone {
        assert_eq!(on[2].as_deref(), Some(""));
        assert_eq!(on[3].as_deref(), Some(open.as_str()));
        assert_eq!(on[4].as_deref(), Some(REGISTERED_NAME));
        assert!(on[5].as_deref().is_some_and(|d| !d.is_empty()));
        assert_eq!(on[6].as_deref(), Some(MAGNET_PROGID));
        assert_eq!(on[7].as_deref(), Some(TORRENT_PROGID));
        assert_eq!(on[8].as_deref(), Some(CAPABILITIES));
    }
    assert!(off.iter().all(Option::is_none), "{off:#?}");
}
