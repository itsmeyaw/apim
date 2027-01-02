//! What is wrong with an Environment.

use mockaw_core::Environment;
use mockaw_server::{ProblemKind, Taken, problems, taken_routes};
use serde_json::{Value, json};

use crate::support::{response, route, start};

/// The example of the guide after `change`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn example(change: impl FnOnce(&mut Value)) -> String {
    let example = include_str!("../../../../skills/mockaw/assets/example.json");
    let mut file = serde_json::from_str(example).expect("JSON");
    change(&mut file);
    file.to_string()
}

/// What the strict check says of the example after `change`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn strict(change: impl FnOnce(&mut Value)) -> Vec<String> {
    let found = problems(&example(change), true).expect("JSON");
    found
        .iter()
        .map(|found| found.problem.to_string())
        .collect()
}

#[test]
fn reports_a_parameter_written_the_openapi_way() {
    let lines = strict(|file| {
        file["routes"][0]["endpoint"] = json!("users/{id}");
        file["routes"][1]["endpoint"] = json!("{user-id}/orders");
    });

    assert_eq!(
        lines,
        [
            "\"routes[0].endpoint\" holds \"{id}\", an optional part that matches the text \"id\"; \
             did you mean \":id\"?",
            "\"routes[1].endpoint\" holds \"{user-id}\", an optional part that matches the text \
             \"user-id\"; did you mean \":user_id\"?",
        ]
    );
}

#[test]
fn accepts_other_optional_parts() {
    let lines = strict(|file| {
        file["routes"][0]["endpoint"] = json!("users{/:id}");
        file["routes"][1]["endpoint"] = json!("colo{u}r/{:id}/files/{id}.json/a{b}");
        file["routes"][2]["endpoint"] = json!("{/users}/(ab)?");
    });

    assert_eq!(lines, [""; 0]);
}

#[test]
fn reports_calls_of_helpers_there_are_not() {
    let lines = strict(|file| {
        let response = &mut file["routes"][1]["responses"][0];
        response["body"] = json!(
            "{{bodyy 'x'}} {{add (lowercas 'a') 1}} {{#repaet 2}}{{/repaet}} {{bodyy 'y'}} \
             {{zzzzzz key=1}}"
        );
    });

    let at = "\"routes[1].responses[0].body\" calls";
    assert_eq!(
        lines,
        [
            format!("{at} \"bodyy\", which is not a helper; did you mean \"body\"?"),
            format!("{at} \"lowercas\", which is not a helper; did you mean \"lowercase\"?"),
            format!("{at} \"repaet\", which is not a helper; did you mean \"repeat\"?"),
            format!("{at} \"zzzzzz\", which is not a helper"),
        ]
    );
}

/// A name without arguments may be a value, and a name with a dot is never a helper.
#[test]
fn accepts_lookups() {
    let lines = strict(|file| {
        let response = &mut file["routes"][1]["responses"][0];
        response["body"] = json!(
            "{{name}} {{user.name}} {{this.name 1}} {{@index}} {{#items}}{{/items}} \
             {{#each (dataRaw 'users') as |one|}}{{one.name}} {{lowercase one.name}}{{/each}} \
             {{#if true}}{{else if false}}{{/if}} \\{{nothing 1}}"
        );
    });

    assert_eq!(lines, [""; 0]);
}

#[test]
fn reports_a_data_bucket_of_broken_json() {
    let lines = strict(|file| {
        file["data"][0]["value"] = json!("[{\"id\": 1,}]");
        file["data"][1]["value"] = json!(" { } {}");
    });

    let why = "starts like JSON but does not parse, so it is served as text:";
    assert_eq!(
        lines,
        [
            format!("\"data[0].value\" {why} trailing comma at line 1 column 11"),
            format!("\"data[1].value\" {why} trailing characters at line 1 column 6"),
        ]
    );
}

/// What follows the first bracket is what tells JSON from text.
#[test]
fn reports_broken_json_by_what_follows_the_first_bracket() {
    for value in [
        "{\"a\" 1}",
        "{\n  \"a\": 1,\n}",
        "{ }}",
        "[{},]",
        "[[1]",
        "[ \"a\",]",
        "[]x",
        "[1,",
        "[-1,]",
        "[true,]",
        "[false",
        "[\n null",
    ] {
        let lines = strict(|file| {
            file["data"][0]["value"] = json!(value);
        });

        assert_eq!(lines.len(), 1, "{value}: {lines:?}");
    }
}

/// A Template may only give JSON once it has run, and other text is meant as text.
#[test]
fn accepts_data_buckets_of_text_and_templates() {
    for value in [
        "",
        "hello, {world}",
        "[a](b)",
        "{note}",
        "{ 'a': 1 }",
        "[nope]",
        "[",
        "{",
        " [1, {\"a\": null}] ",
        "[{{#repeat 2}}1{{/repeat}}]",
    ] {
        let lines = strict(|file| {
            file["data"][0]["value"] = json!(value);
        });

        assert_eq!(lines, [""; 0], "{value}");
    }
}

#[test]
fn names_a_missing_reference_and_the_closest_one() {
    let route = "d9673255-9321-47dd-872c-b1bbdb4f5d4";
    let lines = strict(|file| {
        file["rootChildren"][0]["uuid"] = json!(format!("{route}1"));
        file["routes"][0]["responses"][0]["databucketID"] = json!("userz");
        file["routes"][2]["responses"][0]["body"] = json!("{{dataRaw 'todoz'}}");
    });

    assert_eq!(
        lines,
        [
            format!(
                "\"rootChildren[0].uuid\" names no Route \"{route}1\" of this Environment; \
                 did you mean \"{route}0\"?"
            ),
            "\"routes[0].responses[0].databucketID\" names no Data Bucket \"userz\" of this \
             Environment; did you mean \"users\"?"
                .to_owned(),
            "\"routes[2].responses[0].body\" reads the Data Bucket \"todoz\", which does not exist; \
             did you mean \"todos\"?"
                .to_owned(),
        ]
    );
}

#[test]
fn reports_a_uuid_used_twice() {
    let first = "d9673255-9321-47dd-872c-b1bbdb4f5d40";
    let lines = strict(|file| {
        file["routes"][1]["uuid"] = json!(first);
        file["rootChildren"][1]["uuid"] = json!(first);
        let folder = json!({ "uuid": first, "name": "a", "children": [] });
        file["folders"] = json!([folder, folder]);
    });

    let once = "which is used already, by";
    assert_eq!(
        lines,
        [
            format!("\"routes[1].uuid\" is \"{first}\", {once} \"routes[0].uuid\""),
            format!("\"folders[1].uuid\" is \"{first}\", {once} \"folders[0].uuid\""),
        ]
    );
}

/// Nothing refers to these by UUID, and opening the file gives the second a new one.
#[test]
fn accepts_a_uuid_that_nothing_can_mistake() {
    let lines = strict(|file| {
        file["data"][1]["uuid"] = file["data"][0]["uuid"].clone();
        file["routes"][0]["uuid"] = file["uuid"].clone();
        file["rootChildren"][0]["uuid"] = file["uuid"].clone();
        file["routes"][1]["responses"][0]["uuid"] =
            file["routes"][0]["responses"][0]["uuid"].clone();
    });

    assert_eq!(lines, [""; 0]);
}

/// Each kind, with the name that `validate --json` has for it, the place and what is wrong there.
#[test]
fn each_problem_has_a_kind_a_place_and_a_subject() {
    let file = example(|file| {
        file["prot"] = json!(3000);
        file["port"] = json!("x");
        file["rootChildren"] =
            json!([{ "uuid": "00000000-0000-4000-8000-000000000000", "type": "route" }]);
        file["data"][0]["value"] = json!("[1,]");
        file["routes"][1]["uuid"] = file["routes"][0]["uuid"].clone();
        file["routes"][1]["endpoint"] = json!("a(");
        let response = &mut file["routes"][1]["responses"][0];
        response["body"] = json!("{{nohelper 1}}");
        response["statusCode"] = json!(101);
        response["headers"] = json!([
            { "key": "A B", "value": "1" }, { "key": "C", "value": "{{#if}" },
        ]);
    });

    let found = problems(&file, true).expect("JSON");

    let told = found.iter().map(|one| {
        let place = one.problem.path.as_str();
        (one.kind.name(), place, one.subject.as_str())
    });
    let twice = "d9673255-9321-47dd-872c-b1bbdb4f5d40";
    assert_eq!(
        told.collect::<Vec<_>>(),
        [
            ("schema", "port", ""),
            ("unknown-property", "prot", ""),
            ("duplicate-uuid", "routes[1].uuid", twice),
            (
                "reference",
                "rootChildren[0].uuid",
                "00000000-0000-4000-8000-000000000000"
            ),
            ("json", "data[0].value", "[1,]"),
            ("route-path", "routes[1].endpoint", "a("),
            (
                "template",
                "routes[1].responses[0].headers[1].value",
                "{{#if}"
            ),
            ("header", "routes[1].responses[0].headers[0].key", "A B"),
            ("status", "routes[1].responses[0].statusCode", "101"),
            ("template", "routes[1].responses[0].body", "nohelper"),
        ]
    );

    let newer = example(|file| file["lastMigration"] = json!(10_000));
    let found = problems(&newer, true).expect("JSON");
    let kinds: Vec<_> = found.iter().map(|found| found.kind).collect();
    assert_eq!(kinds, [ProblemKind::Version]);
}

#[test]
fn reports_a_status_that_cannot_be_sent() {
    for status in [json!(101), json!(199), json!("100"), json!(102.5)] {
        let lines = strict(|file| file["routes"][0]["responses"][0]["statusCode"] = status.clone());

        assert_eq!(lines.len(), 1, "{status}: {lines:?}");
    }
    assert_eq!(
        strict(|file| file["routes"][0]["responses"][0]["statusCode"] = json!(101)),
        [
            "\"routes[0].responses[0].statusCode\" asks for status 101, which cannot be sent, so \
             the request gets a 500"
        ]
    );
    for status in [200, 204, 304, 599, 999] {
        let lines = strict(|file| file["routes"][0]["responses"][0]["statusCode"] = json!(status));

        assert_eq!(lines, [""; 0], "{status}");
    }
}

/// What the format does not allow is said once, and replaced when the file is opened.
#[test]
fn says_only_once_that_there_is_no_such_status() {
    for status in [42, 1000] {
        let lines = strict(|file| file["routes"][0]["responses"][0]["statusCode"] = json!(status));

        assert_eq!(lines.len(), 1, "{status}: {lines:?}");
    }
}

#[test]
fn reports_headers_that_cannot_be_sent() {
    let bad = json!([
        { "key": "Bad Name", "value": "1" }, { "key": "X-Price", "value": "5 \u{20ac}" },
        { "key": "X-Line", "value": "a\nb" },
    ]);
    let lines = strict(|file| file["routes"][0]["responses"][0]["headers"] = bad.clone());

    let at = "\"routes[0].responses[0].headers";
    assert_eq!(
        lines,
        [
            format!(
                "{at}[0].key\" is \"Bad Name\", which HTTP does not allow as a header name, so the \
                 header is not sent"
            ),
            format!(
                "{at}[1].value\" holds \"\u{20ac}\", which a header cannot carry, so the header is \
                 not sent"
            ),
            format!(
                "{at}[2].value\" holds \"\\n\", which a header cannot carry, so the header is not \
                 sent"
            ),
        ]
    );
    // Wherever headers are sent from.
    let lines = strict(|file| {
        file["proxyMode"] = json!(true);
        for list in ["headers", "proxyReqHeaders", "proxyResHeaders"] {
            file[list] = bad.clone();
        }
        file["callbacks"] = json!([{
            "uuid": "3d4e1f43-3b7d-4a27-9d0c-6a7b0c6a1f43", "id": "abcd", "name": "Audit",
            "documentation": "", "method": "post", "uri": "http://localhost/", "headers": bad,
            "body": "", "bodyType": "INLINE", "filePath": "", "sendFileAsBody": true,
            "databucketID": "",
        }]);
    });
    assert_eq!(lines.len(), 12, "{lines:?}");
}

#[test]
fn accepts_headers_that_are_sent_or_not_meant_to_be() {
    let lines = strict(|file| {
        file["headers"] = json!([{ "key": "", "value": "" }]);
        // Without Proxy Mode these are not used.
        file["proxyReqHeaders"] = json!([{ "key": "Bad Name", "value": "1" }]);
        file["routes"][0]["responses"][0]["headers"] = json!([
            { "key": "", "value": "" }, { "key": "X-Empty", "value": "" },
            { "key": "", "value": "\u{20ac}" }, { "key": "X-Latin", "value": "caf\u{e9}\ta" },
            // What it gives is only known at a request.
            { "key": "X-Lines", "value": "{{#if true}}\n1\n{{/if}}" },
        ]);
        // A WebSocket Route sends neither.
        let route = &mut file["routes"][1];
        route["type"] = json!("ws");
        route["responses"][0]["statusCode"] = json!(101);
        route["responses"][0]["headers"] = json!([{ "key": "Bad Name", "value": "1" }]);
    });

    assert_eq!(lines, [""; 0]);
}

/// As the headers of a Response made from a Transaction are, which are no Templates.
#[test]
fn checks_all_of_a_header_that_is_sent_as_written() {
    let lines = strict(|file| {
        let response = &mut file["routes"][0]["responses"][0];
        response["disableTemplating"] = json!(true);
        response["mockawAsWritten"] = json!(true);
        response["headers"] = json!([
            { "key": "X-Empty", "value": "" }, { "key": "X-Price", "value": "{{5}} \u{20ac}" },
        ]);
    });

    assert_eq!(lines.len(), 1, "{lines:?}");
}

/// How much of what the later Route is for an earlier one takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Share {
    Nothing,
    Some,
    /// All of it, but not for sure or not alone.
    Together,
    All,
}

impl Share {
    fn of(taken: &Taken<'_>) -> Self {
        match (taken.all, taken.alone) {
            (true, true) => Self::All,
            (true, false) => Self::Together,
            (false, alone) => {
                assert!(!alone, "{taken:?}");
                Self::Some
            }
        }
    }
}

/// A Route of a type other than HTTP.
fn typed(kind: &str, endpoint: &str, body: &str) -> Value {
    let mut route = route("", endpoint, body);
    route["type"] = json!(kind);
    route
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn share(prefix: &str, earlier: &Value, later: &Value) -> Share {
    let order = [earlier, later].map(|route| json!({ "type": "route", "uuid": route["uuid"] }));
    let file = json!({
        "endpointPrefix": prefix, "routes": [earlier, later], "rootChildren": order,
    });
    let opened = Environment::parse_or_repair(&file.to_string()).expect("an Environment");
    let environment = opened.environment;
    let taken = taken_routes(&environment);
    let [first, second] = [0, 1].map(|at| &environment.routes[at].uuid);
    assert!(!taken.contains_key(first.as_str()), "nothing is before it");
    match taken.get(second.as_str()) {
        None => Share::Nothing,
        Some(taken) => {
            assert_eq!(taken.by.uuid, *first);
            Share::of(taken)
        }
    }
}

/// The paths of two `GET` Routes, what the first takes of the second, and a request that the second
/// is for with whether the first answers it. The Mock Server has to agree.
#[tokio::test]
async fn an_earlier_route_takes_what_the_server_gives_it() {
    for (earlier, later, expected, request, first) in [
        ("users/:id", "users/me", Share::All, "/users/me", true),
        ("users/me", "users/:id", Share::Nothing, "/users/1", false),
        ("users/:id", "users/:name", Share::All, "/users/1", true),
        ("Users", "users", Share::All, "/users", true),
        ("users", "users/", Share::All, "/users/", true),
        ("*", "users/:id/orders", Share::All, "/users/1/orders", true),
        ("files/:name", "files/*", Share::Some, "/files/a/b", false),
        ("files/:a/*", "files/*", Share::Some, "/files/a", false),
        ("files/*", "files/:a/:b", Share::All, "/files/a/b", true),
        ("files/*", "files/*/end", Share::All, "/files/a/end", true),
        ("users/:id", "users/:id?", Share::Some, "/users", false),
        ("users/:id?", "users", Share::All, "/users", true),
        ("a/:x-:y", "a/:x", Share::Nothing, "/a/1", false),
        ("a/:x", "a/:x-:y", Share::All, "/a/1-2", true),
        ("a/v:x", "a/v1", Share::All, "/a/v1", true),
        ("ab?c", "ac", Share::All, "/ac", true),
        ("a/b", "a", Share::Nothing, "/a", false),
        ("a", "a/b", Share::Nothing, "/a/b", false),
        ("", "", Share::All, "/", true),
        // It cannot be served, so it takes nothing.
        ("users/(", "users", Share::Nothing, "/users", false),
    ] {
        let routes = [
            route("get", earlier, "first"),
            route("get", later, "second"),
        ];
        let case = format!("{earlier} before {later}");

        assert_eq!(share("", &routes[0], &routes[1]), expected, "{case}");
        assert_eq!(
            share("v1/:tenant", &routes[0], &routes[1]),
            expected,
            "{case}, prefix"
        );
        let server = start(&routes, json!({})).await;
        let answer = server.get(request).await;
        assert_eq!(
            answer.text(),
            if first { "first" } else { "second" },
            "{case}"
        );
    }
}

/// A `GET` Route that only answers a request that fulfils `rules`, which are of its one Response.
fn fallback(path: &str, body: &str, rules: &Value) -> Value {
    let mut route = route("get", path, body);
    route["responseMode"] = json!("FALLBACK");
    route["responses"][0]["rules"] = rules.clone();
    route
}

/// Routes of which the last is asked about: which earlier one is named, by its body, and how much is
/// taken. Then requests, and whose body answers them.
type Case = (
    Vec<Value>,
    Option<(&'static str, Share)>,
    &'static [(&'static str, &'static str)],
);

fn plain(path: &str, body: &str) -> Value {
    route("get", path, body)
}

/// One that answers with `a=1` in the query.
fn maybe(path: &str, body: &str) -> Value {
    let rule = json!({ "target": "query", "modifier": "a", "value": "1", "operator": "equals" });
    fallback(path, body, &json!([rule]))
}

/// The Rules of one that answers every request with this method.
fn method(name: &str) -> Value {
    json!([{ "target": "method", "value": name, "operator": "equals" }])
}

fn fallback_cases() -> Vec<Case> {
    let never = fallback("a/:x", "1", &json!([]));
    // The Rules are on a Response that is not the default one.
    let mut other = never.clone();
    let mut second = response("other");
    second["default"] = json!(false);
    second["rules"] = maybe("a", "")["responses"][0]["rules"].clone();
    other["responses"] = json!([other["responses"][0], second]);
    let mut crud = maybe("a", "crud");
    crud["type"] = json!("crud");

    let some = Some(("1", Share::Some));
    vec![
        // On the default Response, which needs them fulfilled as any other.
        (
            vec![maybe("a/:x", "1"), plain("a/b", "2")],
            some,
            &[("/a/b", "2"), ("/a/b?a=1", "1")],
        ),
        (
            vec![other, plain("a/b", "2")],
            some,
            &[("/a/b", "2"), ("/a/b?a=1", "other")],
        ),
        // Whether Rules always match is not worked out.
        (
            vec![fallback("a/:x", "1", &method("get")), plain("a/b", "2")],
            some,
            &[("/a/b", "1")],
        ),
        (
            vec![never, plain("a/b", "2")],
            None,
            &[("/a/b", "2"), ("/a/b?a=1", "2")],
        ),
        (
            vec![crud, plain("a/b", "2")],
            Some(("crud", Share::Some)),
            &[("/a/b", "2"), ("/a/b?a=1", "crud")],
        ),
    ]
}

/// With two earlier Routes.
fn cases_of_two() -> Vec<Case> {
    vec![
        // One that may answer is named, and does not hide one that does.
        (
            vec![
                fallback("a/:x", "1", &method("get")),
                plain("a/:y", "2"),
                plain("a/b", "3"),
            ],
            Some(("1", Share::Together)),
            &[("/a/b", "1")],
        ),
        (
            vec![
                fallback("a/:x", "1", &method("post")),
                plain("a/:y", "2"),
                plain("a/b", "3"),
            ],
            Some(("1", Share::Together)),
            &[("/a/b", "2")],
        ),
        (
            vec![maybe("a/:x", "1"), plain("a/:y", "2"), plain("a/b", "3")],
            Some(("1", Share::Together)),
            &[("/a/b", "2"), ("/a/b?a=1", "1")],
        ),
        (
            vec![plain("a/:x", "1"), maybe("a/:y", "2"), plain("a/b", "3")],
            Some(("1", Share::All)),
            &[("/a/b", "1"), ("/a/b?a=1", "1")],
        ),
        (
            vec![maybe("a", "1"), plain("a/b", "2"), plain("a{/:x}", "3")],
            Some(("1", Share::Some)),
            &[("/a", "3"), ("/a?a=1", "1"), ("/a/b", "2"), ("/a/c", "3")],
        ),
    ]
}

/// The Mock Server has to agree.
#[tokio::test]
async fn a_fallback_route_takes_what_its_rules_may_match() {
    for (routes, expected, requests) in fallback_cases().into_iter().chain(cases_of_two()) {
        let case = json!(routes).to_string();
        let opened = Environment::parse_or_repair(&json!({ "routes": routes }).to_string());
        let environment = opened.expect("an Environment").environment;
        let last = environment.routes.last().expect("a Route");
        let taken = taken_routes(&environment);
        let taken = taken.get(last.uuid.as_str());
        let taken = taken.map(|taken| (taken.by.responses[0].body.as_str(), Share::of(taken)));
        assert_eq!(taken, expected, "{case}");

        let server = start(&routes, json!({})).await;
        for (request, body) in requests {
            assert_eq!(server.get(request).await.text(), *body, "{request} {case}");
        }
    }
}

#[test]
fn an_earlier_route_takes_only_requests_of_its_methods() {
    let fallback = |mut route: Value| {
        route["responseMode"] = json!("FALLBACK");
        route
    };
    let bare = |mut route: Value| {
        route["responses"] = json!([]);
        route
    };
    let http = |method: &str, path: &str| route(method, path, "http");
    let crud = |path: &str| typed("crud", path, "crud");
    let ws = |path: &str| typed("ws", path, "ws");
    for (earlier, later, expected) in [
        (http("get", "a"), http("post", "a"), Share::Nothing),
        (http("all", "a"), http("post", "a"), Share::All),
        (http("get", "a"), http("all", "a"), Share::Nothing),
        (crud("a"), typed("crud", "a", "other"), Share::All),
        (http("all", "a/:id?"), crud("a"), Share::All),
        (http("delete", "a/:id"), crud("a"), Share::Some),
        (crud("a"), http("get", "a/1"), Share::All),
        (crud("a"), http("post", "a/1"), Share::Nothing),
        (crud("a/"), http("get", "a/1"), Share::All),
        // They are asked for apart.
        (http("all", "*"), ws("a"), Share::Nothing),
        (ws("a"), http("get", "a"), Share::Nothing),
        (ws("a/:id"), ws("a/me"), Share::All),
        // Without Rules it passes on everything, but a WebSocket cannot be passed on.
        (
            fallback(http("get", "a")),
            route("get", "a", "other"),
            Share::Nothing,
        ),
        (fallback(ws("a/:id")), ws("a/me"), Share::All),
        // The server leaves it out.
        (
            bare(http("get", "a")),
            route("get", "a", "other"),
            Share::Nothing,
        ),
    ] {
        assert_eq!(
            share("", &earlier, &later),
            expected,
            "{earlier} before {later}"
        );
    }
}

/// The order is that of the list, and each request goes to the first Route that is for it.
#[test]
fn several_earlier_routes_can_take_all_requests_together() {
    let routes = [
        route("get", "a/b", "1"),
        route("get", "a/:x", "2"),
        route("get", ":y", "3"),
        route("get", "a{/:x}", "4"),
    ];
    let order =
        [3, 0, 1, 2].map(|at: usize| json!({ "type": "route", "uuid": routes[at]["uuid"] }));
    let in_list = json!({ "routes": routes, "rootChildren": order });
    let as_written = json!({ "routes": routes, "rootChildren": [] });
    let taken = |file: &Value| -> Vec<(String, String, Share)> {
        let opened = Environment::parse_or_repair(&file.to_string()).expect("an Environment");
        let environment = opened.environment;
        let taken = taken_routes(&environment);
        let routes = environment.routes.iter();
        routes
            .filter_map(|route| {
                let taken = taken.get(route.uuid.as_str())?;
                let [later, by] = [route, taken.by].map(|one| one.responses[0].body.clone());
                Some((later, by, Share::of(taken)))
            })
            .collect()
    };
    let expected = |all: &[(&str, &str, Share)]| -> Vec<(String, String, Share)> {
        let all = all.iter();
        all.map(|&(later, by, whole)| (later.to_owned(), by.to_owned(), whole))
            .collect()
    };

    assert_eq!(
        taken(&as_written),
        expected(&[("4", "2", Share::Together)]),
        "the second takes `/a/1`, and the third `/a`"
    );
    assert_eq!(
        taken(&in_list),
        expected(&[("1", "4", Share::All), ("2", "4", Share::All)])
    );
}
