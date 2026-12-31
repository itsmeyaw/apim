//! Mockaw's colours: the palette of itsmeyaw.id, navy greys with cobalt as the accent. Its dark
//! theme is our own, from the same hues.

use mockaw_core::Method;
use rune::{Color, TextStyle};
use rune_kit::{
    ButtonMetrics, CalloutMetrics, CheckboxColors, ControlSize, DialogMetrics, FieldMetrics, Kit,
    PaletteFocus, PaletteSeed, StateColors, SwitchLook, legible_on_all,
};

use crate::motion;

/// The distances between things, in points: the closer two belong, the smaller.
pub(crate) mod space {
    /// A name and its field, a field and its hint.
    pub(crate) const TIGHT: f32 = 4.0;
    /// Controls side by side, and a title and what is under it.
    pub(crate) const NEAR: f32 = 8.0;
    /// The fields of a form.
    pub(crate) const FIELD: f32 = 12.0;
    /// The edge of a pane and all it holds. Dialogs have the same from the kit.
    pub(crate) const EDGE: f32 = 16.0;
    /// Groups, each with a title or a meaning of its own.
    pub(crate) const GROUP: f32 = 24.0;
    /// Groups that hold groups, where there is height for it.
    pub(crate) const PART: f32 = 32.0;
}

struct Colors {
    background: u32,
    /// Surfaces above the window, from the sidebar up.
    layers: [u32; 4],
    selected: u32,
    text: u32,
    muted: u32,
    faint: u32,
    accent: u32,
    /// Edges of fields and buttons.
    edge: u32,
    /// Lines that only divide.
    line: u32,
    /// Text, edge and fill of success, warning, danger and information.
    states: [[u32; 3]; 4],
    /// GET, POST, PUT and PATCH, DELETE, everything else.
    methods: [u32; 5],
}

const DARK: Colors = Colors {
    background: 0x000e_1624,
    layers: [0x0016_1f2f, 0x001e_293c, 0x0025_3247, 0x002d_3b52],
    selected: 0x0013_2858,
    text: 0x00e9_edf3,
    muted: 0x009d_acc1,
    faint: 0x0085_93aa,
    accent: 0x008b_bff9,
    edge: 0x0063_738a,
    line: 0x002c_3b54,
    states: [
        [0x007c_d7ac, 0x000a_5c39, 0x0007_2c19],
        [0x00f8_cb5b, 0x0084_4b07, 0x003a_1f04],
        [0x00fd_a6a7, 0x009b_0e21, 0x0049_0d12],
        [0x008b_bff9, 0x0018_3773, 0x000c_1a3e],
    ],
    methods: [
        0x008b_bff9,
        0x00d0_b4e4,
        0x00f8_cb5b,
        0x00fd_a6a7,
        0x009d_acc1,
    ],
};

const LIGHT: Colors = Colors {
    background: 0x00f8_f9fb,
    layers: [0x00e9_edf3, 0x00db_e2ec, 0x00db_e2ec, 0x00c9_d3e3],
    selected: 0x00ca_e1fa,
    text: 0x0014_233c,
    muted: 0x0049_5971,
    faint: 0x0063_738a,
    accent: 0x0028_59a6,
    edge: 0x0063_738a,
    line: 0x00c9_d3e3,
    states: [
        [0x000a_5c39, 0x007c_d7ac, 0x00e0_f9ec],
        [0x0084_4b07, 0x00f8_cb5b, 0x00fe_f3d5],
        [0x009b_0e21, 0x00fd_a6a7, 0x00fe_eded],
        [0x0018_3773, 0x008b_bff9, 0x00ec_f1f8],
    ],
    methods: [
        0x0028_59a6,
        0x0061_427d,
        0x0084_4b07,
        0x009b_0e21,
        0x0049_5971,
    ],
};

/// Rune's kit in `colors`.
fn painted(colors: &Colors) -> Kit {
    let accent = Color::srgb(colors.accent);
    let seed = PaletteSeed {
        bg: Color::srgb(colors.background),
        fg: Color::srgb(colors.text),
        accent,
    };
    let mut kit = Kit::from_palette_focus(seed, PaletteFocus::Accent);
    let c = &mut kit.c;
    let [one, two, three, four] = colors.layers.map(Color::srgb);
    (c.layer_01, c.layer_02, c.layer_03, c.layer_04) = (one, two, three, four);
    (c.surface_weak, c.surface_raised, c.surface_raised_base) = (one, one, one);
    (c.surface_base, c.surface_disabled, c.bg_button_neutral) = (two, two, one);
    // The kit's rows show with `pressed` that they are selected.
    let selected = Color::srgb(colors.selected);
    (c.surface_raised_hover, c.pressed) = (selected, selected);
    let muted = Color::srgb(colors.muted);
    (c.text_muted, c.text_weak, c.icon_muted, c.std_icon) = (muted, muted, muted, muted);
    let faint = Color::srgb(colors.faint);
    (c.text_faint, c.icon_faint, c.icon_weaker) = (faint, faint, faint);
    (c.bg_contrast, c.bg_icon_button_contrast) = (accent, accent);
    c.std_border = Color::srgb(colors.edge);
    let line = Color::srgb(colors.line);
    (c.border_muted, c.border_weak, c.border_disabled) = (line, line, line);
    let states = [&mut c.success, &mut c.warning, &mut c.danger, &mut c.info];
    for (state, [fg, border, bg]) in states.into_iter().zip(colors.states) {
        *state = StateColors {
            bg: Color::srgb(bg),
            fg: Color::srgb(fg),
            border: Color::srgb(border),
            icon: Color::srgb(fg),
        };
    }
    kit
}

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
    kit.metrics.checkbox = Some(CheckboxColors {
        fill: kit.c.bg_accent,
        border: kit.c.bg_accent,
        mark: kit.c.bg_base,
        unchecked_border: Some(kit.c.border_base),
        ..CheckboxColors::kit(&kit)
    });
    // A button is as high as the field it is beside.
    let mut buttons = ButtonMetrics::kit(&kit);
    buttons.regular.height = FieldMetrics::kit(&kit).height;
    // As large as in menus and tabs, whose words are as large as a button's.
    buttons.regular.icon = 14.0;
    kit.metrics.button = Some(buttons);
    kit.metrics.callout = Some(CalloutMetrics {
        padding_x: space::EDGE,
        ..CalloutMetrics::kit(&kit)
    });
    kit.metrics.switch_look = Some(SwitchLook {
        track_border: 1.0,
        track_border_off: kit.c.text_muted,
        ..SwitchLook::flat(&kit)
    });
    kit
}

/// The name of what is in front: the Environment and a dialog.
pub(crate) fn leading() -> TextStyle {
    TextStyle::new(18.0, 600.0).lh(24.0)
}

#[derive(Clone)]
pub(crate) struct Theme {
    pub(crate) kit: Kit,
    colors: &'static Colors,
}

impl Theme {
    pub(crate) fn new(dark: bool, more_contrast: bool) -> Self {
        let colors = if dark { &DARK } else { &LIGHT };
        let kit = painted(colors);
        let mut kit = if more_contrast {
            kit.increased_contrast()
        } else {
            kit
        };
        // Tabs that share a width stay readable when one name is longer than its share.
        kit.segments_fit_labels = true;
        motion::kit(&mut kit);
        Self {
            kit: visible(&kit),
            colors,
        }
    }

    /// The kit dialogs are built with. The line above their buttons only divides, so it is a
    /// quiet one.
    pub(crate) fn dialog(&self) -> Kit {
        let mut kit = self.kit.clone();
        kit.c.border_base = kit.c.border_muted;
        kit.metrics.dialog = Some(DialogMetrics {
            title: Some(leading()),
            // As high as the line of the title, so that both are centred on it.
            close_button_size: Some(ControlSize::Regular),
            ..DialogMetrics::kit(&kit)
        });
        kit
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
    fn the_line_above_the_buttons_of_a_dialog_is_quiet_in_both_themes() {
        for dark in [true, false] {
            let kit = Theme::new(dark, false).dialog();
            let ratio = contrast(kit.c.border_base, kit.c.layer_01);
            assert!(ratio < 1.5, "{ratio:.2}, dark: {dark}");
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
            let update = c.bg_icon_button_contrast;
            reads("update button", update, c.layer_01, 3.0);
            reads("its icon", c.submit_icon, update, 3.0);
            reads("knob that is off", c.knob, c.layer_04, 3.0);
            reads("knob that is on", c.knob_on, c.bg_accent, 3.0);
        }
    }
}
