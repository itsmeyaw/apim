//! The dialog of the app's own settings. Every change applies at once, as in Mockoon.

use mockaw_server::MAX_TRANSACTIONS;
use rune::{El, FileDialogOptions, TextEdit, Tx, col, row, text};
use rune_kit::Kit;
use rune_kit::{
    Button, ButtonVariant, Dialog, Field, NumberField, NumberFieldState, SegmentedControl,
    SelectOption, TextInput,
};

use crate::Window;
use crate::state::{Action, Settings, ThemeChoice, WatchMode};
use crate::theme::Theme;
use crate::views::widgets::{Choice, labelled, select, toggle};
use crate::views::{title, update};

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

/// A group of settings under `head`. Its parts are further from each other than a name is from its
/// field, and groups are further still.
pub(super) fn section(head: El) -> El {
    col().w_full().gap(14.0).child(head)
}

/// A title with what it is about under it.
pub(super) fn titled(words: &str, about: &str, theme: &Theme) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(title(words, theme))
        .child(hint(about, theme))
}

/// A switch with what it does under its name.
pub(super) fn explained(switch: El, words: &str, theme: &Theme) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(switch)
        // In line with the name, past the switch.
        .child(col().w_full().pl(40.0).child(hint(words, theme)))
}

pub(super) fn hint(words: &str, theme: &Theme) -> El {
    text(words.to_owned())
        .font(theme.kit.ty.caption())
        .color(theme.kit.c.text_muted)
        .wrap()
        .w_full()
}

fn appearance(window: &Window, theme: &Theme) -> El {
    let chosen = window.workspace.settings.theme;
    let index = ThemeChoice::ALL.iter().position(|&t| t == chosen);
    let control = SegmentedControl::new(&["System", "Dark", "Light"], index)
        .fit()
        .label("Theme")
        .on_pick(|window: &mut Window, index, tx| {
            if let Some(&picked) = ThemeChoice::ALL.get(index) {
                change(window, tx, |settings| settings.theme = picked);
            }
        })
        .build(&theme.kit)
        .key("theme");
    section(title("Appearance", theme)).child(control)
}

fn watch_mode(window: &Window, theme: &Theme, layer: &mut Vec<El>) -> El {
    let options = [
        SelectOption::new("auto", "Reload, ask if there are unsaved edits"),
        SelectOption::new("ask", "Always ask"),
        SelectOption::new("off", "Do not watch"),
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
    let path = text(shown)
        .key("storage-folder")
        .font(k.ty.mono)
        .color(k.c.text_muted)
        .selectable(true)
        .wrap()
        .w_full();
    let mut line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(path))
        .child(
            Button::new("Choose…")
                .variant(ButtonVariant::Neutral)
                .on_press(choose_folder)
                .build(k)
                .label("Choose the folder for new Environments")
                .key("storage-choose"),
        );
    if window.workspace.settings.storage_folder.is_some() {
        line = line.child(
            Button::new("Use the app's folder")
                .variant(ButtonVariant::Ghost)
                .on_press(|window: &mut Window, tx: &mut Tx| {
                    change(window, tx, |s| s.storage_folder = None);
                })
                .build(k)
                .key("storage-default"),
        );
    }
    labelled("Folder for new Environments", line, k)
}

fn limit_field(fields: &PreferenceFields, k: &Kit) -> El {
    let most = u32::try_from(MAX_TRANSACTIONS).unwrap_or(u32::MAX);
    let limit = NumberField::new(&fields.limit)
        .label("Transactions kept for each Environment")
        .min(1.0)
        .max(f64::from(most))
        .decimals(0)
        .allow_empty(false)
        .width(Some(120.0))
        .on_edit_opt(|window: &mut Window| window.preferences.as_mut().map(|p| &mut p.limit))
        .on_change_text_tx(|window: &mut Window, text, tx: &mut Tx| {
            let number = text.and_then(|text| text.parse::<usize>().ok());
            if let Some(number) = number.filter(|n| (1..=MAX_TRANSACTIONS).contains(n)) {
                change(window, tx, |s| s.max_transactions = number);
            }
        })
        .build(k)
        .key("limit");
    labelled("Transactions kept for each Environment", limit, k)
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
        .width(Some(200.0))
        .build(k)
        .key("seed");
    let mut field = Field::new().label("Seed for fake data").control(seed);
    if fields.seed_invalid {
        field = field.error("Enter a whole number, or nothing");
    }
    field.build(k).gap(4.0)
}

fn prefix_field(fields: &PreferenceFields, k: &Kit) -> El {
    let prefix = TextInput::new(&fields.prefix)
        .label("Environment variable prefix")
        .on_edit_opt(|window: &mut Window| window.preferences.as_mut().map(|p| &mut p.prefix))
        .on_change(|window: &mut Window, tx: &mut Tx| {
            let prefix = window.preferences.as_ref().map(|p| p.prefix.text.clone());
            if let Some(prefix) = prefix {
                change(window, tx, |s| s.env_vars_prefix = prefix);
            }
        })
        .width(Some(200.0))
        .build(k)
        .key("prefix");
    labelled("Environment variable prefix", prefix, k)
}

fn numbers(fields: &PreferenceFields, theme: &Theme) -> El {
    let k = &theme.kit;
    let pair = row()
        .w_full()
        .gap(14.0)
        .items_start()
        // The longer name is never cut: its column is as wide as it needs.
        .child(col().child(limit_field(fields, k)))
        .child(col().grow(1.0).min_w(0.0).child(seed_field(fields, k)));
    let prefix = col()
        .w_full()
        .gap(4.0)
        .child(prefix_field(fields, k))
        .child(hint(
            "Templates read only environment variables whose name starts with this. Empty allows \
             every variable.",
            theme,
        ));
    col().w_full().gap(14.0).child(pair).child(prefix)
}

/// The token of the Admin API, to copy into a client.
fn token_rows(token: &str, k: &Kit) -> [El; 2] {
    let copied = token.to_owned();
    let shown = text(token.to_owned())
        .key("admin-token")
        .font(k.ty.mono)
        .color(k.c.text_base)
        .selectable(true)
        .wrap()
        .w_full();
    let copy = Button::new("Copy token")
        .variant(ButtonVariant::Neutral)
        .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(copied.clone()))
        .build(k)
        .key("copy-token");
    [shown, row().child(copy)]
}

/// A setting that is on or off.
pub(super) fn flag(
    settings: &Settings,
    (label, key, on): (&str, &str, bool),
    set: fn(&mut Settings, bool),
    k: &Kit,
) -> El {
    let settings = settings.clone();
    let change = move |on| {
        let mut settings = settings.clone();
        set(&mut settings, on);
        Action::Prefer(Box::new(settings))
    };
    toggle(label, key, on, change, k)
}

fn switches(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let settings = &window.workspace.settings;
    let flag = |label, key, on, set| flag(settings, (label, key, on), set, k);
    let admin = flag("Admin API", "admin-api", settings.admin_api, |s, on| {
        s.admin_api = on;
    });
    let column = col()
        .w_full()
        .gap(14.0)
        .child(flag(
            "Check the certificate of an HTTPS proxy target",
            "proxy-verify",
            settings.proxy_verify_tls,
            |s, on| s.proxy_verify_tls = on,
        ))
        .child(flag(
            "Random latency, up to the latency that is set",
            "random-latency",
            settings.random_latency,
            |s, on| s.random_latency = on,
        ))
        .child(explained(
            admin,
            "Lets a client that has the token read environment variables and Transactions, and \
             change what is served.",
            theme,
        ));
    let token = window.workspace.admin_token.as_ref();
    match token.filter(|_| settings.admin_api) {
        Some(token) => column.children(token_rows(token, k)),
        None => column,
    }
}

pub(super) fn view(window: &Window, theme: &Theme, layer: &mut Vec<El>) {
    let Some(fields) = &window.preferences else {
        return;
    };
    let k = &theme.kit;
    let watch = watch_mode(window, theme, layer);
    let done = row().w_full().justify_end().child(
        Button::new("Done")
            .variant(ButtonVariant::Contrast)
            .on_press(|window: &mut Window| window.preferences = None)
            .build(k)
            .key("preferences-done"),
    );
    let servers = titled(
        "Mock Servers",
        "A running Mock Server takes changes here when it is restarted.",
        theme,
    );
    let body = col()
        .key("preferences")
        .w_full()
        .gap(26.0)
        .child(appearance(window, theme))
        .child(update::setting(window, theme))
        .child(
            section(title("Files", theme))
                .child(watch)
                .child(storage_folder(window, theme)),
        )
        .child(
            section(servers)
                .child(numbers(fields, theme))
                .child(switches(window, theme)),
        );
    Dialog::new("preferences-dialog", "Settings")
        .width(520.0)
        .fit()
        .body_padded(true)
        .body_scrollable(true)
        .open(true)
        .on_close(|window: &mut Window| window.preferences = None)
        .child(body)
        .footer(done)
        .build(&theme.dialog(), layer);
}
