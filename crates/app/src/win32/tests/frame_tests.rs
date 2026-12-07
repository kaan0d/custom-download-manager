use super::*;

#[test]
fn the_drawn_title_bar_hits_as_caption_icon_and_buttons() {
    // 548 × 32 points at 1.5 px per point, 4 buttons of 46 at the end, the icon at the start.
    let h = CaptionHits {
        strip_h: 48,
        icon: [0, 0, 48, 48],
        buttons: (0..4)
            .map(|i| {
                let x1 = 822 - i * 69;
                [x1 - 69, 0, x1, 48]
            })
            .collect(),
        max_button: None,
    };
    assert_eq!(frame_hit(10, 10, &h), HTSYSMENU);
    assert_eq!(frame_hit(300, 10, &h), HTCAPTION);
    assert_eq!(frame_hit(821, 10, &h), HTCLIENT);
    assert_eq!(frame_hit(822 - 4 * 69, 10, &h), HTCLIENT);
    assert_eq!(frame_hit(822 - 4 * 69 - 1, 10, &h), HTCAPTION);
    // Below the bar: the client's.
    assert_eq!(frame_hit(300, 48, &h), HTCLIENT);
    // Nothing published yet: everything the client's (frame_hit isn't asked then).
    assert_eq!(frame_hit(300, 10, &CaptionHits::default()), HTCLIENT);
}
