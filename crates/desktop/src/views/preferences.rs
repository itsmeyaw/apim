//! The dialog of the app's own settings. Every change applies at once, as in Mockoon.

use mockaw_server::MAX_TRANSACTIONS;
use rune::{El, FileDialogOptions, TextEdit, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, Field, Kit, NumberField, NumberFieldState,
    SegmentedControl, SelectOption, TextInput,
};

use crate::Window;
use crate::motion::sliding;
use crate::state::{Action, Settings, ThemeChoice, WatchMode};
use crate::theme::{Theme, space};
use crate::views::widgets::{
    Choice, copy_line, dialog, explain, explained, halves, labelled, named, select, toggle,
};
use crate::views::{hint, scrolling_within, section, update};

/// The dialog has two columns, which the smallest window has room for.
const WIDTH: f32 = 820.0;

/// What is in the fields of the dialog.
pub(crate) struct PreferenceFields {
    seed: TextEdit,
    seed_invalid: bool,
    prefix: TextEdit,
    limit: NumberFieldState,
}

impl PreferenceFields {
    fn new(settings: &Settings) -> Self {
        let mut limit = NumberFieldState::default();
        let kept = u32::try_from(settings.max_transactions).unwrap_or(u32::MAX);
        limit.set_value(Some(f64::from(kept)));
        let seed = settings.faker_seed.map(|seed| seed.to_string());
        Self {
            seed: TextEdit::new(seed.as_deref().unwrap_or_default()),
            seed_invalid: false,
            prefix: TextEdit::new(&settings.env_vars_prefix),
            limit,
        }
    }
}

pub(crate) fn open(window: &mut Window) {
    window.preferences = Some(PreferenceFields::new(&window.workspace.settings));
}

fn change(window: &mut Window, tx: &mut Tx, edit: impl FnOnce(&mut Settings)) {
    let mut settings = window.workspace.settings.clone();
    edit(&mut settings);
    window.dispatch(Action::Prefer(Box::new(settings)), tx);
}

/// The seed a text stands for. Negative numbers are taken as `start --faker-seed` takes them.
fn seed_in(text: &str) -> Result<Option<u64>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let signed = || text.parse::<i64>().map(i64::cast_unsigned);
    text.parse().or_else(|_| signed()).map(Some).map_err(drop)
}

fn appearance(window: &Window, theme: &Theme) -> El {
    let chosen = window.workspace.settings.theme;
    let index = ThemeChoice::ALL.iter().position(|&t| t == chosen);
    let mut control = SegmentedControl::new(&["System", "Dark", "Light"], index)
        .fit()
        .label("Theme")
        .on_pick(|window: &mut Window, index, tx| {
            if let Some(&picked) = ThemeChoice::ALL.get(index) {
                change(window, tx, |settings| settings.theme = picked);
            }
        });
    // The kit gives the ink of the chosen one to the one under the pointer too, which has no fill.
    if let Some(index) = index {
        control = control.segment_active_ink(index, theme.kit.c.text_contrast);
    }
    let control = control.build(&sliding(&theme.kit)).key("theme");
    // As wide as its words, not as the column.
    section("Appearance", None, vec![row().child(control)], theme)
}

fn watch_mode(window: &Window, theme: &Theme, layer: &mut Vec<El>) -> El {
    let options = [
        SelectOption::new("auto", "Reload, or ask if there are unsaved changes"),
        SelectOption::new("ask", "Always ask"),
        SelectOption::new("off", "Do nothing"),
    ];
    let choice = Choice {
        key: "watch",
        label: "When another program changes a file",
        options: &options,
        current: window.workspace.settings.watch.name(),
    };
    let settings = window.workspace.settings.clone();
    let choose = move |id: &str| {
        let mut settings = settings.clone();
        let picked = WatchMode::ALL.into_iter().find(|mode| mode.name() == id);
        settings.watch = picked.unwrap_or_default();
        Action::Prefer(Box::new(settings))
    };
    let k = &theme.kit;
    let control = select(window, &choice, choose, k, layer);
    labelled(choice.label, control, k)
}

fn choose_folder(window: &mut Window, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Folder for New Environments".into(),
        directory: window.workspace.storage_folder(),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, |window: &mut Window, answer, tx| match answer {
        Ok(Some(folder)) => change(window, tx, |s| s.storage_folder = Some(folder)),
        Ok(None) => {}
        Err(error) => {
            let message = format!("Cannot show the folder dialog: {error}.");
            window.dispatch(Action::Failed(message), tx);
        }
    });
}

fn storage_folder(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let folder = window.workspace.storage_folder();
    let shown = folder.map_or_else(|| "None".to_owned(), |f| f.display().to_string());
    // A path has no good place to wrap, so it loses its middle.
    let path = text(shown.clone())
        .key("storage-folder")
        .font(k.ty.mono)
        .color(k.c.text_muted)
        .selectable(true)
        .truncate_middle()
        .help_when_truncated(shown)
        .grow(1.0)
        .min_w(0.0);
    let choose = Button::new("Choose…")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(choose_folder)
        .build(k)
        .label("Choose the folder for new Environments")
        .key("storage-choose");
    let own = window.workspace.settings.storage_folder.is_some().then(|| {
        Button::new("Use the default")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|window: &mut Window, tx: &mut Tx| {
                change(window, tx, |s| s.storage_folder = None);
            })
            .build(k)
            .key("storage-default")
    });
    let line = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(path)
        .children(own)
        .child(choose);
    labelled("Folder for new Environments", line, k)
}

fn limit_field(fields: &PreferenceFields, k: &Kit) -> El {
    let most = u32::try_from(MAX_TRANSACTIONS).unwrap_or(u32::MAX);
    let limit = NumberField::new(&fields.limit)
        .label("Transactions per Environment")
        .min(1.0)
        .max(f64::from(most))
        .decimals(0)
        .allow_empty(false)
        .width(None)
        .on_edit_opt(|window: &mut Window| window.preferences.as_mut().map(|p| &mut p.limit))
        .on_change_text_tx(|window: &mut Window, text, tx: &mut Tx| {
            let number = text.and_then(|text| text.parse::<usize>().ok());
            if let Some(number) = number.filter(|n| (1..=MAX_TRANSACTIONS).contains(n)) {
                change(window, tx, |s| s.max_transactions = number);
            }
        })
        .build(k)
        .key("limit");
    labelled("Transactions kept", limit, k)
}

fn seed_field(fields: &PreferenceFields, k: &Kit) -> El {
    let seed = TextInput::new(&fields.seed)
        .label("Seed for fake data")
        .placeholder("Random")
        .invalid(fields.seed_invalid)
        .on_edit_opt(|window: &mut Window| window.preferences.as_mut().map(|p| &mut p.seed))
        .on_change(|window: &mut Window, tx: &mut Tx| {
            let Some(fields) = &mut window.preferences else {
                return;
            };
            let seed = seed_in(&fields.seed.text);
            fields.seed_invalid = seed.is_err();
            if let Ok(seed) = seed {
                change(window, tx, |s| s.faker_seed = seed);
            }
        })
        .width(None)
        .build(k)
        .key("seed");
    let words = "With a seed, Templates give the same random values after each start, for the same \
                 requests in the same order. Dates relative to now still move.";
    let seed = explain(seed, "input", words);
    let mut field = Field::new().label("Seed for fake data").control(seed);
    if fields.seed_invalid {
        field = field.error("Enter a whole number or leave it empty");
    }
    named(field, k)
}

fn prefix_field(fields: &PreferenceFields, k: &Kit) -> El {
    let prefix = TextInput::new(&fields.prefix)
        .label("Environment variable prefix")
        .text_style(k.ty.mono.lh(k.ty.ui_compact.line_height))
        .on_edit_opt(|window: &mut Window| window.preferences.as_mut().map(|p| &mut p.prefix))
        .on_change(|window: &mut Window, tx: &mut Tx| {
            let prefix = window.preferences.as_ref().map(|p| p.prefix.text.clone());
            if let Some(prefix) = prefix {
                change(window, tx, |s| s.env_vars_prefix = prefix);
            }
        })
        .width(None)
        .build(k)
        .key("prefix");
    labelled("Environment variable prefix", prefix, k)
}

fn prefix(fields: &PreferenceFields, theme: &Theme) -> El {
    let about = "Templates can read only the variables that start with this. Empty allows all.";
    col()
        .w_full()
        .gap(space::TIGHT)
        .child(prefix_field(fields, &theme.kit))
        .child(hint(about, theme))
}

/// The token of the Admin API, to copy into a client.
fn token(window: &Window, token: &str, k: &Kit) -> El {
    let copied = token.to_owned();
    let shown = text(token.to_owned())
        .key("admin-token")
        .font(k.ty.mono)
        .color(k.c.text_muted)
        .selectable(true)
        .truncate_middle()
        .help("Admin API token")
        .grow(1.0)
        .min_w(0.0);
    let copy = copy_line(window, "Copy token", copied, k).key("copy-token");
    row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(shown)
        .child(copy)
}

/// What sets one switch of the settings.
pub(super) fn set(
    settings: &Settings,
    set: fn(&mut Settings, bool),
) -> impl Fn(bool) -> Action + 'static {
    let settings = settings.clone();
    move |on| {
        let mut settings = settings.clone();
        set(&mut settings, on);
        Action::Prefer(Box::new(settings))
    }
}

fn servers(window: &Window, fields: &PreferenceFields, theme: &Theme) -> El {
    let k = &theme.kit;
    let settings = &window.workspace.settings;
    let verify = toggle(
        "Check the TLS certificate of the proxy target",
        "proxy-verify",
        settings.proxy_verify_tls,
        set(settings, |s, on| s.proxy_verify_tls = on),
        k,
    );
    let random = toggle(
        "Random latency, up to the one that is set",
        "random-latency",
        settings.random_latency,
        set(settings, |s, on| s.random_latency = on),
        k,
    );
    let rows = vec![
        halves(limit_field(fields, k), seed_field(fields, k)),
        prefix(fields, theme),
        verify,
        random,
    ];
    let about = "Restart a running Mock Server to apply changes made here.";
    section("Mock Servers", Some(about), rows, theme)
}

fn admin(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let settings = &window.workspace.settings;
    let admin = (
        "Admin API",
        "Clients with the token can read environment variables and Transactions, and change what \
         is served.",
    );
    let admin = explained(
        admin,
        "admin-api",
        settings.admin_api,
        set(settings, |s, on| s.admin_api = on),
        theme,
    );
    let mut rows = vec![admin];
    let shown = window.workspace.admin_token.as_ref();
    rows.extend(
        shown
            .filter(|_| settings.admin_api)
            .map(|shown| token(window, shown, k)),
    );
    section("Admin API", None, rows, theme)
}

pub(super) fn view(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some(fields) = &window.preferences else {
        return;
    };
    let k = &theme.kit;
    let watch = watch_mode(window, theme, layer);
    let done = row().w_full().justify_end().child(
        Button::new("Done")
            .variant(ButtonVariant::Submit)
            .on_press(|window: &mut Window| window.preferences = None)
            .build(k)
            .autofocus()
            .key("preferences-done"),
    );
    let files = vec![watch, storage_folder(window, theme)];
    let app = vec![
        appearance(window, theme),
        update::setting(window, theme),
        section("Files", None, files, theme),
    ];
    let served = vec![servers(window, fields, theme), admin(window, theme)];
    let groups = |groups: Vec<El>| col().w_full().gap(space::GROUP).children(groups);
    let body = col()
        .key("preferences")
        .shrink()
        .min_h(0.0)
        .child(halves(groups(app), groups(served)).gap(space::PART));
    let preferences = Dialog::new("preferences-dialog", "Settings")
        .width(WIDTH)
        .body_padded(true)
        .open(true)
        .on_close(|window: &mut Window| window.preferences = None)
        .child(scrolling_within(body, k))
        .footer(done);
    dialog(preferences, theme, layer);
}
