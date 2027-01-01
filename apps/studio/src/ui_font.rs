//! Bundled font with complete Russian Cyrillic, common scientific symbols and license notice.
use bevy::prelude::*;
pub(crate) fn load(fonts: &mut Assets<Font>) -> Handle<Font> {
    fonts.add(Font::from_bytes(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/DejaVuSans.ttf"
        ))
        .to_vec(),
    ))
}

/// Static Inter fonts from the pinned upstream 4.1 OFL distribution.
/// Legacy panels retain DejaVu until their independent layout is updated.
pub(crate) fn inter(fonts: &mut Assets<Font>) -> (Handle<Font>, Handle<Font>, Handle<Font>) {
    (
        fonts.add(Font::from_bytes(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/fonts/inter/Inter-Regular.ttf"
            ))
            .to_vec(),
        )),
        fonts.add(Font::from_bytes(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/fonts/inter/Inter-Medium.ttf"
            ))
            .to_vec(),
        )),
        fonts.add(Font::from_bytes(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/fonts/inter/Inter-SemiBold.ttf"
            ))
            .to_vec(),
        )),
    )
}
