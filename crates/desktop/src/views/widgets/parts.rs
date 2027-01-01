//! The tabs of a part of a pane, such as the body and the headers of a Response.

use rune::{El, Tx, text};
use rune_kit::{Kit, SegmentedControl, SegmentedLook, SegmentedMetrics};

use crate::Window;
use crate::motion::sliding;
use crate::theme::{size, space};

/// A tab, and how many things it holds if it says so. None are not said.
pub(crate) type Part = (&'static str, Option<usize>);

/// The tabs `parts`, of which the one at `shown` is. `label` says what they are parts of.
pub(crate) fn parts(
    (key, label): (&str, &str),
    parts: &[Part],
    shown: Option<usize>,
    pick: impl Fn(&mut Window, usize, &mut Tx) + Clone + 'static,
    k: &Kit,
) -> El {
    let mut kit = sliding(k);
    kit.metrics.segmented = Some(SegmentedMetrics {
        height: size::SMALL,
        padding_x: space::NEAR,
        radius: k.radius.sm,
        gap: space::TIGHT,
        ..SegmentedMetrics::kit(k)
    });
    let look = SegmentedLook {
        track_fill: rune::Color::TRANSPARENT,
        track_border_width: 0.0,
        indicator_fill: k.c.layer_02,
        active_ink: k.c.text_base,
        ..SegmentedLook::flat(k)
    };
    let names: Vec<&str> = parts.iter().map(|&(name, _)| name).collect();
    let tabs = SegmentedControl::new(&names, shown)
        .as_tabs()
        .fit()
        .look(look)
        .label(label)
        .on_pick(pick);
    let counts = parts.iter().enumerate();
    let counts = counts.filter_map(|(at, &(_, count))| Some((at, count.filter(|&n| n > 0)?)));
    counts
        .fold(tabs, |tabs, (at, count)| {
            let shown = text(count.to_string())
                .font(k.ty.small)
                .color(k.c.text_muted)
                .a11y_hidden();
            tabs.trailing(at, shown).description(at, count.to_string())
        })
        .build(&kit)
        .key(key.to_owned())
}
