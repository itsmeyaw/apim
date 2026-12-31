//! The line at the bottom of the window.

use rune::{El, LiveRegion, col, el, row, text};

use crate::state::{Server, Workspace};
use crate::theme::{Theme, space};
use crate::views::update;

pub(super) fn view(workspace: &Workspace, theme: &Theme) -> El {
    let k = &theme.kit;
    let running = workspace
        .environments
        .iter()
        .filter(|e| matches!(e.server, Server::Running { .. }))
        .count();
    let servers = match running {
        1 => "1 Mock Server running".to_owned(),
        count => format!("{count} Mock Servers running"),
    };
    let small = |words: String| text(words).font(k.ty.small).color(k.c.text_muted);
    col()
        .w_full()
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(
            row()
                .key("footer")
                .w_full()
                .h(26.0)
                .px(space::EDGE)
                .items_center()
                .justify_between()
                .fill(k.c.layer_01)
                .child(
                    small(servers)
                        .key("running")
                        .live_region(LiveRegion::Polite),
                )
                .child(
                    row()
                        .items_center()
                        .gap(space::NEAR)
                        .children(update::waiting(&workspace.update, theme))
                        .child(
                            small(format!("Mockaw {}", env!("CARGO_PKG_VERSION"))).key("version"),
                        ),
                ),
        )
}
