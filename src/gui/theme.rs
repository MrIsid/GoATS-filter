//! The colour themes of the window.

use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::Color32;

pub struct Theme {
    pub name: &'static str,
    pub dark: bool,
    pub background: Color32,
    /// Panels beside the map.
    pub card: Color32,
    /// The menu, tab and status bars.
    pub bar: Color32,
    /// Text fields.
    pub field: Color32,
    pub control: Color32,
    /// Lines between panels.
    pub line: Color32,
    pub faint: Color32,
    pub text: Color32,
    pub bright: Color32,
    pub accent: Color32,
    pub danger: Color32,
    /// Text on a button filled with "accent" or "danger".
    pub on_accent: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub static THEMES: [Theme; 7] = [
    Theme {
        name: "Dark",
        dark: true,
        background: hex(0x18181A),
        card: hex(0x1F1F22),
        bar: hex(0x252529),
        field: hex(0x141416),
        control: hex(0x343439),
        line: hex(0x3A3A40),
        faint: hex(0x8C8C94),
        text: hex(0xC8C8CE),
        bright: hex(0xECECF0),
        accent: hex(0x4EBE80),
        danger: hex(0xE05C5C),
        on_accent: hex(0x0C140F),
    },
    Theme {
        name: "Midnight",
        dark: true,
        background: hex(0x0F1524),
        card: hex(0x151D30),
        bar: hex(0x1B253B),
        field: hex(0x0B101C),
        control: hex(0x2A3754),
        line: hex(0x2F3D5C),
        faint: hex(0x8896B5),
        text: hex(0xC3CDE2),
        bright: hex(0xEDF2FC),
        accent: hex(0x5CA8F5),
        danger: hex(0xEC6A74),
        on_accent: hex(0x08101E),
    },
    Theme {
        name: "Nether",
        dark: true,
        background: hex(0x1B1112),
        card: hex(0x241718),
        bar: hex(0x2D1D1E),
        field: hex(0x150C0D),
        control: hex(0x462D2D),
        line: hex(0x4E3333),
        faint: hex(0xA88D89),
        text: hex(0xDCC9C4),
        bright: hex(0xF8ECE8),
        accent: hex(0xF0933C),
        danger: hex(0xEE6259),
        on_accent: hex(0x1C0F06),
    },
    Theme {
        name: "The End",
        dark: true,
        background: hex(0x17131F),
        card: hex(0x1E1929),
        bar: hex(0x262034),
        field: hex(0x110E18),
        control: hex(0x393050),
        line: hex(0x40375A),
        faint: hex(0x978DB0),
        text: hex(0xCFC8DF),
        bright: hex(0xF2EEFA),
        accent: hex(0xBE8CF2),
        danger: hex(0xEE6B85),
        on_accent: hex(0x140C1E),
    },
    Theme {
        name: "High contrast",
        dark: true,
        background: hex(0x000000),
        card: hex(0x000000),
        bar: hex(0x0A0A0A),
        field: hex(0x000000),
        control: hex(0x2C2C2C),
        line: hex(0x8A8A8A),
        faint: hex(0xC4C4C4),
        text: hex(0xF2F2F2),
        bright: hex(0xFFFFFF),
        accent: hex(0x5CF29A),
        danger: hex(0xFF8080),
        on_accent: hex(0x000000),
    },
    Theme {
        name: "Light",
        dark: false,
        background: hex(0xF4F4F6),
        card: hex(0xFBFBFC),
        bar: hex(0xE9E9ED),
        field: hex(0xFFFFFF),
        control: hex(0xDADAE0),
        line: hex(0xCFCFD6),
        faint: hex(0x5F5F6A),
        text: hex(0x35353D),
        bright: hex(0x121216),
        accent: hex(0x17713F),
        danger: hex(0xBC2F2F),
        on_accent: hex(0xFFFFFF),
    },
    Theme {
        name: "Sand",
        dark: false,
        background: hex(0xF5EFE0),
        card: hex(0xFBF7EC),
        bar: hex(0xEAE1CC),
        field: hex(0xFFFDF6),
        control: hex(0xDCD0B5),
        line: hex(0xD0C3A5),
        faint: hex(0x665C46),
        text: hex(0x433B2B),
        bright: hex(0x211C12),
        accent: hex(0x8A4B12),
        danger: hex(0xB02E26),
        on_accent: hex(0xFFFFFF),
    },
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn theme() -> &'static Theme {
    &THEMES[CURRENT.load(Ordering::Relaxed)]
}

/// Takes effect for the colours drawn from now on; "apply_theme" does the same for egui's own widgets.
pub fn choose(index: usize) {
    CURRENT.store(index.min(THEMES.len() - 1), Ordering::Relaxed);
}

pub fn by_name(name: &str) -> Option<usize> {
    THEMES.iter().position(|theme| theme.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast ratio of WCAG 2: 1 for equal colours, 21 for black on white.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let c = eframe::egui::Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
        };
        (light(a) / light(b)).max(light(b) / light(a))
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        for t in &THEMES {
            for (surface, under) in [("background", t.background), ("card", t.card), ("bar", t.bar)] {
                for (name, color) in [
                    ("text", t.text),
                    ("bright", t.bright),
                    ("faint", t.faint),
                    ("accent", t.accent),
                    ("danger", t.danger),
                ] {
                    let ratio = contrast(color, under);
                    assert!(ratio >= 4.5, "{}: {name} on {surface} is {ratio:.2}", t.name);
                }
            }
            for (name, color, under) in [
                ("text on a control", t.text, t.control),
                ("text on accent", t.on_accent, t.accent),
                ("text on danger", t.on_accent, t.danger),
            ] {
                let ratio = contrast(color, under);
                assert!(ratio >= 4.5, "{}: {name} is {ratio:.2}", t.name);
            }
        }
    }
}
