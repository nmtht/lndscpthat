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
