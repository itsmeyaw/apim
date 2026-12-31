//! Environment to `OpenAPI`.
//!
//! `data/openapi/export.*` are Mockoon's, MIT license, see `THIRD_PARTY_NOTICES.md`.

use mockaw_core::openapi::{self, Format};
use mockaw_core::{Environment, Header, Method, Route, RouteResponse};
use serde_json::{Value, json};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn reference_environment() -> Environment {
    let json = include_str!("data/openapi/export.env.json");
    Environment::parse(json).expect("opens").environment
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn export(environment: &Environment, format: Format) -> String {
    openapi::export(environment, format).expect("exports")
}

#[test]
fn json_is_what_mockoon_writes() {
    let exported = export(&reference_environment(), Format::Json);

    let actual: Value = serde_json::from_str(&exported).expect("json");
    let expected: Value =
        serde_json::from_str(include_str!("data/openapi/export.json")).expect("json");
    assert_eq!(actual, expected);
    assert!(!exported.contains('\n'));
}

#[test]
fn yaml_is_what_mockoon_writes() {
    assert_eq!(
        export(&reference_environment(), Format::Yaml),
        include_str!("data/openapi/export.yaml")
    );
}

/// An Environment with one Route answering this body.
fn answering(body: &str) -> Environment {
    let mut environment = Environment::new(body.to_owned());
    let response = RouteResponse {
        body: body.to_owned(),
        label: body.to_owned(),
        headers: vec![Header::new(body, body)],
        ..RouteResponse::new()
    };
    let route = Route::http(Method::Get, "a".to_owned(), vec![response]);
    environment.root_children = vec![mockaw_core::FolderChild::new(
        mockaw_core::ChildType::Route,
        route.uuid.as_str(),
    )];
    environment.routes = vec![route];
    environment
}

/// The same specification whether written as JSON or YAML, whatever text is in it.
#[test]
fn yaml_reads_back_as_the_json() {
    let texts = [
        "",
        " ",
        "a: b",
        "a #b",
        "- a",
        "null",
        "True",
        "~",
        "12",
        "1.5e3",
        "0x1f",
        "0X1F",
        "0b1",
        "1_000",
        "010",
        "a\n  ",
        "a\n   \nb",
        ".inf",
        "+1",
        "2019-01-01",
        "yes",
        "trailing ",
        "key:",
        "\"quoted\"",
        "it's \"both\"",
        "[1]",
        "{\"a\": 1}",
        "{{faker 'x'}}",
        "one\ntwo",
        "one\ntwo\n",
        "one\n\n",
        "\n  indented",
        "  indented\nnot",
        "tab\tand\r\n",
        "bell\u{7} del\u{7f} next\u{85} line\u{2028} bom\u{feff}",
        "snow \u{2603}",
        "- [\n  #\n\n  x: y\n]",
    ];
    for text in texts {
        let environment = answering(text);
        let json: Value = serde_json::from_str(&export(&environment, Format::Json)).expect("json");
        let yaml = export(&environment, Format::Yaml);

        let read: Value = serde_saphyr::from_str_with_options(
            &yaml,
            serde_saphyr::options! {
                strict_booleans: true,
                allow_numeric_underscores: false,
                lowercase_radix_prefixes_only: true,
            },
        )
        .unwrap_or_else(|error| panic!("{text:?}: {error}\n{yaml}"));

        assert_eq!(read, json, "{text:?}\n{yaml}");
    }
}

#[test]
fn an_import_of_an_export_keeps_routes_statuses_and_examples() {
    let specification = include_str!("data/openapi/openapi-v3.yaml");
    let first = openapi::import(specification, None)
        .expect("imports")
        .environment;

    for format in [Format::Json, Format::Yaml] {
        let again = openapi::import(&export(&first, format), None)
            .expect("imports")
            .environment;

        assert_eq!(again.endpoint_prefix, first.endpoint_prefix);
        assert_eq!(statuses(&again), statuses(&first), "{format:?}");
    }
}

/// The body, whether templating is off and the `Content-Type` of the first Response.
fn first_response(environment: &Environment) -> (&str, bool, &str) {
    let response = &environment.routes[0].responses[0];
    let content_type = response.headers[0].value.as_str();
    (&response.body, response.disable_templating, content_type)
}

#[test]
fn bodies_sent_as_written_survive_an_export_and_import() {
    let cases = [
        ("text/plain", json!("{{name}}")),
        ("text/plain", json!("0")),
        ("text/plain", json!("")),
        ("application/xml", json!("<a>{{x}}</a>")),
        ("application/json", json!("0")),
        ("application/json", json!("plain")),
        ("application/json", json!(0)),
        ("application/json", json!(false)),
        ("application/json", json!(null)),
        ("application/json", json!({ "a": "{{ b" })),
        ("application/json", json!([1])),
        ("*/*", json!("pong")),
    ];
    for (media_type, example) in cases {
        let specification = json!({
            "openapi": "3.0.0",
            "paths": { "/a": { "get": { "responses": { "200": {
                "content": { media_type: { "example": example } }
            } } } } },
        });
        let first = openapi::import(&specification.to_string(), None).expect("imports");

        for format in [Format::Json, Format::Yaml] {
            let exported = export(&first.environment, format);
            let again = openapi::import(&exported, None).expect("imports");

            assert_eq!(
                first_response(&again.environment),
                first_response(&first.environment),
                "{media_type} {example} {format:?}"
            );
        }
    }
}

/// The `example` exported for a Response with this body and `Content-Type`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn example_of(content_type: &str, body: &str, templating_off: bool) -> Value {
    let mut environment = answering(body);
    let response = &mut environment.routes[0].responses[0];
    response.headers = vec![Header::new("Content-Type", content_type)];
    response.disable_templating = templating_off;
    let exported = export(&environment, Format::Json);
    let exported: Value = serde_json::from_str(&exported).expect("json");
    let content = &exported["paths"]["/a"]["get"]["responses"]["200"]["content"];
    content[content_type]["example"].clone()
}

#[test]
fn the_exported_example_is_the_body_where_it_is_sent_as_written() {
    let json = "application/json";
    assert_eq!(example_of(json, r#"{"a":1}"#, true), json!({ "a": 1 }));
    assert_eq!(example_of(json, "{oops", true), json!("{oops"));
    assert_eq!(
        example_of("text/html", "<p>{{a}}</p>", false),
        json!("<p>{{a}}</p>")
    );
    // As Mockoon: the text of JSON, and `{}` for a Template that is no JSON.
    assert_eq!(example_of(json, r#"{"a":1}"#, false), json!(r#"{"a":1}"#));
    assert_eq!(example_of(json, r#""{{a}}""#, false), json!(r#""{{a}}""#));
    assert_eq!(example_of(json, r#"{"a":{{a}}}"#, false), json!({}));
}

/// Method, path and status codes of each Route.
fn statuses(environment: &Environment) -> Vec<(Method, &str, Vec<u16>)> {
    let routes = environment.routes.iter();
    routes
        .map(|route| {
            // OpenAPI has one entry for each status code.
            let mut codes: Vec<u16> = route.responses.iter().map(|r| r.status_code).collect();
            codes.dedup();
            (route.method, route.endpoint.as_str(), codes)
        })
        .collect()
}

#[test]
fn a_crud_route_is_nine_operations() {
    let mut environment = reference_environment();
    environment.folders.clear();
    let exported = export(&environment, Format::Json);
    let specification: Value = serde_json::from_str(&exported).expect("json");

    assert_eq!(
        specification["paths"]["/resources/{id}"]["delete"]["parameters"],
        json!([{ "name": "id", "in": "path", "schema": { "type": "string" }, "required": true }])
    );
}
