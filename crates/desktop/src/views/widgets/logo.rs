//! The mark of Mockaw, as in `packaging/brand/mark.svg`.

use rune::{Color, El, Icon, el, icon};

/// One colour of the mark, with the shape that has it.
macro_rules! layer {
    ($color:literal, $shape:literal) => {
        (
            $color,
            Icon::svg(
                concat!("mockaw-", $color),
                concat!(r#"<svg viewBox="192 192 640 640">"#, $shape, "</svg>"),
            ),
        )
    };
}

/// From the back to the front. Rune draws an icon in one colour, unless it brings all of SVG.
static LAYERS: [(u32, Icon); 5] = [
    layer!(
        0x0028_59a6,
        r#"<path d="M412 238L556 238L612 680C604 746 560 786 490 786L224 786L224 426C224 322 308 238 412 238Z"/>"#
    ),
    layer!(
        0x00f8_f9fb,
        r#"<path d="M572 290C444 284 348 360 348 464C348 574 436 662 566 698L600 626Z"/>"#
    ),
    layer!(
        0x00d9_911f,
        r#"<path d="M524 600L560 540L650 560L692 632C676 688 624 714 566 698C549 662 536 630 524 600Z"/>"#
    ),
    layer!(
        0x00f8_cb5b,
        r#"<path d="M552 238C708 238 800 356 800 486C800 598 760 686 674 750C682 678 668 610 612 588C582 578 552 584 524 600C476 478 486 348 552 238Z"/>"#
    ),
    layer!(0x0014_233c, r#"<circle cx="444" cy="432" r="34"/>"#),
];

/// The mark, `size` points wide and high.
pub(crate) fn logo(size: f32) -> El {
    let layers = LAYERS.iter().map(|(color, shape)| {
        icon(shape, size)
            .absolute(0.0, 0.0)
            .color(Color::srgb(*color))
    });
    el().size(size, size).children(layers).a11y_hidden()
}

#[cfg(test)]
mod tests {
    use super::LAYERS;

    #[test]
    fn the_mark_is_the_one_of_the_brand() {
        let brand = include_str!("../../../../../packaging/brand/mark.svg");
        let words = |svg: &str| svg.replace(['\n', ' '], "");
        let mut found = 0;
        for line in brand.lines().filter(|line| line.contains("fill=")) {
            let (color, shape) = &LAYERS[found];
            let fill = format!(r##" fill="#{color:06x}""##);
            assert!(line.contains(&fill), "{line}");
            assert!(words(shape.body).contains(&words(&line.replace(&fill, ""))));
            found += 1;
        }
        assert_eq!(found, LAYERS.len());
    }
}
