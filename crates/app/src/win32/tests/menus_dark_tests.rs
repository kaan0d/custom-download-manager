/// #682: uxtheme has the menu mode functions on every Windows CDM is tested on (10 1903 and
/// later, Server 2022's runner included), and setting the mode either way returns.
#[test]
fn the_menu_mode_functions_are_found_and_answer() {
    assert!(super::menu_mode_fns().is_some());
    super::menus_dark(true);
    super::menus_dark(false);
}
