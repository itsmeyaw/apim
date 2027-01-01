//! The Callbacks a Response sends, and how long after it each.

use mockaw_core::{CallbackInvocation, RouteResponse};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, SelectOption};

use super::more::{About, item_button};
use crate::Window;
use crate::state::{Action, Document, Edit, SendChange};
use crate::theme::{Theme, space};
use crate::views::widgets::{Choice, Number, explain, lucide, number, number_lens, select};
use crate::views::{muted, send};

fn change(change: SendChange) -> Action {
    Action::Edit(Edit::Sends(change))
}

fn choose(
    window: &Window,
    document: &Document,
    (index, sent): (usize, &CallbackInvocation),
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let key = format!("send-{index}");
    let label = format!("Callback {}", index + 1);
    let callbacks = document.environment.callbacks.iter();
    let choices: Vec<SelectOption> = callbacks
        .map(|c| SelectOption::new(c.uuid.clone(), c.name.clone()))
        .collect();
    let choice = Choice {
        key: &key,
        label: &label,
        options: &choices,
        current: &sent.uuid,
    };
    let choose = move |uuid: &str| change(SendChange::Choose(index, uuid.to_owned()));
    let built = select(window, &choice, choose, &theme.kit, layer);
    col().w(0.0).grow(1.0).max_w(256.0).child(built)
}

fn delay(window: &Window, index: usize, theme: &Theme) -> Option<El> {
    let field = Number {
        label: &format!("Callback {} latency", index + 1),
        state: window.form.response.delays.get(index)?,
        limits: (0, u32::MAX),
        unit: "ms",
    };
    let at = number_lens(move |window: &mut Window| window.form.response.delays.get_mut(index));
    let edit = move |value| Edit::Sends(SendChange::Latency(index, value));
    let built = number(&field, at, edit, &theme.kit).key(format!("delay-{index}"));
    Some(explain(
        built,
        "input",
        "The wait between the Response and this Callback.",
    ))
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let none = document.environment.callbacks.is_empty();
    let words = if none {
        Some("There are no Callbacks. Add one in the Callbacks view.")
    } else {
        response
            .callbacks
            .is_empty()
            .then_some("Callbacks are sent after this Response.")
    };
    let lines: Vec<El> = response
        .callbacks
        .iter()
        .enumerate()
        .map(|(index, sent)| {
            row()
                .key(format!("sent-{index}"))
                .w_full()
                .gap(space::NEAR)
                .items_center()
                .child(choose(window, document, (index, sent), theme, layer))
                .child(muted("after", theme).key("after"))
                .children(delay(window, index, theme))
                .child(item_button(
                    window,
                    About::Callback(index),
                    format!("Actions for Callback {}", index + 1),
                    &format!("send-more-{index}"),
                    k,
                ))
        })
        .collect();
    let add = (!none).then(|| {
        Button::new("Add Callback")
            .icon(&lucide::PLUS)
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .on_press(send(|| change(SendChange::Add)))
            .build(k)
            .key("add-send")
            .mt(space::TIGHT)
    });
    col()
        .key("sends")
        .w_full()
        .gap(space::NEAR)
        .items_start()
        .children(words.map(|words| muted(words, theme).key("no-sends")))
        .children(lines)
        .children(add)
}
