//! Mockaw's colours. Each theme comes from three colours of our own, plus one per method group.

use mockaw_core::Method;
use rune::Color;
use rune_kit::{Kit, PaletteSeed, SwitchLook, legible_on_all};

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

/// `kit` with text that can be read and controls whose edges and states can be seen, as WCAG asks.
fn visible(kit: &Kit) -> Kit {
    let c = &kit.c;
    // Lists and hovered rows are drawn on these, besides the window itself.
    let surfaces = [
        c.bg_base,
        c.bg_deep,
        c.layer_01,
        c.layer_02,
        c.surface_raised_hover,
    ];
    let mut kit = kit.legible_text_on(&surfaces);
    let c = &mut kit.c;
    // Placeholders and switched off Routes are read too.
    c.text_faint = legible_on_all(c.text_faint, &surfaces, 4.5);
    for state in [&mut c.success, &mut c.warning, &mut c.danger, &mut c.info] {
        let mut under = surfaces.to_vec();
        under.push(state.bg);
        state.fg = legible_on_all(state.fg, &under, 4.5);
    }
    // Fields and buttons are told apart by their edge, not by their fill.
    c.border_base = legible_on_all(c.std_border, &surfaces, 3.0);
    c.knob = c.text_muted;
    c.knob_on = c.bg_base;
    kit.metrics.switch_look = Some(SwitchLook {
        track_border: 1.0,
        track_border_off: kit.c.text_muted,
        ..SwitchLook::flat(&kit)
    });
    kit
}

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
            kit: visible(&kit),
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

    /// The surfaces text is drawn on.
    fn surfaces(theme: &Theme) -> [Color; 5] {
        let c = &theme.kit.c;
        [
            c.bg_base,
            c.bg_deep,
            c.layer_01,
            c.layer_02,
            c.surface_raised_hover,
        ]
    }

    #[track_caller]
    fn reads(what: &str, color: Color, on: Color, floor: f32) {
        assert!(color.a > 0.999 && on.a > 0.999, "{what} is translucent");
        let ratio = contrast(color, on);
        assert!(ratio >= floor, "{what}: {ratio:.2} < {floor}");
    }

    #[test]
    fn every_text_colour_can_be_read_on_every_surface_in_both_themes() {
        for (dark, more) in [(true, false), (false, false), (true, true), (false, true)] {
            let theme = Theme::new(dark, more);
            assert!(theme.kit.text_short_of_floor().is_empty(), "dark: {dark}");
            let c = &theme.kit.c;
            let tokens = [
                ("strong", c.text_strong),
                ("base", c.text_base),
                ("weak", c.text_weak),
                ("muted", c.text_muted),
                ("faint", c.text_faint),
                ("accent", c.text_accent),
                ("success", c.success.fg),
                ("warning", c.warning.fg),
                ("danger", c.danger.fg),
                ("info", c.info.fg),
                ("GET", theme.method(Method::Get)),
                ("POST", theme.method(Method::Post)),
                ("PUT", theme.method(Method::Put)),
                ("DELETE", theme.method(Method::Delete)),
                ("ALL", theme.method(Method::All)),
            ];
            for (name, color) in tokens {
                for (number, surface) in surfaces(&theme).into_iter().enumerate() {
                    reads(
                        &format!("{name} on {number}, dark: {dark}"),
                        color,
                        surface,
                        4.5,
                    );
                }
            }
            // Text on fills of its own.
            let filled = [
                ("contrast button", c.text_contrast, c.bg_contrast),
                ("inverse", c.text_inverse, c.bg_inverse),
                ("success callout", c.success.fg, c.success.bg),
                ("warning callout", c.warning.fg, c.warning.bg),
                ("danger callout", c.danger.fg, c.danger.bg),
                ("info callout", c.info.fg, c.info.bg),
            ];
            for (name, color, fill) in filled {
                reads(&format!("{name}, dark: {dark}"), color, fill, 4.5);
            }
        }
    }

    #[test]
    fn the_edges_of_controls_can_be_seen_in_both_themes() {
        for dark in [true, false] {
            let theme = Theme::new(dark, false);
            let c = &theme.kit.c;
            for surface in [c.bg_base, c.layer_01] {
                reads("field edge", c.border_base, surface, 3.0);
                reads("focus ring", c.border_focus, surface, 3.0);
                reads("switch that is off", c.text_muted, surface, 3.0);
                reads("switch that is on", c.bg_accent, surface, 3.0);
            }
            reads("knob that is off", c.knob, c.layer_04, 3.0);
            reads("knob that is on", c.knob_on, c.bg_accent, 3.0);
        }
    }
}
