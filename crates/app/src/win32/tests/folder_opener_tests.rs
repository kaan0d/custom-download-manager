use super::other_folder_opener;

const EXPLORER: &str = r"C:\Windows\Explorer.exe";
const OPUS: &str = r"C:\Program Files\GPSoftware\Directory Opus\dopusrt.exe";
const ONE_COMMANDER: &str = r"C:\Users\example\scoop\apps\onecommander\current\OneCommander.exe";

/// #446: as Windows is shipped (what `reg query` shows on a clean system), Explorer it is.
#[test]
fn explorer_as_shipped_is_no_other_opener() {
    let shipped =
        |c: &str, v: Option<&str>| (c == "Folder" && v.is_none()).then(|| EXPLORER.to_owned());
    assert_eq!(other_folder_opener(|_| None, shipped), None);
}

/// A replacement's default verb on `Directory` wins over Explorer on `Folder`.
#[test]
fn a_replacement_on_directory_is_the_opener() {
    let opus = |c: &str, v: Option<&str>| match (c, v) {
        ("Directory", None) => Some(OPUS.to_owned()),
        ("Folder", None) => Some(EXPLORER.to_owned()),
        _ => None,
    };
    assert_eq!(other_folder_opener(|_| None, opus).as_deref(), Some(OPUS));
}

/// A `shell` key's `(Default)` may list verbs in order; the first is the default.
#[test]
fn the_first_listed_verb_is_the_default() {
    use super::first_verb;
    assert_eq!(
        first_verb("OpenInOneCommander").as_deref(),
        Some("OpenInOneCommander")
    );
    assert_eq!(
        first_verb(" OpenInOneCommander , open").as_deref(),
        Some("OpenInOneCommander")
    );
    assert_eq!(first_verb("  "), None);
    assert_eq!(first_verb(",open"), None);
}

/// #1335: a replacement registering a custom `(Default)` verb under `Directory\shell` (such
/// as `OpenInOneCommander`), or `Folder\shell`, where `AssocQueryStringW(..., None)` returns
/// no association.
#[test]
fn a_custom_default_verb_in_registry_is_the_opener() {
    let dir_verb = |c: &str| (c == "Directory").then(|| "OpenInOneCommander".to_owned());
    let one_commander = |c: &str, v: Option<&str>| match (c, v) {
        ("Directory", Some("OpenInOneCommander")) => Some(ONE_COMMANDER.to_owned()),
        ("Folder", Some("open")) => Some(EXPLORER.to_owned()),
        _ => None,
    };
    assert_eq!(
        other_folder_opener(dir_verb, one_commander).as_deref(),
        Some(ONE_COMMANDER)
    );

    let folder_verb = |c: &str| (c == "Folder").then(|| "openindopus".to_owned());
    let opus = |c: &str, v: Option<&str>| match (c, v) {
        ("Folder", Some("openindopus")) => Some(OPUS.to_owned()),
        _ => None,
    };
    assert_eq!(
        other_folder_opener(folder_verb, opus).as_deref(),
        Some(OPUS)
    );

    let custom_explorer = |c: &str, v: Option<&str>| match (c, v) {
        ("Directory", Some("OpenInExplorer")) => Some(EXPLORER.to_owned()),
        _ => None,
    };
    assert_eq!(
        other_folder_opener(
            |c| (c == "Directory").then(|| "OpenInExplorer".to_owned()),
            custom_explorer
        ),
        None
    );
}

/// One that replaces `Directory`'s `open` verb, or `Folder`'s own.
#[test]
fn a_replaced_open_verb_or_folder_is_the_opener() {
    let open = |c: &str, v: Option<&str>| match (c, v) {
        ("Directory", Some("open")) => Some(r"C:\Apps\files.exe".to_owned()),
        ("Folder", None) => Some(EXPLORER.to_owned()),
        _ => None,
    };
    assert_eq!(
        other_folder_opener(|_| None, open).as_deref(),
        Some(r"C:\Apps\files.exe")
    );
    let folder = |c: &str, v: Option<&str>| {
        (c == "Folder" && v.is_none()).then(|| r"C:\Apps\tc.exe".to_owned())
    };
    assert_eq!(
        other_folder_opener(|_| None, folder).as_deref(),
        Some(r"C:\Apps\tc.exe")
    );
}

/// Explorer written any way stays Explorer; nothing registered, nothing to say.
#[test]
fn explorer_any_case_or_no_answer_is_no_other_opener() {
    let upper = |_: &str, _: Option<&str>| Some(r"C:\WINDOWS\EXPLORER.EXE".to_owned());
    assert_eq!(other_folder_opener(|_| None, upper), None);
    assert_eq!(other_folder_opener(|_| None, |_, _| None), None);
}
