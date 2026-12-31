//! PROTOTYPE for issue #2: the main screen layout with one HTTP server running in the same process.
mod server;

use rune::tok::type_;
use rune::{AppSpec, Color, Cx, El, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, CodeEditor, Kit, PaletteSeed};

const ENVIRONMENTS: [&str; 3] = ["Shop", "Billing", "Accounts"];
const ROUTES: [(&str, &str); 5] = [
    ("GET", "/items"),
    ("POST", "/items"),
    ("GET", "/items/:id"),
    ("PUT", "/items/:id"),
    ("DELETE", "/items/:id"),
];
const VIEWS: [&str; 7] = [
    "Routes",
    "Data",
    "Callbacks",
    "Headers",
    "Logs",
    "Proxy",
    "Settings",
];

struct State {
    environment: usize,
    route: usize,
    view: usize,
    body: TextEdit,
}

fn init() -> State {
    State {
        environment: 0,
        route: 0,
        view: 0,
        body: TextEdit::new(server::BODY),
    }
}

fn kit(dark: bool) -> Kit {
    let (bg, fg, accent) = if dark {
        (0x0014_1a17, 0x00e8_efe9, 0x00f0_a35b)
    } else {
        (0x00fb_faf6, 0x001d_2621, 0x00b3_5a12)
    };
    Kit::from_palette(PaletteSeed {
        bg: Color::srgb(bg),
        fg: Color::srgb(fg),
        accent: Color::srgb(accent),
    })
}

fn choice(label: String, active: bool, k: &Kit, choose: impl Fn(&mut State) + 'static) -> El {
    let variant = if active {
        ButtonVariant::Neutral
    } else {
        ButtonVariant::Ghost
    };
    Button::new(label)
        .variant(variant)
        .on_press(choose)
        .build(k)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let k = &kit(cx.system_dark());
    let mut environments = col()
        .key("environments")
        .w(180.0)
        .h_full()
        .padding(8.0)
        .gap(4.0)
        .fill(k.c.layer_01);
    for (i, name) in ENVIRONMENTS.iter().enumerate() {
        environments =
            environments.child(choice((*name).into(), i == s.environment, k, move |s| {
                s.environment = i
            }));
    }
    let mut header = row()
        .key("header")
        .w_full()
        .padding(8.0)
        .gap(4.0)
        .items_center();
    for (i, name) in VIEWS.iter().enumerate() {
        header = header.child(choice((*name).into(), i == s.view, k, move |s| s.view = i));
    }
    let mut routes = col().key("routes").w(230.0).h_full().padding(8.0).gap(4.0);
    for (i, (method, path)) in ROUTES.iter().enumerate() {
        routes = routes.child(choice(
            format!("{method}  {path}"),
            i == s.route,
            k,
            move |s| s.route = i,
        ));
    }
    let (method, path) = ROUTES[s.route];
    let editor = col()
        .key("editor")
        .grow(1.0)
        .h_full()
        .padding(12.0)
        .gap(8.0)
        .child(
            text(format!("{method} {path}"))
                .font(type_::TITLE)
                .color(k.c.text_base),
        )
        .child(
            text(format!("Running on http://{}", server::ADDRESS))
                .font(type_::LABEL)
                .color(k.c.text_muted),
        )
        .child(
            CodeEditor::new(&s.body)
                .language("json")
                .on_edit(|s: &mut State| &mut s.body)
                .build(k),
        );
    let main = col()
        .grow(1.0)
        .h_full()
        .child(header)
        .child(row().w_full().grow(1.0).child(routes).child(editor));
    row()
        .w_full()
        .h_full()
        .fill(k.c.bg_base)
        .child(environments)
        .child(main)
}

fn main() {
    #[cfg(windows)]
    rune_update::win_install::cli::run_if_asked_with_product(
        || {
            Some(rune_update::win_install::product::ProductSpec::new(
                "Rune Footprint",
                "dev.apim.rune-footprint",
                "rune-footprint.exe",
                env!("CARGO_PKG_VERSION"),
            ))
        },
        || None,
    );
    std::thread::spawn(|| {
        if let Err(error) = server::run() {
            eprintln!("server stopped: {error}");
        }
    });
    rune::run(AppSpec::<State>::new(
        "Rune Footprint",
        (1100.0, 700.0),
        init,
        view,
    ));
}
