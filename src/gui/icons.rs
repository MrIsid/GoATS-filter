//! Pixel art drawn for GoATS: the map's structure icons (assets/icons) and the program's own (assets/app).

use eframe::egui::{ColorImage, Context, IconData, Id, TextureHandle, TextureOptions};

use super::map::Kind;

pub const SIZE: usize = 16;

fn file(kind: Kind) -> &'static [u8] {
    match kind {
        Kind::Spawn => include_bytes!("../../assets/icons/spawn.png"),
        Kind::Stronghold => include_bytes!("../../assets/icons/stronghold.png"),
        Kind::Village => include_bytes!("../../assets/icons/village.png"),
        Kind::DesertPyramid => include_bytes!("../../assets/icons/desert_pyramid.png"),
        Kind::JunglePyramid => include_bytes!("../../assets/icons/jungle_pyramid.png"),
        Kind::SwampHut => include_bytes!("../../assets/icons/swamp_hut.png"),
        Kind::Igloo => include_bytes!("../../assets/icons/igloo.png"),
        Kind::OceanRuin => include_bytes!("../../assets/icons/ocean_ruin.png"),
        Kind::Shipwreck => include_bytes!("../../assets/icons/shipwreck.png"),
        Kind::Monument => include_bytes!("../../assets/icons/monument.png"),
        Kind::Mansion => include_bytes!("../../assets/icons/mansion.png"),
        Kind::Outpost => include_bytes!("../../assets/icons/outpost.png"),
        Kind::RuinedPortal => include_bytes!("../../assets/icons/ruined_portal.png"),
        Kind::AncientCity => include_bytes!("../../assets/icons/ancient_city.png"),
        Kind::Treasure => include_bytes!("../../assets/icons/treasure.png"),
        Kind::TrailRuins => include_bytes!("../../assets/icons/trail_ruins.png"),
        Kind::TrialChambers => include_bytes!("../../assets/icons/trial_chambers.png"),
        Kind::Fortress => include_bytes!("../../assets/icons/fortress.png"),
        Kind::Bastion => include_bytes!("../../assets/icons/bastion.png"),
        Kind::LavaPool => include_bytes!("../../assets/icons/lava_pool.png"),
        Kind::MagmaRavine => include_bytes!("../../assets/icons/magma_ravine.png"),
    }
}

/// The size and the pixels of a PNG file, four bytes each.
fn decode(file: &[u8]) -> (usize, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .expect("icon header");
    let mut pixels = vec![0; reader.output_buffer_size().expect("icon size")];
    let info = reader.next_frame(&mut pixels).expect("icon pixels");
    assert_eq!(info.width, info.height);
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgba, png::BitDepth::Eight)
    );
    (info.width as usize, pixels)
}

pub fn image(kind: Kind) -> ColorImage {
    let (size, pixels) = decode(file(kind));
    assert_eq!(size, SIZE);
    ColorImage::from_rgba_unmultiplied([size, size], &pixels)
}

const LOGO: &[u8] = include_bytes!("../../assets/app/goats-32.png");
const SMALL_LOGO: &[u8] = include_bytes!("../../assets/app/goats-16.png");

/// The program's icon for the taskbar.
pub fn window_icon() -> IconData {
    let (size, rgba) = decode(LOGO);
    IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

/// The program's icon as a texture, 16 or 32 pixels wide.
pub fn logo(ctx: &Context, small: bool) -> TextureHandle {
    let id = Id::new(("logo", small));
    if let Some(texture) = ctx.data(|data| data.get_temp(id)) {
        return texture;
    }
    let (size, pixels) = decode(if small { SMALL_LOGO } else { LOGO });
    let image = ColorImage::from_rgba_unmultiplied([size, size], &pixels);
    let texture = ctx.load_texture("logo", image, TextureOptions::NEAREST);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads() {
        for &kind in Kind::ALL {
            assert!(image(kind).pixels.iter().any(|p| p.a() > 0), "{kind:?}");
        }
        assert_eq!((decode(LOGO).0, decode(SMALL_LOGO).0), (32, 16));
    }
}
