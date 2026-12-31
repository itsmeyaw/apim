//! The Route list, with its Folders.

use mockaw_core::{Folder, Route, RouteType};
use rune::{El, ScrollSpec, col, el, icon, row, text};
use rune_kit::{ControlSize, ListRow};

use crate::state::{Action, Document, TreeItem, TreeRow};
use crate::theme::Theme;
use crate::views::{muted, send};

/// Points a Route moves to the right for each Folder around it.
const INDENT: f32 = 14.0;

/// What a Route is called where its method is shown.
pub(super) fn method_label(route: &Route) -> String {
    match route.kind {
        RouteType::Http => route.method.as_str().to_uppercase(),
        RouteType::Crud => "CRUD".to_owned(),
        RouteType::Ws => "WS".to_owned(),
    }
}

fn folder_row(folder: &Folder, open: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let uuid = folder.uuid.clone();
    let caret = if open {
        k.glyph.chevron_down
    } else {
        k.glyph.triangle_right
    };
    ListRow::new(folder.name.clone())
        .control_size(ControlSize::Small)
        .leading(icon(caret, 12.0).color(k.c.icon_muted))
        .on_press(send(move || Action::ToggleFolder(uuid.clone())))
        .build(k)
        // A row that can be pressed is a button to a screen reader, not only a list item.
        .role("button")
        .expanded(open)
        .key(folder.uuid.clone())
}

fn route_row(route: &Route, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let uuid = route.uuid.clone();
    let method = method_label(route);
    let path = format!("/{}", route.endpoint);
    let color = theme.method(route.method);
    let selected = document.route.as_deref() == Some(route.uuid.as_str());
    let disabled = document.disabled_routes.contains(&route.uuid);
    let note = if disabled {
        "Disabled"
    } else {
        route.documentation.as_str()
    }
    .to_owned();
    ListRow::new(format!("{method} {path}"))
        .control_size(ControlSize::Small)
        .selected(selected)
        .title_with({
            let (mono, strong, small) = (k.ty.mono, k.ty.small_medium, k.ty.small);
            let muted = k.c.text_muted;
            move |_, ink| {
                let title = row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(text(method).font(strong).color(color).w(52.0))
                    .child(text(path).font(mono).color(ink).truncate().grow(1.0));
                let note = (!note.is_empty())
                    .then(|| text(note).font(small).color(muted).truncate().w_full());
                col().w_full().py(3.0).gap(2.0).child(title).children(note)
            }
        })
        .on_press(send(move || Action::SelectRoute(uuid.clone())))
        .build(k)
        .role("button")
        .key(route.uuid.clone())
}

fn line(tree_row: &TreeRow<'_>, document: &Document, theme: &Theme) -> El {
    let content = match tree_row.item {
        TreeItem::Folder { folder, open } => folder_row(folder, open, theme),
        TreeItem::Route(route) => route_row(route, document, theme),
    };
    let depth = u16::try_from(tree_row.depth).unwrap_or(u16::MAX);
    let key = match tree_row.item {
        TreeItem::Folder { folder, .. } => &folder.uuid,
        TreeItem::Route(route) => &route.uuid,
    };
    row()
        .key(format!("line-{key}"))
        .w_full()
        .child(el().w(f32::from(depth) * INDENT))
        .child(col().grow(1.0).min_w(0.0).child(content))
}

pub(super) fn view(document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    // shortcut: every row is built on each redraw, use virtual rows if thousands of Routes lag.
    let rows = document.rows();
    let empty = rows.is_empty().then(|| muted("No Routes", theme).px(8.0));
    col()
        .key("routes")
        .w_full()
        .h_full()
        .child(
            text("Routes")
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .px(14.0)
                .py(8.0),
        )
        .child(
            col()
                .key("route-list")
                .role("list")
                .label("Routes")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(6.0)
                .gap(1.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows.iter().map(|r| line(r, document, theme)))
                .children(empty),
        )
}
