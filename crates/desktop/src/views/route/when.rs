//! When each Response of a Route is sent, in a sentence. It says what `rules.rs` of the server does.

use mockaw_core::{
    LogicalOperator, ResponseMode, Route, RouteResponse, RouteType, Rule, RuleOperator, RuleTarget,
};

/// The most characters that are said of what was typed in a Rule.
const LONGEST: usize = 200;

/// The Responses of a Route in the order they are tried, each as its index and when it is sent.
/// The last line has no Response where the Route may send none.
pub(super) fn lines(route: &Route) -> Vec<(Option<usize>, String)> {
    let responses = &route.responses;
    let count = responses.len();
    let default = responses.iter().position(|r| r.is_default).unwrap_or(0);
    let all = |words: &dyn Fn(usize) -> String| -> Vec<(Option<usize>, String)> {
        (0..count)
            .map(|index| (Some(index), words(index)))
            .collect()
    };
    match route.response_mode {
        Some(ResponseMode::Random | ResponseMode::Sequential) if count == 1 => {
            all(&|_| "Always".to_owned())
        }
        Some(ResponseMode::Random) => all(&|_| format!("One of {count}, at random")),
        Some(ResponseMode::Sequential) => all(&|index| format!("{} in turn", ordinal(index + 1))),
        Some(ResponseMode::DisableRules) => {
            let mut lines = all(&|index| {
                let words = if index == default {
                    "Always"
                } else {
                    "Never, as Rules are off"
                };
                words.to_owned()
            });
            lines.sort_by_key(|&(index, _)| index != Some(default));
            lines
        }
        Some(ResponseMode::Fallback) => {
            let mut lines = all(&|index| when(&responses[index]));
            let otherwise = if route.kind == RouteType::Ws {
                "Otherwise nothing is sent"
            } else {
                "Otherwise a later Route answers, or the proxy"
            };
            lines.push((None, otherwise.to_owned()));
            lines
        }
        None => {
            let ruled = responses.get(default).is_some_and(|r| !r.rules.is_empty());
            let mut lines = all(&|index| match (index == default, ruled) {
                (true, _) if count == 1 => "Always".to_owned(),
                (true, false) => "Otherwise".to_owned(),
                // It is tried in its place as well.
                (true, true) => format!("{}, or when no other matches", when(&responses[index])),
                (false, _) => when(&responses[index]),
            });
            if !ruled {
                lines.sort_by_key(|&(index, _)| index == Some(default));
            }
            lines
        }
    }
}

fn ordinal(number: usize) -> String {
    let end = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{number}{end}")
}

/// When the Rules of a Response let it be sent.
fn when(response: &RouteResponse) -> String {
    if response.rules.is_empty() {
        return "Never, as it has no Rules".to_owned();
    }
    let rules: Vec<String> = response.rules.iter().map(rule).collect();
    let between = match response.rules_operator {
        LogicalOperator::And => " and ",
        LogicalOperator::Or => " or ",
    };
    format!("When {}", rules.join(between))
}

fn rule(rule: &Rule) -> String {
    format!("{} {}", target(rule), test(rule))
}

/// What was typed, on one line.
fn typed(text: &str) -> String {
    let mut words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = words.char_indices().nth(LONGEST) {
        words.truncate(end);
        words.push('…');
    }
    words
}

fn target(rule: &Rule) -> String {
    let name = typed(&rule.modifier);
    let named = |noun: &str| {
        if name.is_empty() {
            format!("an unnamed {noun}")
        } else {
            format!("{noun} {name}")
        }
    };
    match rule.target {
        // These two are looked at as a whole when nothing in them is named.
        RuleTarget::Body if name.is_empty() => "the body".to_owned(),
        RuleTarget::Query if name.is_empty() => "the query string".to_owned(),
        RuleTarget::Body => named("body"),
        RuleTarget::Query => named("query string"),
        RuleTarget::Header => named("header"),
        RuleTarget::Cookie => named("cookie"),
        RuleTarget::Params => named("route parameter"),
        RuleTarget::GlobalVar => named("global variable"),
        RuleTarget::DataBucket => named("Data Bucket"),
        RuleTarget::Templating if name.is_empty() => "an empty Template".to_owned(),
        RuleTarget::Templating => named("Template"),
        RuleTarget::Path => "the path".to_owned(),
        RuleTarget::Method => "the method".to_owned(),
        RuleTarget::RequestNumber => "the request number".to_owned(),
    }
}

fn test(rule: &Rule) -> String {
    let value = || {
        let value = typed(&rule.value);
        if value.is_empty() {
            "\"\"".to_owned()
        } else {
            value
        }
    };
    let does = |is: &str, is_not: &str| {
        let words = if rule.invert { is_not } else { is };
        format!("{words} {}", value())
    };
    let is = |what: &str| format!("is {}{what}", if rule.invert { "not " } else { "" });
    match rule.operator {
        RuleOperator::Equals => does("equals", "does not equal"),
        RuleOperator::Regex => does("matches", "does not match"),
        RuleOperator::RegexCaseInsensitive => {
            format!("{}, ignoring case", does("matches", "does not match"))
        }
        RuleOperator::Null => is("null"),
        RuleOperator::EmptyArray => is("an empty array"),
        RuleOperator::ArrayIncludes => does("includes", "does not include"),
        RuleOperator::ValidJsonSchema => does("matches JSON schema", "does not match JSON schema"),
    }
}

#[cfg(test)]
mod tests {
    use mockaw_core::Environment;
    use serde_json::{Value, json};

    use super::*;

    fn route(route: &Value) -> Route {
        let file = json!({ "lastMigration": 33, "routes": [route] }).to_string();
        let mut opened = Environment::parse(&file).expect("an Environment");
        opened.environment.routes.remove(0)
    }

    /// What is said of each Response, which are told apart by their label.
    fn said(value: &Value) -> Vec<(String, String)> {
        let route = route(value);
        let label = |index: usize| route.responses[index].label.clone();
        lines(&route)
            .into_iter()
            .map(|(index, words)| (index.map_or_else(String::new, label), words))
            .collect()
    }

    fn pairs(lines: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |&(label, words): &(&str, &str)| (label.to_owned(), words.to_owned());
        lines.iter().map(owned).collect()
    }

    fn one(target: &str, modifier: &str, operator: &str, value: &str, invert: bool) -> Value {
        json!({
            "target": target, "modifier": modifier, "operator": operator, "value": value,
            "invert": invert,
        })
    }

    /// The sentence for a Response with these Rules.
    fn with(rules: &[Value], operator: &str) -> String {
        let route = route(&json!({ "type": "http", "responses": [
            { "label": "usual", "default": true },
            { "label": "ruled", "rules": rules, "rulesOperator": operator },
        ]}));
        lines(&route).swap_remove(0).1
    }

    /// The default first in the file, one with a Rule, and one without.
    fn three(kind: &str, mode: Option<&str>) -> Value {
        let rule = one("header", "X-A", "equals", "1", false);
        json!({ "type": kind, "responseMode": mode, "responses": [
            { "label": "usual", "default": true },
            { "label": "ruled", "rules": [rule], "rulesOperator": "OR" },
            { "label": "bare" },
        ]})
    }

    #[test]
    fn every_target_is_named() {
        for (target, modifier, words) in [
            ("body", "items", "body items"),
            ("body", "", "the body"),
            ("query", "page", "query string page"),
            ("query", "", "the query string"),
            ("header", "Accept", "header Accept"),
            ("header", "", "an unnamed header"),
            ("cookie", "sid", "cookie sid"),
            ("params", "id", "route parameter id"),
            ("global_var", "seen", "global variable seen"),
            ("data_bucket", "books", "Data Bucket books"),
            ("templating", "{{now}}", "Template {{now}}"),
            ("templating", "", "an empty Template"),
            // The server does not look at a modifier that these still have.
            ("path", "left over", "the path"),
            ("method", "left over", "the method"),
            ("request_number", "left over", "the request number"),
        ] {
            let rule = one(target, modifier, "equals", "1", false);
            assert_eq!(with(&[rule], "OR"), format!("When {words} equals 1"));
        }
    }

    #[test]
    fn every_operator_is_said_and_its_opposite() {
        for (operator, is, is_not) in [
            ("equals", "equals a", "does not equal a"),
            ("regex", "matches a", "does not match a"),
            (
                "regex_i",
                "matches a, ignoring case",
                "does not match a, ignoring case",
            ),
            ("null", "is null", "is not null"),
            ("empty_array", "is an empty array", "is not an empty array"),
            ("array_includes", "includes a", "does not include a"),
            (
                "valid_json_schema",
                "matches JSON schema a",
                "does not match JSON schema a",
            ),
        ] {
            for (invert, words) in [(false, is), (true, is_not)] {
                let rule = one("body", "x", operator, "a", invert);
                assert_eq!(with(&[rule], "OR"), format!("When body x {words}"));
            }
        }
    }

    #[test]
    fn rules_are_combined_as_the_response_says() {
        let rules = [
            one("method", "", "equals", "get", false),
            one("header", "X-A", "null", "", true),
        ];
        let (first, second) = ("the method equals get", "header X-A is not null");
        assert_eq!(with(&rules, "AND"), format!("When {first} and {second}"));
        assert_eq!(with(&rules, "OR"), format!("When {first} or {second}"));
    }

    #[test]
    fn what_was_typed_is_on_one_line_and_not_endless() {
        let value = |value: &str| with(&[one("body", "", "equals", value, false)], "OR");
        assert_eq!(value(""), "When the body equals \"\"");
        assert_eq!(
            value("{\n  \"a\": 1\n}"),
            "When the body equals { \"a\": 1 }"
        );
        let long = value(&"é".repeat(5000));
        assert_eq!(
            long,
            format!("When the body equals {}…", "é".repeat(LONGEST))
        );
    }

    #[test]
    fn the_default_response_is_last_or_alone() {
        for kind in ["http", "crud", "ws"] {
            let expected = [
                ("ruled", "When header X-A equals 1"),
                ("bare", "Never, as it has no Rules"),
                ("usual", "Otherwise"),
            ];
            assert_eq!(said(&three(kind, None)), pairs(&expected), "{kind}");
            let alone = json!({ "type": kind, "responses": [{ "label": "a", "default": true }] });
            assert_eq!(said(&alone), pairs(&[("a", "Always")]), "{kind}");
        }
    }

    #[test]
    fn without_a_default_the_first_response_is_it() {
        let rule = one("method", "", "equals", "get", false);
        let mut none = route(&json!({ "type": "http", "responses": [
            { "label": "a", "default": true },
            { "label": "b", "rules": [rule] },
        ]}));
        // A file is repaired when it is opened, but the server does not count on that.
        none.responses[0].is_default = false;
        let expected = [
            (Some(1), "When the method equals get".to_owned()),
            (Some(0), "Otherwise".to_owned()),
        ];
        assert_eq!(lines(&none), expected);
    }

    #[test]
    fn a_default_with_rules_keeps_its_place() {
        let mut ruled = three("http", None);
        ruled["responses"][0]["rules"] = json!([one("method", "", "equals", "get", false)]);
        let expected = [
            (
                "usual",
                "When the method equals get, or when no other matches",
            ),
            ("ruled", "When header X-A equals 1"),
            ("bare", "Never, as it has no Rules"),
        ];
        assert_eq!(said(&ruled), pairs(&expected));
    }

    #[test]
    fn the_modes_without_rules_say_how_they_pick() {
        for kind in ["http", "crud", "ws"] {
            let random = "One of 3, at random";
            let expected = [("usual", random), ("ruled", random), ("bare", random)];
            assert_eq!(said(&three(kind, Some("RANDOM"))), pairs(&expected));
            let expected = [
                ("usual", "1st in turn"),
                ("ruled", "2nd in turn"),
                ("bare", "3rd in turn"),
            ];
            assert_eq!(said(&three(kind, Some("SEQUENTIAL"))), pairs(&expected));
            let mut last = three(kind, Some("DISABLE_RULES"));
            last["responses"][0]["default"] = json!(false);
            last["responses"][2]["default"] = json!(true);
            let never = "Never, as Rules are off";
            let expected = [("bare", "Always"), ("usual", never), ("ruled", never)];
            assert_eq!(said(&last), pairs(&expected));
        }
        for mode in ["RANDOM", "SEQUENTIAL", "DISABLE_RULES"] {
            let alone = json!({ "type": "http", "responseMode": mode, "responses": [
                { "label": "a", "default": true },
            ]});
            assert_eq!(said(&alone), pairs(&[("a", "Always")]), "{mode}");
        }
    }

    #[test]
    fn fallback_has_no_default() {
        for (kind, otherwise) in [
            ("http", "Otherwise a later Route answers, or the proxy"),
            ("crud", "Otherwise a later Route answers, or the proxy"),
            ("ws", "Otherwise nothing is sent"),
        ] {
            let expected = [
                ("usual", "Never, as it has no Rules"),
                ("ruled", "When header X-A equals 1"),
                ("bare", "Never, as it has no Rules"),
                ("", otherwise),
            ];
            assert_eq!(said(&three(kind, Some("FALLBACK"))), pairs(&expected));
        }
    }

    #[test]
    fn turns_are_counted_in_english() {
        let said = [1, 2, 3, 4, 11, 12, 13, 21, 102, 111].map(ordinal);
        let expected = [
            "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "102nd", "111th",
        ];
        assert_eq!(said, expected);
    }
}
