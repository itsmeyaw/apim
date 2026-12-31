//! The Callbacks a Response sends, and how long after it each.

use mockaw_core::{CallbackInvocation, RouteResponse};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, SelectOption, glyphs};

use crate::Window;
use crate::state::{Action, Document, Edit, SendChange};
use crate::theme::{Theme, space};
use crate::views::widgets::{
    Choice, Confirm, Number, act, at_end, confirm, explain, number, number_lens, select,
};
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
    col().grow(1.0).min_w(0.0).child(built)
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

fn actions(window: &Window, index: usize, count: usize, theme: &Theme) -> [El; 3] {
    let k = &theme.kit;
    let number = index + 1;
    let move_to = |down| move || change(SendChange::Step(index, down));
    let up = format!("Move Callback {number} up");
    let off = at_end(false, index, count);
    let up = act(&glyphs::CHEVRON_UP, &up, off, move_to(false), k);
    let down = format!("Move Callback {number} down");
    let off = at_end(true, index, count);
    let down = act(&glyphs::CHEVRON_DOWN, &down, off, move_to(true), k);
    let delete = Confirm {
        key: format!("delete-send-{index}"),
        label: None,
        name: &format!("Delete Callback {number}"),
    };
    let remove = move || change(SendChange::Remove(index));
    [
        up.key(format!("send-up-{index}")),
        down.key(format!("send-down-{index}")),
        confirm(window, delete, remove, k),
    ]
}

pub(super) fn view(
    window: &Window,
    document: &Document,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let count = response.callbacks.len();
    let none = document.environment.callbacks.is_empty();
    let words = if none {
        Some("There are no Callbacks. Add one in the Callbacks view.")
    } else {
        (count == 0).then_some("Callbacks are sent after this Response.")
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
                .children(actions(window, index, count, theme))
        })
        .collect();
    let add = (!none).then(|| {
        Button::new("Add Callback")
            .icon(&glyphs::PLUS)
            .variant(ButtonVariant::Neutral)
            .on_press(send(|| change(SendChange::Add)))
            .build(k)
            .key("add-send")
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
