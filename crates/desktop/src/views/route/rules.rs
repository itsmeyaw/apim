//! The Rules of a Response, each on two lines: what it looks at, and what that has to be.

use mockaw_core::{
    LogicalOperator, ResponseMode, Route, RouteResponse, Rule, RuleOperator, RuleTarget,
    StreamingMode,
};
use rune::{El, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, SelectOption, SelectState};

use super::response::response_edit;
use crate::Window;
use crate::state::{Action, Edit, ResponseField, RuleChange};
use crate::theme::{Theme, size, space};
use crate::views::widgets::{
    Choice, Confirm, Lens, act, at_end, confirm, input, lens, lucide, options, select,
};
use crate::views::{muted, send};

/// The two lines of a Rule line up: what is looked at is as wide as "Not" and the operator.
const TARGET_WIDTH: f32 = 220.0;
const NOT_WIDTH: f32 = 54.0;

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

const OPERATORS: [(&str, &str); 7] = [
    ("equals", "equals"),
    ("regex", "matches regex"),
    ("regex_i", "matches regex (i)"),
    ("null", "is null"),
    ("empty_array", "is an empty array"),
    ("array_includes", "array includes"),
    ("valid_json_schema", "matches JSON schema"),
];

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
    let built = input(field.edit, lens, move |window: &mut Window, text, tx| {
        window.dispatch(change(to(index, text)), tx);
    })
    .label(field.label.clone())
    .placeholder(field.hint.unwrap_or(field.unused))
    .disabled(field.hint.is_none())
    .width(None)
    .build(&theme.kit)
    .key(field.key.clone());
    col().grow(1.0).min_w(0.0).child(built)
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
    let built = select(window, &choice, choose, &theme.kit, layer);
    col().w(TARGET_WIDTH).child(built)
}

fn operator(window: &Window, index: usize, rule: &Rule, theme: &Theme, layer: &mut Vec<El>) -> El {
    let key = format!("rule-operator-{index}");
    let label = format!("Rule {} operator", index + 1);
    // The reason is an owned text for every switched-off choice of every Rule.
    let open = window.selects.get(&key).is_some_and(SelectState::is_open);
    let choices: Vec<SelectOption> = OPERATORS
        .iter()
        .map(|&(id, words)| {
            let option = SelectOption::new(id, words);
            if allowed(rule.target, id) {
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
        current: rule.operator.as_str(),
    };
    let choose = move |id: &str| {
        let operator = serde_json::from_value(id.into()).unwrap_or(RuleOperator::Equals);
        change(RuleChange::Operator(index, operator))
    };
    let built = select(window, &choice, choose, &theme.kit, layer);
    col().w(TARGET_WIDTH - NOT_WIDTH - space::NEAR).child(built)
}

/// The Rule's place among the others and its removal.
fn actions(window: &Window, index: usize, count: usize, theme: &Theme) -> [El; 3] {
    let k = &theme.kit;
    let number = index + 1;
    let move_to = |down| move || change(RuleChange::Step(index, down));
    let up = format!("Move Rule {number} up");
    let off = at_end(false, index, count);
    let up = act(&lucide::CHEVRON_UP, &up, off, move_to(false), k);
    let down = format!("Move Rule {number} down");
    let off = at_end(true, index, count);
    let down = act(&lucide::CHEVRON_DOWN, &down, off, move_to(true), k);
    let delete = Confirm {
        key: format!("delete-rule-{index}"),
        label: None,
        name: &format!("Delete Rule {number}"),
    };
    let remove = move || change(RuleChange::Remove(index));
    [
        up.key(format!("rule-up-{index}")),
        down.key(format!("rule-down-{index}")),
        confirm(window, delete, remove, k),
    ]
}

fn rule(
    window: &Window,
    (index, rule): (usize, &Rule),
    count: usize,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let inverted = rule.invert;
    let invert = Checkbox::new(inverted)
        .label("Not")
        .on_toggle_tx(send(move || change(RuleChange::Invert(index, !inverted))))
        .build(k)
        .min_h(size::SMALL)
        .key(format!("rule-invert-{index}"));
    let first = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(target(window, index, rule, theme, layer))
        .children(modifier(window, index, rule, theme))
        .children(actions(window, index, count, theme));
    let second = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(col().w(NOT_WIDTH).child(invert))
        .child(operator(window, index, rule, theme, layer))
        .children(value(window, index, rule, theme));
    col()
        .key(format!("rule-{index}"))
        .w_full()
        .padding(space::NEAR)
        .gap(space::NEAR)
        .radius(k.radius.md)
        .border(1.0, k.c.border_muted)
        .child(first)
        .child(second)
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
    col().w(180.0).child(built)
}

pub(super) fn view(
    window: &Window,
    route: &Route,
    response: &RouteResponse,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let k = &theme.kit;
    let count = response.rules.len();
    let combine = (count > 1).then(|| combine(window, response, theme, layer));
    let ignored = matches!(
        route.response_mode,
        Some(ResponseMode::Random | ResponseMode::Sequential | ResponseMode::DisableRules)
    ) || route.streaming_mode == Some(StreamingMode::Broadcast);
    let ignored = ignored.then(|| {
        text("Rules are ignored in the response or streaming mode of this Route.")
            .key("rules-ignored")
            .font(k.ty.small)
            .color(k.c.warning.fg)
            .wrap()
            .w_full()
    });
    let empty = (count == 0).then(|| {
        muted(
            "This Response answers the requests that match its Rules.",
            theme,
        )
        .key("no-rules")
    });
    let rules: Vec<El> = response
        .rules
        .iter()
        .enumerate()
        .map(|each| rule(window, each, count, theme, layer))
        .collect();
    let add = Button::new("Add Rule")
        .icon(&lucide::PLUS)
        .variant(ButtonVariant::Neutral)
        .on_press(send(|| change(RuleChange::Add)))
        .build(k)
        .key("add-rule");
    col()
        .key("rules")
        .w_full()
        .gap(space::NEAR)
        .items_start()
        .children(ignored)
        .children(combine)
        .children(empty)
        .children(rules)
        .child(add)
}
