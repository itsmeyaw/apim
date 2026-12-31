//! The Environment's own settings: its name, where and how its Mock Server listens, and TLS.

use mockaw_core::{Environment, TlsType};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, glyphs};

use crate::Window;
use crate::state::{Action, Edit, Setting, TlsChange};
use crate::theme::{Theme, space};
use crate::views::widgets::{
    Choice, Lens, Number, PathField, explain, halves, input, labelled, lens, number, number_lens,
    options, path_field, select, toggle,
};
use crate::views::{hint, section};

fn setting(setting: Setting) -> Action {
    Action::Edit(Edit::Setting(setting))
}

fn tls(change: TlsChange) -> Action {
    setting(Setting::Tls(change))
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
    let name = typed(
        &name,
        lens(|window: &mut Window| Some(&mut window.form.environment.name)),
        theme,
    );
    let host = typed(
        &host,
        lens(|window: &mut Window| Some(&mut window.form.environment.hostname)),
        theme,
    );
    let words = "Empty listens on all available interfaces, so other computers may connect. \
                 127.0.0.1 keeps it to this computer.";
    [name, explain(host, "input", words)]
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
    let words = "Delays the answers of HTTP and CRUD Routes, and proxied ones. A Response adds its own \
                 latency.";
    let latency = explain(latency, "input", words);
    halves(
        labelled("Port", port, k),
        labelled("Latency of every response", latency, k),
    )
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
    let words = "With api/v1 here, the Route users answers at /api/v1/users.";
    let prefix = explain(prefix, "input", words);
    let cors = toggle(
        "Answer CORS preflight requests",
        "cors",
        environment.cors,
        |on| setting(Setting::Cors(on)),
        k,
    );
    let words = "When on, an OPTIONS request that no Route takes gets status 200 and CORS headers.";
    let cors = explain(cors, "cors", words);
    let [name, host] = name_and_host(window, theme);
    let fields = vec![name, host, numbers(window, theme), prefix, cors];
    section("Mock Server", None, fields, theme).key("server")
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
    labelled(label, path_field(&field, lens, k), k)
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
        .gap(space::NEAR)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(show);
    labelled("Passphrase", line, k)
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
        .icon(&glyphs::COPY)
        .variant(ButtonVariant::Neutral)
        .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(copied.clone()))
        .build(k)
        .label("Copy the certificate path")
        .key("copy-certificate");
    let words = "Without files of your own, Mockaw serves a self-signed certificate. Import this \
                 file into clients to make them trust it. Mockaw makes it at the first start with TLS.";
    Some(
        col()
            .key("self-signed")
            .w_full()
            .gap(space::NEAR)
            .items_start()
            .child(hint(words, theme))
            .child(
                text(shown)
                    .key("certificate-path")
                    .font(k.ty.mono)
                    .color(k.c.text_muted)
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
    let mut fields = vec![enabled];
    if !options_.enabled {
        return section("TLS", None, fields, theme).key("tls-section");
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
    fields.push(labelled("Certificate format", kind, k).max_w(260.0));
    fields.extend(certificate_files(window, options_.kind, theme));
    fields.push(passphrase(window, theme));
    fields.extend(self_signed(environment, theme));
    section("TLS", None, fields, theme).key("tls-section")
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
        .gap(space::GROUP)
        .child(server)
        .child(security);
    col()
        .key("settings")
        .w_full()
        .h_full()
        .padding(space::EDGE)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(column)
}
