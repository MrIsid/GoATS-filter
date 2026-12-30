//! The map's structure icons: 16 by 16 pixel art drawn for GoATS (assets/icons).

use eframe::egui::{Color32, ColorImage};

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

pub fn image(kind: Kind) -> ColorImage {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file(kind)))
        .read_info()
        .expect("icon header");
    let mut pixels = vec![0; reader.output_buffer_size().expect("icon size")];
    let info = reader.next_frame(&mut pixels).expect("icon pixels");
    assert_eq!((info.width, info.height), (SIZE as u32, SIZE as u32));
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgba, png::BitDepth::Eight)
    );
    let mut image = ColorImage::new([SIZE, SIZE], Color32::TRANSPARENT);
    for (pixel, rgba) in image.pixels.iter_mut().zip(pixels.chunks_exact(4)) {
        *pixel = Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads() {
        for &kind in Kind::ALL {
            assert!(image(kind).pixels.iter().any(|p| p.a() > 0), "{kind:?}");
        }
    }
}
