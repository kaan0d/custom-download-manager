use super::*;

#[test]
fn the_chooser_opens_the_file_chosen() {
    use windows_sys::Win32::UI::Shell::{OAIF_EXEC, OAIF_REGISTER_EXT};
    assert_eq!(OPEN_WITH_FLAGS & OAIF_EXEC, OAIF_EXEC);
    assert_eq!(OPEN_WITH_FLAGS & OAIF_REGISTER_EXT, OAIF_REGISTER_EXT);
}

#[test]
fn a_path_with_spaces_is_given_whole_and_unquoted() {
    let path = std::path::Path::new(r"C:\Users\A B\Downloads\my file.zip");
    let wide = open_with_file(path);
    assert_eq!(wide.last(), Some(&0));
    assert_eq!(
        String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
        r"C:\Users\A B\Downloads\my file.zip"
    );
    assert!(!wide.contains(&u16::from(b'"')));
}
