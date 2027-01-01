//! The Rules of a Response, each on a line: what it looks at, and what that has to be.

use mockaw_core::{
    LogicalOperator, ResponseMode, Route, RouteResponse, Rule, RuleOperator, RuleTarget,
    StreamingMode,
};
use rune::{El, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, SelectOption, SelectState};

use super::more::{About, item_button};
use super::response::response_edit;
use crate::Window;
use crate::state::{Action, Edit, ResponseField, RuleChange};
use crate::theme::{Theme, size, space};
use crate::views::widgets::{Choice, Lens, input, lens, lucide, options, select};
use crate::views::{muted, send};

/// From this width of the editor on, all words of the choices fit.
pub(super) const WIDE: f32 = 700.0;

/// How wide the target and the operator are, which most of their words fit in, and in a wide
/// editor all.
const WIDTHS: [f32; 2] = [104.0, 136.0];
const WIDE_WIDTHS: [f32; 2] = [128.0, 192.0];

const TARGETS: [(&str, &str); 11] = [
    ("body", "Body"),
    ("query", "Query string"),
    ("header", "Header"),
    ("cookie", "Cookie"),
    ("params", "Route parameter"),
    ("path", "Path"),
    ("method", "Method"),
    ("request_number", "Request number"),
    ("global_var", "Global variable"),
    ("data_bucket", "Data Bucket"),
    ("templating", "Templating"),
];

/// Each operator with what it is called, and what its opposite is.
const OPERATORS: [(RuleOperator, &str, &str); 7] = [
    (RuleOperator::Equals, "equals", "does not equal"),
    (RuleOperator::Regex, "matches regex", "does not match regex"),
    (
        RuleOperator::RegexCaseInsensitive,
        "matches regex (i)",
        "does not match regex (i)",
    ),
    (RuleOperator::Null, "is null", "is not null"),
    (
        RuleOperator::EmptyArray,
        "is an empty array",
        "is not an empty array",
    ),
    (
        RuleOperator::ArrayIncludes,
        "array includes",
        "array does not include",
    ),
    (
        RuleOperator::ValidJsonSchema,
        "matches JSON schema",
        "does not match JSON schema",
    ),
];

/// What the id of the opposite of an operator begins with.
const NOT: char = '!';

fn operator_id(operator: RuleOperator, invert: bool) -> String {
    let id = operator.as_str();
    if invert {
        format!("{NOT}{id}")
    } else {
        id.to_owned()
    }
}

fn change(change: RuleChange) -> Action {
    Action::Edit(Edit::Rules(change))
}

/// What to type as the modifier, or `None` for a target that has nothing to look into.
fn modifier_hint(target: RuleTarget) -> Option<&'static str> {
    match target {
        RuleTarget::Body => Some("JSONPath or object path, empty for the whole body"),
        RuleTarget::Query => Some("Parameter name, JSONPath or object path"),
        RuleTarget::Header => Some("Header name"),
        RuleTarget::Cookie => Some("Cookie name"),
        RuleTarget::Params => Some("Route parameter name"),
        RuleTarget::GlobalVar => Some("Variable name, then a path"),
        RuleTarget::DataBucket => Some("Data Bucket name or id, then a path"),
        RuleTarget::Templating => Some("A Template, such as {{ faker 'number.int' }}"),
        RuleTarget::RequestNumber | RuleTarget::Path | RuleTarget::Method => None,
    }
}

/// What to type as the value, or `None` for an operator that compares with nothing.
fn value_hint(operator: RuleOperator) -> Option<&'static str> {
    match operator {
        RuleOperator::Equals | RuleOperator::ArrayIncludes => Some("Value"),
        RuleOperator::Regex | RuleOperator::RegexCaseInsensitive => Some("Regex, without slashes"),
        RuleOperator::ValidJsonSchema => Some("Data Bucket name or id"),
        RuleOperator::Null | RuleOperator::EmptyArray => None,
    }
}

/// The operators Mockoon offers for a target.
fn allowed(target: RuleTarget, operator: &str) -> bool {
    use RuleTarget::{Cookie, Method, Params, Path, RequestNumber, Templating};
    let refused: &[&str] = match target {
        RequestNumber | Path | Method => {
            &["null", "empty_array", "array_includes", "valid_json_schema"]
        }
        Cookie => &["empty_array"],
        Params | Templating => &["empty_array", "array_includes"],
        _ => &[],
    };
    !refused.contains(&operator)
}

/// One of the two text fields of a Rule.
struct Text<'a> {
    key: String,
    label: String,
    edit: &'a TextEdit,
    hint: Option<&'static str>,
    /// Why a field without a hint is switched off.
    unused: &'static str,
    change: fn(usize, String) -> RuleChange,
}

fn typed(field: &Text<'_>, index: usize, lens: impl Lens, theme: &Theme) -> El {
    let to = field.change;
    input(field.edit, lens, move |window: &mut Window, text, tx| {
        window.dispatch(change(to(index, text)), tx);
    })
    .label(field.label.clone())
    .placeholder(field.hint.unwrap_or(field.unused))
    .disabled(field.hint.is_none())
    .text_style(theme.kit.ty.mono)
    .height(size::CONTROL)
    .width(None)
    .build(&theme.kit)
    .key(field.key.clone())
}

fn modifier(window: &Window, index: usize, rule: &Rule, theme: &Theme) -> Option<El> {
    let (edit, _) = window.form.response.rules.get(index)?;
    let field = Text {
        key: format!("rule-modifier-{index}"),
        label: format!("Rule {} modifier", index + 1),
        edit,
        hint: modifier_hint(rule.target),
        unused: "Not used with this target",
        change: RuleChange::Modifier,
    };
    let at = lens(move |window: &mut Window| {
        let row = window.form.response.rules.get_mut(index);
        row.map(|row| &mut row.0)
    });
    Some(typed(&field, index, at, theme))
}

fn value(window: &Window, index: usize, rule: &Rule, theme: &Theme) -> Option<El> {
    let (_, edit) = window.form.response.rules.get(index)?;
    let field = Text {
        key: format!("rule-value-{index}"),
        label: format!("Rule {} value", index + 1),
        edit,
        hint: value_hint(rule.operator),
        unused: "Not used with this operator",
        change: RuleChange::Value,
    };
    let at = lens(move |window: &mut Window| {
        let row = window.form.response.rules.get_mut(index);
        row.map(|row| &mut row.1)
    });
    Some(typed(&field, index, at, theme))
}

fn target(window: &Window, index: usize, rule: &Rule, theme: &Theme, layer: &mut Vec<El>) -> El {
    let key = format!("rule-target-{index}");
    let label = format!("Rule {} target", index + 1);
    let choice = Choice {
        key: &key,
        label: &label,
        options: &options(&TARGETS),
        current: rule.target.as_str(),
    };
    let choose = move |id: &str| {
        let target = serde_json::from_value(id.into()).unwrap_or(RuleTarget::Body);
        change(RuleChange::Target(index, target))
    };
    select(window, &choice, choose, &theme.kit, layer)
}

fn operator(window: &Window, index: usize, rule: &Rule, theme: &Theme, layer: &mut Vec<El>) -> El {
    let key = format!("rule-operator-{index}");
    let label = format!("Rule {} operator", index + 1);
    // The reason is an owned text for every switched-off choice of every Rule.
    let open = window.selects.get(&key).is_some_and(SelectState::is_open);
    // Each has its opposite below it.
    let choices: Vec<SelectOption> = OPERATORS
        .iter()
        .flat_map(|each| [(false, each), (true, each)])
        .map(|(invert, &(operator, is, is_not))| {
            let words = if invert { is_not } else { is };
            let option = SelectOption::new(operator_id(operator, invert), words);
            if allowed(rule.target, operator.as_str()) {
                option
            } else if open {
                option.detail("not for this target").disabled(true)
            } else {
                option.disabled(true)
            }
        })
        .collect();
    let choice = Choice {
        key: &key,
        label: &label,
        options: &choices,
        current: &operator_id(rule.operator, rule.invert),
    };
    let choose = move |id: &str| {
        let name = id.strip_prefix(NOT);
        let operator = serde_json::from_value(name.unwrap_or(id).into());
        let operator = operator.unwrap_or(RuleOperator::Equals);
        change(RuleChange::Operator(index, operator, name.is_some()))
    };
    select(window, &choice, choose, &theme.kit, layer)
}

fn rule(
    window: &Window,
    (index, rule): (usize, &Rule),
    wide: bool,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let [target_width, operator_width] = if wide { WIDE_WIDTHS } else { WIDTHS };
    let share = |part: f32, field: Option<El>| col().w(0.0).grow(part).min_w(0.0).children(field);
    row()
        .key(format!("rule-{index}"))
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(
            col()
                .w(target_width)
                .child(target(window, index, rule, theme, layer)),
        )
        .child(share(3.0, modifier(window, index, rule, theme)))
        .child(
            col()
                .w(operator_width)
                .child(operator(window, index, rule, theme, layer)),
        )
        .child(share(2.0, value(window, index, rule, theme)))
        .child(item_button(
            window,
            About::Rule(index),
            format!("Actions for Rule {}", index + 1),
            &format!("rule-more-{index}"),
            &theme.kit,
        ))
}

/// Whether all Rules have to hold, or one.
fn combine(window: &Window, response: &RouteResponse, theme: &Theme, layer: &mut Vec<El>) -> El {
    let choice = Choice {
        key: "rules-operator",
        label: "Combine Rules",
        options: &options(&[("OR", "Any Rule matches"), ("AND", "All Rules match")]),
        current: response.rules_operator.as_str(),
    };
    let choose = |id: &str| {
        let operator = serde_json::from_value(id.into()).unwrap_or(LogicalOperator::Or);
        response_edit(ResponseField::RulesOperator(operator))
    };
    let built = select(window, &choice, choose, &theme.kit, layer);
    col().w(136.0).child(built)
}

pub(super) fn view(
    window: &Window,
    (route, response): (&Route, &RouteResponse),
    wide: bool,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let count = response.rules.len();
    let combine = (count > 1).then(|| combine(window, response, theme, layer));
    let ignored = matches!(
        route.response_mode,
        Some(ResponseMode::Random | ResponseMode::Sequential | ResponseMode::DisableRules)
    );
    let ignored = ignored.then(|| {
        text("Rules are ignored in the Response mode of this Route.")
            .key("rules-ignored")
            .font(k.ty.small)
            .color(k.c.warning.fg)
            .wrap()
            .w_full()
    });
    // server/src/websocket/broadcast.rs makes each message once, for the client that came first.
    let first = route.streaming_mode == Some(StreamingMode::Broadcast) && count > 0;
    let first = (ignored.is_none() && first).then(|| {
        muted(
            "Rules look at the request of the client that connected first.",
            theme,
        )
        .key("rules-first")
        .font(k.ty.small)
    });
    let empty = (count == 0).then(|| {
        let words = if response.is_default {
            "The default Response is sent when no Rules match, so it needs none."
        } else {
            "This Response is sent when its Rules match."
        };
        muted(words, theme).key("no-rules")
    });
    let rules: Vec<El> = response
        .rules
        .iter()
        .enumerate()
        .map(|each| rule(window, each, wide, theme, layer))
        .collect();
    let add = Button::new("Add Rule")
        .icon(&lucide::PLUS)
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(send(|| change(RuleChange::Add)))
        .build(k)
        .key("add-rule")
        .mt(space::TIGHT);
    col()
        .key("rules")
        .w_full()
        .gap(space::NEAR)
        .items_start()
        .children(ignored)
        .children(first)
        .children(combine.map(|combine| combine.mb(space::TIGHT)))
        .children(empty)
        .children(rules)
        .child(add)
}
