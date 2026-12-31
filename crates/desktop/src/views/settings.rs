//! The Environment's own settings: its name, where and how its Mock Server listens, and TLS.

use mockaw_core::{Environment, TlsType};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant};

use crate::Window;
use crate::state::{Action, Edit, Setting, TlsChange};
use crate::theme::Theme;
use crate::views::muted;
use crate::views::widgets::{
    Choice, Lens, Number, PathField, input, labelled, lens, number, number_lens, options,
    path_field, select, toggle,
};

fn setting(setting: Setting) -> Action {
    Action::Edit(Edit::Setting(setting))
}

fn tls(change: TlsChange) -> Action {
    setting(Setting::Tls(change))
}

fn heading(words: &str, theme: &Theme) -> El {
    text(words.to_owned())
        .font(theme.kit.ty.body_medium)
        .color(theme.kit.c.text_base)
}

/// A text setting with its name above it.
struct Text<'a> {
    key: &'a str,
    label: &'a str,
    hint: &'a str,
    edit: &'a TextEdit,
    change: fn(String) -> Action,
}

fn typed(field: &Text<'_>, lens: impl Lens, theme: &Theme) -> El {
    let k = &theme.kit;
    let change = field.change;
    let built = input(field.edit, lens, move |window: &mut Window, text, tx| {
        window.dispatch(change(text), tx);
    })
    .label(field.label.to_owned())
    .placeholder(field.hint.to_owned())
    .width(None)
    .build(k)
    .key(field.key.to_owned());
    labelled(field.label, built, k)
}

fn name_and_host(window: &Window, theme: &Theme) -> [El; 2] {
    let fields = &window.form.environment;
    let name = Text {
        key: "name",
        label: "Name",
        hint: "",
        edit: &fields.name,
        change: |name| setting(Setting::Name(name)),
    };
    let host = Text {
        key: "hostname",
        label: "Host",
        hint: "All interfaces",
        edit: &fields.hostname,
        change: |host| setting(Setting::Hostname(host)),
    };
    [
        typed(
            &name,
            lens(|window: &mut Window| Some(&mut window.form.environment.name)),
            theme,
        ),
        typed(
            &host,
            lens(|window: &mut Window| Some(&mut window.form.environment.hostname)),
            theme,
        ),
    ]
}

fn numbers(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let fields = &window.form.environment;
    let port = Number {
        label: "Port",
        state: &fields.port,
        limits: (0, u16::MAX.into()),
        unit: "",
    };
    let port = number(
        &port,
        number_lens(|window: &mut Window| Some(&mut window.form.environment.port)),
        |port| Edit::Setting(Setting::Port(u16::try_from(port).unwrap_or(u16::MAX))),
        k,
    )
    .key("port");
    let latency = Number {
        label: "Latency of every response",
        state: &fields.latency,
        limits: (0, u32::MAX),
        unit: "ms",
    };
    let latency = number(
        &latency,
        number_lens(|window: &mut Window| Some(&mut window.form.environment.latency)),
        |latency| Edit::Setting(Setting::Latency(latency)),
        k,
    )
    .key("environment-latency");
    row()
        .gap(16.0)
        .child(col().w(140.0).child(labelled("Port", port, k)))
        .child(labelled("Latency of every response", latency, k))
}

fn server(window: &Window, environment: &Environment, theme: &Theme) -> El {
    let k = &theme.kit;
    let fields = &window.form.environment;
    let prefix = Text {
        key: "prefix",
        label: "Path prefix",
        hint: "None",
        edit: &fields.prefix,
        change: |prefix| setting(Setting::Prefix(prefix)),
    };
    let prefix = typed(
        &prefix,
        lens(|window: &mut Window| Some(&mut window.form.environment.prefix)),
        theme,
    );
    let cors = toggle(
        "Answer CORS preflight requests",
        "cors",
        environment.cors,
        |on| setting(Setting::Cors(on)),
        k,
    );
    col()
        .key("server")
        .w_full()
        .gap(12.0)
        .items_start()
        .child(heading("Mock Server", theme))
        .children(name_and_host(window, theme).map(|field| col().w_full().child(field)))
        .child(numbers(window, theme))
        .child(col().w_full().child(prefix))
        .child(cors)
}

/// One TLS file, with its name above it.
fn file(
    (key, label): (&'static str, &'static str),
    edit: &TextEdit,
    change: fn(String) -> Action,
    lens: impl Lens,
    theme: &Theme,
) -> El {
    let field = PathField {
        key,
        label,
        edit,
        change,
    };
    let k = &theme.kit;
    col()
        .w_full()
        .child(labelled(label, path_field(&field, lens, k), k))
}

fn certificate_files(window: &Window, kind: TlsType, theme: &Theme) -> Vec<El> {
    let fields = &window.form.environment;
    let mut files = match kind {
        TlsType::Pfx => vec![file(
            ("pfx-path", "PFX file"),
            &fields.pfx_path,
            |path| tls(TlsChange::PfxPath(path)),
            |window: &mut Window| Some(&mut window.form.environment.pfx_path),
            theme,
        )],
        TlsType::Cert => vec![
            file(
                ("cert-path", "Certificate file"),
                &fields.cert_path,
                |path| tls(TlsChange::CertPath(path)),
                |window: &mut Window| Some(&mut window.form.environment.cert_path),
                theme,
            ),
            file(
                ("key-path", "Private key file"),
                &fields.key_path,
                |path| tls(TlsChange::KeyPath(path)),
                |window: &mut Window| Some(&mut window.form.environment.key_path),
                theme,
            ),
        ],
    };
    files.push(file(
        ("ca-path", "CA certificate file"),
        &fields.ca_path,
        |path| tls(TlsChange::CaPath(path)),
        |window: &mut Window| Some(&mut window.form.environment.ca_path),
        theme,
    ));
    files
}

/// The passphrase of the key or PFX file, masked until asked for.
fn passphrase(window: &Window, theme: &Theme) -> El {
    let k = &theme.kit;
    let shown = window.form.environment.passphrase_shown;
    let field = input(
        &window.form.environment.passphrase,
        lens(|window: &mut Window| Some(&mut window.form.environment.passphrase)),
        |window: &mut Window, passphrase, tx| {
            window.dispatch(tls(TlsChange::Passphrase(passphrase)), tx);
        },
    )
    .label("Passphrase")
    .placeholder("None")
    .secure()
    .revealed(shown)
    .width(None)
    .build(k)
    .key("passphrase");
    let (words, name) = if shown {
        ("Hide", "Hide the passphrase")
    } else {
        ("Show", "Show the passphrase")
    };
    let show = Button::new(words)
        .variant(ButtonVariant::Neutral)
        .on_press(move |window: &mut Window, _: &mut Tx| {
            window.form.environment.passphrase_shown = !shown;
        })
        .build(k)
        .label(name)
        .key("passphrase-shown");
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(show);
    col().w_full().child(labelled("Passphrase", line, k))
}

/// Where the certificate made by the app is, when it is the one that will be served.
fn self_signed(environment: &Environment, theme: &Theme) -> Option<El> {
    let options = &environment.tls_options;
    let own = match options.kind {
        TlsType::Pfx => !options.pfx_path.is_empty(),
        TlsType::Cert => !options.cert_path.is_empty() && !options.key_path.is_empty(),
    };
    let path = mockaw_server::Options::default().self_signed_certificate()?;
    if own {
        return None;
    }
    let k = &theme.kit;
    let shown = path.display().to_string();
    let copied = shown.clone();
    let copy = Button::new("Copy path")
        .variant(ButtonVariant::Neutral)
        .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(copied.clone()))
        .build(k)
        .label("Copy the certificate path")
        .key("copy-certificate");
    let words = "Without files of your own, the app serves its self-signed certificate. To make \
                 clients trust it, import this file. It is made at the first start with TLS.";
    Some(
        col()
            .key("self-signed")
            .w_full()
            .gap(6.0)
            .items_start()
            .child(muted(words, theme))
            .child(
                text(shown)
                    .key("certificate-path")
                    .font(k.ty.mono)
                    .color(k.c.text_base)
                    .wrap()
                    .w_full()
                    .selectable(true),
            )
            .child(copy),
    )
}

fn security(window: &Window, environment: &Environment, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let options_ = &environment.tls_options;
    let enabled = toggle(
        "Serve over HTTPS",
        "tls",
        options_.enabled,
        |on| tls(TlsChange::Enabled(on)),
        k,
    );
    let column = col()
        .key("tls-section")
        .w_full()
        .gap(12.0)
        .items_start()
        .child(heading("TLS", theme))
        .child(enabled);
    if !options_.enabled {
        return column;
    }
    let kinds = options(&[("CERT", "PEM certificate and key"), ("PFX", "PFX file")]);
    let choice = Choice {
        key: "tls-type",
        label: "Certificate format",
        options: &kinds,
        current: options_.kind.as_str(),
    };
    let choose = |id: &str| {
        let kind = serde_json::from_value(id.into()).unwrap_or(TlsType::Cert);
        tls(TlsChange::Kind(kind))
    };
    let kind = select(window, &choice, choose, k, layer);
    column
        .child(
            col()
                .w(260.0)
                .child(labelled("Certificate format", kind, k)),
        )
        .children(certificate_files(window, options_.kind, theme))
        .child(passphrase(window, theme))
        .children(self_signed(environment, theme))
}

pub(super) fn view(
    window: &Window,
    environment: &Environment,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let server = server(window, environment, theme);
    let security = security(window, environment, theme, layer);
    let column = col()
        .w_full()
        .max_w(560.0)
        .gap(24.0)
        .child(server)
        .child(security);
    col()
        .key("settings")
        .w_full()
        .h_full()
        .padding(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(column)
}
