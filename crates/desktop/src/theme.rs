//! Mockaw's colours. Each theme comes from three colours of our own, plus one per method group.

use mockaw_core::Method;
use rune::Color;
use rune_kit::{Kit, PaletteSeed};

struct Colors {
    background: u32,
    text: u32,
    accent: u32,
    /// GET, POST, PUT and PATCH, DELETE, everything else.
    methods: [u32; 5],
}

const DARK: Colors = Colors {
    background: 0x0015_181d,
    text: 0x00e5_e8ee,
    accent: 0x0045_c9b4,
    methods: [
        0x005c_c8e8,
        0x00b4_9cff,
        0x00f0_b45a,
        0x00ff_8c9b,
        0x00a7_b0bd,
    ],
};

const LIGHT: Colors = Colors {
    background: 0x00fb_fbfc,
    text: 0x001b_2028,
    accent: 0x000b_6e66,
    methods: [
        0x0008_6684,
        0x0062_3fc4,
        0x008a_5300,
        0x00b0_2440,
        0x0050_5b69,
    ],
};

#[derive(Clone)]
pub(crate) struct Theme {
    pub(crate) kit: Kit,
    colors: &'static Colors,
}

impl Theme {
    pub(crate) fn new(dark: bool, more_contrast: bool) -> Self {
        let colors = if dark { &DARK } else { &LIGHT };
        let kit = Kit::from_palette(PaletteSeed {
            bg: Color::srgb(colors.background),
            fg: Color::srgb(colors.text),
            accent: Color::srgb(colors.accent),
        });
        let mut kit = if more_contrast {
            kit.increased_contrast()
        } else {
            kit
        };
        // Tabs that share a width stay readable when one name is longer than its share.
        kit.segments_fit_labels = true;
        Self {
            kit: kit.legible_text(),
            colors,
        }
    }

    pub(crate) fn method(&self, method: Method) -> Color {
        let [get, post, put, delete, other] = self.colors.methods;
        Color::srgb(match method {
            Method::Get => get,
            Method::Post => post,
            Method::Put | Method::Patch => put,
            Method::Delete => delete,
            _ => other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG's contrast ratio of two colours.
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_text_colour_can_be_read_in_both_themes() {
        for dark in [true, false] {
            let theme = Theme::new(dark, false);
            assert!(theme.kit.text_short_of_floor().is_empty(), "dark: {dark}");
            let c = &theme.kit.c;
            for method in [
                Method::Get,
                Method::Post,
                Method::Put,
                Method::Delete,
                Method::All,
            ] {
                for surface in [c.bg_base, c.layer_01] {
                    let ratio = contrast(theme.method(method), surface);
                    assert!(ratio >= 4.5, "{method:?}, dark: {dark}: {ratio}");
                }
            }
        }
    }
}
