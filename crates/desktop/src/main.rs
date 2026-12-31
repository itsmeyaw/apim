//! The desktop app.

use rune::tok::{self, type_};
use rune::{AppSpec, Cx, El, col, text};

const SIZE: (f32, f32) = (1100.0, 700.0);

struct State;

fn view(_: &State, cx: &mut Cx<State>) -> El {
    let theme = tok::theme(cx.system_dark());
    let title = text("Mockaw")
        .key("title")
        .font(type_::TITLE)
        .color(theme.text);
    col().w_full().h_full().center().fill(theme.bg).child(title)
}

fn main() {
    rune::run(AppSpec::new("Mockaw", SIZE, || State, view));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn the_window_names_the_app_on_screen_and_to_screen_readers() {
        let mut rt = Runtime::new(State, view, SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("title").is_some());
        let tree = rt.accessibility_tree();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.value() == Some("Mockaw"))
        );
    }
}
