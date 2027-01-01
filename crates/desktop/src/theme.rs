//! Mockaw's colours, the palette of itsmeyaw.id: navy greys with cobalt as the accent, and a dark
//! theme from the same hues. Also the shapes, the text and the distances all views share.

use mockaw_core::Method;
use rune::{Color, Shadow, TextStyle};
use rune_kit::{
    ButtonMetrics, CheckboxColors, CheckboxMetrics, ControlSize, DialogMetrics, FieldMetrics,
    Glyphs, IconButtonMetrics, Kit, MenuMetrics, PaletteFocus, PaletteSeed, PopupRowMetrics,
    Radius, SegmentedLook, SegmentedMetrics, SelectMetrics, StateColors, SwitchLook,
    legible_on_all,
};

use rune_kit::syntax::{Syntax, SyntaxTheme};

use crate::motion;
use crate::views::widgets::lucide;

/// The distances between things, in points. They are steps of one scale, 4, 8, 12, 16, 24, 32, 48,
/// 64, 96, 128, 192, 256, 384, 512, of which no two are closer than a quarter. A gap, a padding or
/// a margin is one of these or 0. Widths that nothing else decides come from the scale too.
///
/// A distance says what belongs together: there is always more space around a group than in it.
/// The words of a list, a title, a field and a text all start [`EDGE`] from the edge of their
/// pane: a list is [`NEAR`] from it, and so are the words from the edge of their row.
///
/// [`EDGE`]: space::EDGE
/// [`NEAR`]: space::NEAR
pub(crate) mod space {
    /// Within one thing: a name and its second line, an icon and its word, a field and its hint.
    /// Also between the rows of a list.
    pub(crate) const TIGHT: f32 = 4.0;
    /// Controls side by side, and the padding of a row.
    pub(crate) const NEAR: f32 = 8.0;
    /// The columns of a table, and what is between two things and a group.
    pub(crate) const APART: f32 = 12.0;
    /// The fields of a form.
    pub(crate) const FIELD: f32 = 16.0;
    /// The edge of a pane and all it holds. Dialogs have the same from the kit.
    pub(crate) const EDGE: f32 = 16.0;
    /// Groups without a line between them.
    pub(crate) const GROUP: f32 = 24.0;
    /// The parts of a page.
    pub(crate) const PART: f32 = 32.0;
}

/// Heights, in points. They are not distances: a control is as high as its line needs.
pub(crate) mod size {
    /// A control in a row or a line of text, such as a button in a row of a list.
    pub(crate) const SMALL: f32 = 24.0;
    /// Every other control, and a row of one line.
    pub(crate) const CONTROL: f32 = 28.0;
    /// The strip at the top of the window.
    pub(crate) const STRIP: f32 = 36.0;
    /// The header of a pane.
    pub(crate) const HEADER: f32 = 48.0;
    /// An icon beside words.
    pub(crate) const ICON: f32 = 14.0;
    /// The icon of a button that has nothing else.
    pub(crate) const ICON_ALONE: f32 = 15.0;
}

struct Colors {
    /// The window, behind the panel.
    shell: u32,
    /// What is worked in. Fields and buttons have its colour too.
    panel: u32,
    /// What lies over the panel, and what is selected on the shell.
    raised: u32,
    /// What is set into the panel, and the selected one of some tabs.
    well: u32,
    selected: u32,
    /// Over any surface under the pointer, and while pressed.
    hover: (u32, [f32; 2]),
    text: u32,
    muted: u32,
    faint: u32,
    accent: u32,
    /// The main action and what is on, with white on it.
    fill: u32,
    /// `fill` under the pointer.
    fill_hover: u32,
    /// The edge of `fill`.
    fill_edge: u32,
    focus: u32,
    /// Edges of fields.
    edge: u32,
    /// Lines that only divide.
    line: u32,
    /// Lines that divide on the shell.
    divider: u32,
    scrim: (u32, f32),
    /// The hair line around what is raised, as light as the alphas: panel, control, menu.
    hair: (u32, [f32; 3]),
    /// The shadows, as dark as these: near and far of a panel, of a control, of a menu.
    shade: (u32, [f32; 5]),
    /// Text, dot and fill of success, warning, danger and information.
    states: [[u32; 3]; 4],
    /// GET, POST, PUT and PATCH, DELETE, everything else.
    methods: [u32; 5],
}

const DARK: Colors = Colors {
    shell: 0x0006_0e1f,
    panel: 0x000f_1827,
    raised: 0x0016_2234,
    well: 0x001d_2a3f,
    selected: 0x0015_2f5a,
    hover: (0x00ba_cfef, [0.07, 0.12]),
    text: 0x00e9_edf3,
    muted: 0x00a4_b2c7,
    faint: 0x008b_99af,
    accent: 0x008b_bff9,
    fill: 0x0033_6dc2,
    fill_hover: 0x003a_74c8,
    fill_edge: 0x0043_89e4,
    focus: 0x008b_bff9,
    edge: 0x006d_7e98,
    line: 0x0024_2e3f,
    divider: 0x0029_3852,
    scrim: (0x0001_0309, 0.6),
    hair: (0x00c9_dcff, [0.2, 0.3, 0.25]),
    shade: (0, [0.3, 0.3, 0.4, 0.3, 0.3]),
    states: [
        [0x007c_d7ac, 0x0023_9d6a, 0x0007_2c19],
        [0x00f8_cb5b, 0x00d5_880c, 0x003a_1f04],
        [0x00fd_a6a7, 0x00e5_3943, 0x0049_0d12],
        [0x008b_bff9, 0x0043_89e4, 0x000c_1a3e],
    ],
    methods: [
        0x008b_bff9,
        0x00d0_b4e4,
        0x00f8_cb5b,
        0x00fd_a6a7,
        0x008e_ced4,
    ],
};

const LIGHT: Colors = Colors {
    shell: 0x00e3_eefb,
    panel: 0x00fc_fdfe,
    raised: 0x00fc_fdfe,
    well: 0x00e7_ecf3,
    selected: 0x00d9_eafd,
    hover: (0x002b_4872, [0.06, 0.11]),
    text: 0x0014_233c,
    muted: 0x0049_5971,
    faint: 0x0057_677e,
    accent: 0x0028_59a6,
    fill: 0x0028_59a6,
    fill_hover: 0x001f_478d,
    fill_edge: 0x001f_478d,
    focus: 0x002d_73d0,
    edge: 0x006a_7b95,
    line: 0x00e2_e6eb,
    divider: 0x00b6_c6db,
    scrim: (0x0013_2139, 0.28),
    hair: (0x0014_233c, [0.15, 0.25, 0.2]),
    shade: (0x0014_233c, [0.08, 0.04, 0.1, 0.08, 0.06]),
    states: [
        [0x000a_5c39, 0x0023_9d6a, 0x00e0_f9ec],
        [0x0084_4b07, 0x00d5_880c, 0x00fe_f3d5],
        [0x009b_0e21, 0x00e5_3943, 0x00fe_eded],
        [0x0018_3773, 0x0043_89e4, 0x00ec_f1f8],
    ],
    methods: [
        0x0028_59a6,
        0x0061_427d,
        0x0084_4b07,
        0x009b_0e21,
        0x0012_5d67,
    ],
};

/// Rune's kit in `colors`.
fn painted(colors: &Colors) -> Kit {
    let panel = Color::srgb(colors.panel);
    let accent = Color::srgb(colors.accent);
    let seed = PaletteSeed {
        bg: panel,
        fg: Color::srgb(colors.text),
        accent,
    };
    let focus = PaletteFocus::Custom(Color::srgb(colors.focus));
    let mut kit = Kit::from_palette_focus(seed, focus);
    let (over, [hover, pressed]) = colors.hover;
    let over = |alpha| kit.alpha(Color::srgb(over), alpha);
    let button = over(0.08);
    let (hover, pressed) = (over(hover), over(pressed));
    let (scrim, dim) = colors.scrim;
    let c = &mut kit.c;
    c.scrim = Color::srgb(scrim).alpha(dim);
    (c.bg_deep, c.page) = (Color::srgb(colors.shell), Color::srgb(colors.shell));
    let (raised, well) = (Color::srgb(colors.raised), Color::srgb(colors.well));
    (c.layer_01, c.layer_02, c.layer_03, c.layer_04) = (raised, well, well, panel);
    (c.surface_weak, c.surface_raised, c.surface_raised_base) = (raised, raised, raised);
    (c.surface_base, c.surface_disabled) = (well, well);
    // A light button is as its panel, a dark one a little lighter.
    c.bg_button_neutral = if kit.dark { button } else { panel };
    (c.hover, c.surface_hover, c.pressed) = (hover, hover, pressed);
    c.surface_raised_hover = Color::srgb(colors.selected);
    let muted = Color::srgb(colors.muted);
    (c.text_muted, c.text_weak, c.icon_muted, c.std_icon) = (muted, muted, muted, muted);
    let faint = Color::srgb(colors.faint);
    (c.text_faint, c.icon_faint, c.icon_weaker) = (faint, faint, faint);
    let fill = Color::srgb(colors.fill);
    (c.bg_contrast, c.bg_icon_button_contrast, c.bg_accent) = (fill, fill, fill);
    (c.text_contrast, c.icon_contrast) = (Color::WHITE, Color::WHITE);
    (c.submit_fg, c.submit_icon) = (Color::WHITE, Color::WHITE);
    // The main action is flat.
    c.submit_highlight = Color::TRANSPARENT;
    c.submit_hover = Color::srgb(colors.fill_hover);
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
fn visible(mut kit: Kit) -> Kit {
    let c = &kit.c;
    // What text is drawn on, and what it is drawn on where it is selected.
    let surfaces = [
        c.bg_base,
        c.bg_deep,
        c.layer_01,
        c.layer_02,
        c.surface_raised_hover,
    ];
    kit = kit.legible_text_on(&surfaces);
    let c = &mut kit.c;
    // Placeholders and switched off Routes are read too.
    c.text_faint = legible_on_all(c.text_faint, &surfaces, 4.5);
    for state in [&mut c.success, &mut c.warning, &mut c.danger, &mut c.info] {
        let mut under = surfaces.to_vec();
        under.push(state.bg);
        state.fg = legible_on_all(state.fg, &under, 4.5);
    }
    // Fields are told apart by their edge, not by their fill.
    c.border_base = legible_on_all(c.std_border, &surfaces, 3.0);
    // What cannot be used has a quieter edge, which can still be seen.
    c.border_disabled = mixed(c.border_disabled, c.border_base, 0.6);
    c.knob = c.border_base;
    c.knob_on = Color::WHITE;
    kit
}

/// `from` with a `share` of `to` in it, as the eye sees it.
fn mixed(from: Color, to: Color, share: f32) -> Color {
    let (from, to) = (from.to_oklab(), to.to_oklab());
    let lane = |lane: usize| from[lane] + (to[lane] - from[lane]) * share;
    Color::from_oklab(std::array::from_fn(lane))
}

/// A shadow that lies `y` points under what casts it.
fn shade(y: f32, blur: f32, color: Color) -> Shadow {
    Shadow {
        y,
        blur,
        color,
        ..Shadow::default()
    }
}

/// A line of `width` points just outside what has it.
fn ring(width: f32, color: Color) -> Shadow {
    Shadow {
        spread: width,
        color,
        ..Shadow::default()
    }
}

/// What lifts the panel, controls and menus, and the edge of fields.
fn lifted(kit: &mut Kit, colors: &Colors) {
    let (line, [panel, control, menu]) = colors.hair;
    let hair = |alpha| ring(0.5, Color::srgb(line).alpha(alpha));
    let (dark, [panel_near, panel_far, button, menu_near, menu_far]) = colors.shade;
    let dark = |alpha| Color::srgb(dark).alpha(alpha);
    // The rings have colours of their own.
    kit.ring = None;
    let edge = Shadow {
        inset: true,
        ..ring(1.0, kit.c.border_base)
    };
    let e = &mut kit.elevation;
    e.raised = vec![
        shade(2.0, 4.0, dark(panel_far)),
        shade(1.0, 2.0, dark(panel_near)),
        hair(panel),
    ];
    e.floating = vec![
        shade(8.0, 16.0, dark(menu_far)),
        shade(4.0, 8.0, dark(menu_near)),
        hair(menu),
    ];
    e.overlay = vec![
        shade(16.0, 32.0, dark(button)),
        shade(8.0, 16.0, dark(menu_near)),
        hair(menu),
    ];
    e.md.clone_from(&e.floating);
    let edge_of_fill = ring(0.5, Color::srgb(colors.fill_edge));
    if kit.dark {
        // Light falls on its upper edge.
        let light = shade(-0.5, 0.0, Color::srgb(line).alpha(0.1));
        e.button_neutral = vec![shade(1.0, 2.0, dark(button)), hair(control), light];
        e.button_contrast = vec![shade(1.0, 2.0, dark(button)), edge_of_fill];
    } else {
        let light = Shadow {
            inset: true,
            ..shade(1.0, 1.0, Color::WHITE.alpha(0.18))
        };
        e.button_neutral = vec![shade(1.0, 1.5, dark(button)), hair(control)];
        e.button_contrast = vec![shade(1.0, 1.5, dark(2.0 * button)), edge_of_fill, light];
    }
    (e.elements, e.switch_on, e.switch_off) = (Vec::new(), Vec::new(), Vec::new());
    kit.elevation = kit.elevation.clone().with_input([edge]);
}

/// What the kit draws inside its own controls.
const GLYPHS: Glyphs = Glyphs {
    check: &lucide::CHECK_BOLD,
    check_small: &lucide::CHECK,
    chevron_down: &lucide::CHEVRON_DOWN,
    chevron_up: &lucide::CHEVRON_UP,
    caret_right: &lucide::CHEVRON_RIGHT,
    triangle_down: &lucide::CHEVRON_DOWN,
    triangle_right: &lucide::CHEVRON_RIGHT,
    close: &lucide::X,
    clear: &lucide::X,
    copy: &lucide::COPY,
    search: &lucide::SEARCH,
    lock: &lucide::LOCK,
    eye: &lucide::EYE,
    eye_off: &lucide::EYE_OFF,
    circle_x: &lucide::CIRCLE_X,
    dash: &lucide::MINUS,
};

/// The sizes, corners and padding of the kit's buttons, fields and boxes to tick.
fn shaped(kit: &mut Kit) {
    let radius = kit.radius;
    let button = |height, padding_x, radius| ButtonMetrics {
        height,
        padding_x,
        radius,
        icon: size::ICON,
    };
    let mut buttons = ButtonMetrics::kit(kit);
    buttons.small = button(size::SMALL, space::NEAR, radius.sm);
    buttons.regular = button(size::CONTROL, space::APART, radius.md);
    let icon_button = |size, radius| IconButtonMetrics {
        size,
        radius,
        icon: size::ICON_ALONE,
    };
    let mut icon_buttons = IconButtonMetrics::kit(kit);
    icon_buttons.small = icon_button(size::SMALL, radius.sm);
    icon_buttons.regular = icon_button(size::CONTROL, radius.md);
    let checkbox = CheckboxColors {
        fill: kit.c.bg_accent,
        border: kit.c.bg_accent,
        mark: Color::WHITE,
        unchecked_border: Some(kit.c.border_base),
        radius: 3.0,
        ..CheckboxColors::kit(kit)
    };
    let m = &mut kit.metrics;
    (m.button, m.icon_button, m.checkbox) = (Some(buttons), Some(icon_buttons), Some(checkbox));
    kit.metrics.field = Some(FieldMetrics {
        height: size::CONTROL,
        focus_width: 2.0,
        ..FieldMetrics::kit(kit)
    });
    kit.metrics.checkbox_metrics = Some(CheckboxMetrics {
        gap: space::NEAR,
        label_line_height: kit.ty.ui.line_height,
        description_line_height: kit.ty.small.line_height,
        ..CheckboxMetrics::kit(kit)
    });
}

/// The same for what picks one of several and menus.
fn picking(kit: &mut Kit) {
    let selected = Some(kit.c.surface_raised_hover);
    kit.metrics.switch_look = Some(SwitchLook {
        track_border: 1.0,
        track_border_off: kit.c.border_base,
        ..SwitchLook::flat(kit)
    });
    kit.metrics.segmented = Some(SegmentedMetrics {
        height: size::CONTROL,
        padding_x: space::APART,
        ..SegmentedMetrics::kit(kit)
    });
    kit.metrics.segmented_look = Some(SegmentedLook {
        track_fill: Color::TRANSPARENT,
        track_border_width: 1.0,
        track_border_color: kit.c.border_base,
        indicator_fill: kit.c.bg_accent,
        indicator_border_width: 0.0,
        ..SegmentedLook::flat(kit)
    });
    kit.metrics.select = Some(SelectMetrics {
        chevron: size::ICON,
        chevron_box: 16.0,
    });
    kit.metrics.popup_row = Some(PopupRowMetrics {
        height: size::CONTROL,
        selected_fill: selected,
        ..PopupRowMetrics::kit(kit)
    });
    kit.metrics.menu = Some(MenuMetrics {
        selected_fill: selected,
        ..MenuMetrics::kit(kit)
    });
}

/// What leads: a name, a title, the words of a button.
const LEADS: f32 = 530.0;

/// The text of the kit and of all views. Nothing but a dialog's title is larger than the rest:
/// weight and colour say what leads.
fn worded(kit: &mut Kit) {
    let text = TextStyle::new(13.0, 440.0).lh(20.0);
    let small = TextStyle::new(12.0, 440.0).lh(16.0);
    let strong = |style| TextStyle {
        weight: LEADS,
        ..style
    };
    let ty = &mut kit.ty;
    (ty.ui, ty.body, ty.text_small) = (text, text, text);
    (ty.ui_medium, ty.body_medium, ty.text_small_medium) =
        (strong(text), strong(text), strong(text));
    // In fields, which are not high enough for a line of 20.
    ty.ui_compact = text.lh(16.0);
    (ty.small, ty.text_xsmall) = (small, small);
    (ty.small_medium, ty.text_xsmall_medium) = (strong(small), strong(small));
    ty.mono = TextStyle::new(12.0, 400.0).mono().lh(20.0);
}

/// The method and the path of a Route where they name it, such as in its tab.
pub(crate) fn naming(k: &Kit) -> TextStyle {
    TextStyle {
        weight: 500.0,
        ..k.ty.mono
    }
}

/// An address, a path or a header that is typed into a field of one line.
pub(crate) fn in_field(k: &Kit) -> TextStyle {
    k.ty.mono.lh(k.ty.ui_compact.line_height)
}

/// The text of an editor.
pub(crate) fn code() -> TextStyle {
    TextStyle::new(13.0, 400.0).mono().lh(20.0)
}

/// The colours of code, and that of the templates in it.
pub(crate) fn syntax(k: &Kit) -> (SyntaxTheme, Color) {
    let colors = if k.dark { &DARK } else { &LIGHT };
    let [key, number, template, _, string] = colors.methods.map(Color::srgb);
    let syntax = SyntaxTheme::from_kit(k)
        .with(Syntax::Property, key)
        .with(Syntax::String, string)
        .with(Syntax::Number, number);
    (syntax, template)
}

/// The title of a dialog, and of a pane that has nothing else to show.
pub(crate) fn leading() -> TextStyle {
    TextStyle::new(15.0, LEADS).lh(24.0)
}

/// What a pane says that has nothing to show.
pub(crate) fn heading() -> TextStyle {
    TextStyle {
        tracking: -0.19,
        ..TextStyle::new(19.0, LEADS).lh(26.0)
    }
}

/// What is typed into the command palette.
pub(crate) fn asked() -> TextStyle {
    TextStyle::new(15.0, 440.0).lh(20.0)
}

/// The keys of a command, at the end of its row.
pub(crate) fn keys() -> TextStyle {
    TextStyle::new(11.0, 440.0).lh(16.0)
}

#[derive(Clone)]
pub(crate) struct Theme {
    pub(crate) kit: Kit,
    colors: &'static Colors,
    /// What all of it follows from: whether it is dark, and has more contrast. What is kept from
    /// one frame to the next is built again when this changes.
    pub(crate) look: [bool; 2],
}

impl Theme {
    pub(crate) fn new(dark: bool, more_contrast: bool) -> Self {
        let colors = if dark { &DARK } else { &LIGHT };
        let mut kit = painted(colors);
        if more_contrast {
            kit = kit.increased_contrast();
        }
        // Tabs that share a width stay readable when one name is longer than its share.
        kit.segments_fit_labels = true;
        // 2 a badge, 4 small controls, 6 controls and rows, 10 the panel, 12 a dialog.
        kit.radius = Radius {
            xs: 2.0,
            sm: 4.0,
            md: 6.0,
            lg: 10.0,
            xl: 12.0,
        };
        motion::kit(&mut kit);
        worded(&mut kit);
        kit = visible(kit);
        lifted(&mut kit, colors);
        kit.glyph = GLYPHS;
        shaped(&mut kit);
        picking(&mut kit);
        let look = [dark, more_contrast];
        Self { kit, colors, look }
    }

    /// The kit dialogs are built with. They have no line above their buttons.
    pub(crate) fn dialog(&self) -> Kit {
        let mut kit = self.kit.clone();
        kit.c.border_base = Color::TRANSPARENT;
        kit.metrics.dialog = Some(DialogMetrics {
            radius: kit.radius.xl,
            title: Some(leading()),
            // As high as the line of the title, so that both are centred on it.
            close_button_size: Some(ControlSize::Small),
            ..DialogMetrics::kit(&kit)
        });
        kit
    }

    /// The line between two tabs of the strip, which are on the shell.
    pub(crate) fn divider(&self) -> Color {
        Color::srgb(self.colors.divider)
    }

    /// The colour of a row on `surface` under the pointer. It is solid, as buttons on it cover words.
    pub(crate) fn hovered(&self, surface: Color) -> Color {
        /// How much of the accent is in it.
        const TINT: f32 = 0.06;
        mixed(surface, self.kit.c.bg_accent, TINT)
    }

    /// The colour of a row in the panel that is selected or else under the pointer, in every list.
    pub(crate) fn row(&self, selected: bool) -> Color {
        if selected {
            self.kit.c.surface_raised_hover
        } else {
            self.hovered(self.kit.c.bg_base)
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
    fn surfaces(theme: &Theme) -> [Color; 6] {
        let c = &theme.kit.c;
        [
            c.bg_base,
            c.bg_deep,
            c.layer_01,
            c.layer_02,
            c.surface_raised,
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
            let hovered = [c.bg_base, c.bg_deep].map(|surface| theme.hovered(surface));
            for (name, color) in tokens {
                for (number, surface) in surfaces(&theme).into_iter().chain(hovered).enumerate() {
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
                reads("switch that is off", c.border_base, surface, 3.0);
                reads("switch that is on", c.bg_accent, surface, 3.0);
            }
            // Of what cannot be used: the kit gives it to check boxes and switches.
            for surface in [c.bg_base, c.layer_01, c.surface_disabled] {
                reads("edge that is off", c.border_disabled, surface, 2.0);
            }
            let (off, on) = (c.border_disabled, c.border_base);
            let quiet = contrast(off, c.layer_01) * 1.5 < contrast(on, c.layer_01);
            assert!(quiet, "dark: {dark}");
            let update = c.bg_icon_button_contrast;
            reads("update button", update, c.layer_01, 3.0);
            reads("its icon", c.submit_icon, update, 3.0);
            reads("knob that is off", c.knob, c.layer_04, 3.0);
            reads("knob that is on", c.knob_on, c.bg_accent, 3.0);
        }
    }

    /// Views that still have distances of their own. Whoever works on one takes it off.
    const NOT_YET: [&str; 0] = [];

    /// The calls in `source` that set a distance to a number other than 0.
    fn literal_distances(source: &str) -> Vec<String> {
        let names = [
            "gap", "padding", "px", "py", "pt", "pb", "pl", "pr", "m", "mx", "my", "mt", "mb",
            "ml", "mr",
        ];
        let calls = source.match_indices('(').filter_map(|(at, _)| {
            let name = source[..at].rsplit('.').next().unwrap_or_default();
            let value = source[at + 1..].split(')').next().unwrap_or_default();
            let literal = |c: char| c.is_ascii_digit();
            let mut words = value.split(|c: char| !(c.is_alphanumeric() || "_.:".contains(c)));
            let number = |w: &str| w.starts_with(literal) && w.parse() != Ok(0.0_f32);
            (names.contains(&name) && words.any(number)).then(|| format!(".{name}({value})"))
        });
        calls.collect()
    }

    #[test]
    fn views_take_every_distance_from_the_scale() {
        assert_eq!(
            literal_distances("a.gap(2.0).px(0.0).py(space::NEAR).w(3.0).mr(-4.0).pl(a * 2.0)"),
            [".gap(2.0)", ".mr(-4.0)", ".pl(a * 2.0)"]
        );
        let views = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views");
        let (mut folders, mut found) = (vec![views.clone()], Vec::new());
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("the views") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let source = std::fs::read_to_string(&path).expect("a source file");
                let name = path.strip_prefix(&views).expect("a view");
                let name = name.to_string_lossy().replace('\\', "/");
                let distances = literal_distances(&source);
                assert!(
                    distances.is_empty() || NOT_YET.contains(&name.as_str()),
                    "{name}: {distances:?} are not from `theme::space`"
                );
                found.extend((!distances.is_empty()).then_some(name));
            }
        }
        found.sort();
        assert_eq!(found, NOT_YET, "these are done: take them off the list");
    }
}
