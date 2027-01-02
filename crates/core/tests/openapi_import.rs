//! `OpenAPI` and Swagger to Environment.
//!
//! The specifications and expected Environments in `data/openapi/` and most cases are Mockoon's, MIT
//! license, see `THIRD_PARTY_NOTICES.md`.

use mockaw_core::openapi::{self, Document, ImportError};
use mockaw_core::{Environment, Route, RouteResponse};
use serde_json::{Value, json};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn import(specification: &str) -> Environment {
    openapi::import(specification, None)
        .expect("imports")
        .environment
}

/// The Responses of a `get` Route whose 200 Response has this `content`.
fn answers(content: &Value) -> Vec<RouteResponse> {
    let specification = json!({
        "openapi": "3.0.0",
        "paths": { "/a": { "get": { "responses": { "200": {
            "description": "the description", "content": content
        } } } } },
        "components": { "examples": { "Shared": { "value": { "shared": true } } } },
    });
    import(&specification.to_string())
        .routes
        .remove(0)
        .responses
}

/// Label, body and whether it is the Default Response.
fn summary(responses: &[RouteResponse]) -> Vec<(&str, &str, bool)> {
    responses
        .iter()
        .map(|r| (r.label.as_str(), r.body.as_str(), r.is_default))
        .collect()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn route<'a>(environment: &'a Environment, endpoint: &str) -> &'a Route {
    let found = environment.routes.iter().find(|r| r.endpoint == endpoint);
    found.expect("the route exists")
}

/// One `get` Route whose JSON Response has this schema; gives the generated body.
fn body_of(schema: &Value) -> String {
    let specification = json!({
        "openapi": "3.0.0",
        "info": { "title": "t", "version": "1" },
        "paths": { "/a": { "get": { "responses": { "200": {
            "content": { "application/json": { "schema": schema } }
        } } } } },
    });
    import(&specification.to_string()).routes[0].responses[0]
        .body
        .clone()
}

/// Ids are random and Mockoon's app assigns its own port.
fn clear_ids(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                if key == "uuid" || key == "port" {
                    *value = Value::Null;
                } else {
                    clear_ids(value);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(clear_ids),
        _ => {}
    }
}

/// Stands in for the one document a sample fetches from the web.
#[expect(clippy::unnecessary_wraps, reason = "the signature of a loader")]
fn external(_: Option<&str>, url: &str) -> Result<Document, String> {
    let content = "ExtSchema: { type: object, properties: { extprop: { type: string } } }";
    Ok(Document {
        location: url.to_owned(),
        content: content.to_owned(),
    })
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn assert_imports_like_mockoon(specification: &str, expected: &str) {
    let mut load = external;
    let imported = openapi::import(specification, Some(&mut load)).expect("imports");
    let imported = imported.environment;
    let mut actual = serde_json::to_value(imported).expect("serializes");
    let mut expected: Value = serde_json::from_str(expected).expect("json");
    clear_ids(&mut actual);
    clear_ids(&mut expected);
    // Mockoon's references were saved at its current format version.
    expected["lastMigration"] = actual["lastMigration"].clone();
    assert_eq!(actual, expected);
}

macro_rules! reference {
    ($test:ident, $name:literal) => {
        #[test]
        fn $test() {
            assert_imports_like_mockoon(
                include_str!(concat!("data/openapi/", $name, ".yaml")),
                include_str!(concat!("data/openapi/", $name, ".imported.json")),
            );
        }
    };
}

reference!(swagger_custom_schema, "custom-schema-v2");
reference!(swagger_without_a_prefix, "custom-schema-no-prefix-v2");
reference!(swagger_petstore, "petstore-v2");
reference!(openapi_custom_schema, "custom-schema-v3");
reference!(openapi_without_a_prefix, "custom-schema-no-prefix-v3");
reference!(openapi_petstore, "petstore-v3");

const V3: &str = include_str!("data/openapi/openapi-v3.yaml");

#[test]
fn server_url_is_the_prefix() {
    assert_eq!(import(V3).endpoint_prefix, "prefix");
}

#[test]
fn the_prefix_is_the_path_of_a_server_url_of_any_form() {
    let cases = [
        ("/base", "base"),
        ("base", ""),
        ("http://example.test", ""),
        ("https://user@example.test:8080/a b/v1?x=1#y", "a%20b/v1"),
        // As in Mockoon, only one slash is removed.
        ("//example.test/api", "/example.test/api"),
        ("{scheme}://example.test/{unknown}/v1", ""),
    ];
    for (url, prefix) in cases {
        let specification = json!({ "openapi": "3.1.0", "servers": [{ "url": url }], "paths": {} });
        let environment = import(&specification.to_string());

        assert_eq!(environment.endpoint_prefix, prefix, "{url}");
    }
}

#[test]
fn a_route_without_examples_has_one_response() {
    let environment = import(V3);
    let responses = &route(&environment, "without-examples").responses;

    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].label, "Default response");
}

#[test]
fn every_example_is_a_response_and_the_first_is_the_default() {
    let environment = import(V3);
    let responses = &route(&environment, "with-examples").responses;

    let labels: Vec<_> = responses.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Sports", "Music"]);
    let defaults: Vec<_> = responses.iter().map(|r| r.is_default).collect();
    assert_eq!(defaults, [true, false]);
}

#[test]
fn an_example_is_the_body_of_its_response() {
    let environment = import(V3);

    assert_eq!(
        route(&environment, "with-one-example").responses[0].body,
        "[\n  {\n    \"id\": 1,\n    \"name\": \"Basketball\"\n  },\n  {\n    \"id\": 2,\n    \
         \"name\": \"Volleyball\"\n  }\n]"
    );
}

#[test]
fn swagger_examples_become_responses() {
    let environment = import(include_str!("data/openapi/swagger.json"));
    let responses = &route(&environment, "with-one-example").responses;

    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].label, "Sports");
    // It is JSON written as a string.
    assert!(responses[0].body.starts_with("[\n  {\n    \"id\": \"1\""));
}

#[test]
fn the_example_of_the_media_type_comes_before_that_of_the_schema() {
    let responses = answers(&json!({ "application/json": {
        "schema": { "type": "object", "example": { "from": "schema" } },
        "example": { "from": "media" },
    } }));

    assert_eq!(
        summary(&responses),
        [("the description", "{\n  \"from\": \"media\"\n}", true)]
    );
}

#[test]
fn examples_come_before_the_schema_and_may_be_references() {
    let responses = answers(&json!({ "application/json": {
        "schema": { "type": "object", "example": { "from": "schema" } },
        "examples": {
            "one": { "$ref": "#/components/examples/Shared" },
            "two": { "value": 2 },
        },
    } }));

    assert_eq!(
        summary(&responses),
        [
            ("one", "{\n  \"shared\": true\n}", true),
            ("two", "2", false)
        ]
    );
}

#[test]
fn the_example_of_the_schema_comes_before_a_generated_body() {
    let responses = answers(&json!({ "application/json": {
        "schema": { "type": "string", "enum": ["a", "b"], "example": "b" },
    } }));

    assert_eq!(responses[0].body, "\"b\"");
}

#[test]
fn a_null_example_is_an_example() {
    let fallback = json!({ "type": "string", "example": "fallback" });
    let cases = [
        json!({ "schema": fallback, "example": null }),
        json!({ "schema": fallback, "examples": { "one": { "value": null } } }),
        json!({ "schema": { "type": "string", "example": null } }),
    ];
    for media in cases {
        let specification = json!({
            "openapi": "3.1.0",
            "paths": { "/a": { "get": { "responses": { "200": {
                "content": { "application/json": media }
            } } } } },
        });
        let imported = openapi::import(&specification.to_string(), None).expect("imports");

        assert_eq!(
            imported.environment.routes[0].responses[0].body, "null",
            "{media}"
        );
        assert_eq!(imported.warnings, Vec::<String>::new(), "{media}");
    }
    let swagger = r#"
swagger: "2.0"
paths: { /a: { get: { responses: { 200: { schema: { type: string, example: null } } } } } }
"#;
    assert_eq!(import(swagger).routes[0].responses[0].body, "null");
}

#[test]
fn json_is_written_readably_and_text_as_text() {
    let cases = [
        ("application/json", json!("{\"a\":1}"), "{\n  \"a\": 1\n}"),
        ("application/json", json!("plain"), "\"plain\""),
        ("application/xml", json!("<a>1</a>"), "<a>1</a>"),
        ("text/plain", json!("{\"a\":1}"), "{\"a\":1}"),
        ("*/*", json!("{\"a\":1}"), "{\n  \"a\": 1\n}"),
        ("*/*", json!("pong"), "pong"),
    ];
    for (media_type, example, body) in cases {
        for content in [
            json!({ media_type: { "example": example } }),
            json!({ media_type: { "schema": { "type": "string", "example": example } } }),
        ] {
            let responses = answers(&content);

            assert_eq!(responses[0].body, body, "{content}");
            assert_eq!(responses[0].headers[0].value, media_type, "{content}");
        }
    }
}

#[test]
fn text_is_taken_when_the_json_media_type_says_nothing() {
    let responses = answers(&json!({
        "application/json": {},
        "text/csv": { "example": "a,b" },
    }));

    assert_eq!(responses[0].body, "a,b");
    assert_eq!(responses[0].headers[0].value, "text/csv");
}

#[test]
fn the_media_type_with_the_better_example_is_taken() {
    let schema = json!({ "schema": { "type": "string" } });
    let schema_example = json!({ "schema": { "type": "string", "example": "s" } });
    let examples = json!({ "examples": { "one": { "value": "x" } } });
    let external = json!({ "examples": { "one": { "externalValue": "http://example.test" } } });
    let example = json!({ "example": "e" });
    let cases = [
        // Each source beats the next, whichever media type has it.
        (&schema, &example, "text/plain", "e"),
        (&schema_example, &examples, "text/plain", "x"),
        (&examples, &example, "text/plain", "e"),
        (&schema, &schema_example, "text/plain", "s"),
        // A body generated from the JSON schema beats a media type that says nothing usable.
        (&schema, &external, "application/json", "\"\""),
        (&schema, &schema, "application/json", "\"\""),
        // JSON breaks a tie.
        (&example, &example, "application/json", "\"e\""),
        (
            &schema_example,
            &schema_example,
            "application/json",
            "\"s\"",
        ),
    ];
    for (json_media, text_media, media_type, body) in cases {
        // Text first, so that the order does not decide.
        let content = json!({ "text/plain": text_media, "application/json": json_media });
        let responses = answers(&content);

        assert_eq!(responses[0].body, body, "{content}");
        assert_eq!(responses[0].headers[0].value, media_type, "{content}");
    }
}

#[test]
fn swagger_examples_by_media_type() {
    let specification = r#"
swagger: "2.0"
paths:
  /a:
    get:
      produces: [application/xml]
      responses:
        200:
          examples:
            application/xml: "<a/>"
            application/json: { b: 1 }
            Named: <b/>
"#;
    let environment = import(specification);
    let responses = &environment.routes[0].responses;

    assert_eq!(
        summary(responses),
        [
            ("application/xml", "<a/>", true),
            ("application/json", "{\n  \"b\": 1\n}", false),
            ("Named", "<b/>", false)
        ]
    );
    let types: Vec<_> = responses.iter().map(|r| &r.headers[0].value).collect();
    // A name that is no media type leaves what `produces` says.
    assert_eq!(
        types,
        ["application/xml", "application/json", "application/xml"]
    );
}

#[test]
fn a_swagger_schema_without_produces_is_json() {
    let specification = r#"
swagger: "2.0"
paths:
  /a:
    get:
      responses:
        200:
          schema: { type: object, example: { a: 1 } }
"#;

    assert_eq!(
        import(specification).routes[0].responses[0].body,
        "{\n  \"a\": 1\n}"
    );
}

#[test]
fn an_example_with_braces_is_not_run_as_a_template() {
    let responses = answers(&json!({ "application/json": { "example": { "a": "{{ b }}" } } }));
    let plain = answers(&json!({ "application/json": { "example": { "a": { "b": {} } } } }));

    assert_eq!(responses[0].body, "{\n  \"a\": \"{{ b }}\"\n}");
    assert!(responses[0].disable_templating);
    assert!(!plain[0].disable_templating);
}

#[test]
fn an_example_inside_a_generated_body_has_its_braces_escaped() {
    let schema = json!({ "type": "object", "properties": {
        "n": { "type": "integer" },
        "s": { "type": "string", "example": "{{oops {{{x" },
        "d": { "type": "string", "default": "{{faker 'number.int'}}" },
    } });

    assert_eq!(
        body_of(&schema),
        "{\n  \"n\": {{faker 'number.int' max=99999}},\n  \"s\": \"\\{{oops \\{{{x\",\n  \
         \"d\": \"\\{{faker 'number.int'}}\"\n}"
    );
}

#[test]
fn a_header_example_with_braces_is_escaped() {
    let specification = json!({
        "openapi": "3.0.0",
        "paths": { "/a": { "get": { "responses": { "200": {
            "headers": { "X-Id": { "example": "{{id}}" } }
        } } } } },
    });
    let environment = import(&specification.to_string());

    assert_eq!(
        environment.routes[0].responses[0].headers[1].value,
        "\\{{id}}"
    );
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn warnings_of(specification: &Value) -> Vec<String> {
    let imported = openapi::import(&specification.to_string(), None);
    imported.expect("imports").warnings
}

#[test]
fn what_is_left_out_is_told_in_one_line_for_each_kind() {
    let content = |content: Value| json!({ "description": "d", "content": content });
    // XML is not generated from a schema.
    let empty = content(json!({ "application/xml": { "schema": { "type": "object" } } }));
    let specification = json!({
        "openapi": "3.0.0",
        "paths": {
            "/a": { "get": { "responses": { "200": empty, "201": empty, "202": empty, "203": empty } } },
            "/b": { "get": { "responses": {
                "200": content(json!({
                    "application/json": { "examples": {
                        "far": { "externalValue": "http://example.test/a.json" },
                        "lost": { "$ref": "#/components/examples/none" },
                        "here": { "value": 1 },
                    } },
                    "application/xml": { "examples": { "x": { "value": "<a/>" } } },
                })),
                "2XX": { "description": "range" },
                "x-note": {},
            } } },
        },
    });

    assert_eq!(
        warnings_of(&specification),
        [
            "4 Response(s) with an empty body although the specification describes one: \
             GET /a 200, GET /a 201, GET /a 202 and 1 more",
            "1 example(s) with externalValue not fetched: GET /b 200 far",
            "1 example(s) without a value left out: GET /b 200 lost",
            "1 other media type(s) with examples left out: GET /b 200 application/xml",
            "1 status code(s) that are not a number left out: GET /b 2XX",
        ]
    );
}

#[test]
fn a_response_takes_at_most_a_hundred_examples() {
    let examples: serde_json::Map<_, _> = (0..103)
        .map(|n| (format!("e{n}"), json!({ "value": n })))
        .collect();
    let response = json!({ "content": { "application/json": { "examples": examples } } });
    let specification = json!({
        "openapi": "3.0.0",
        "paths": { "/a": { "get": { "responses": { "200": response, "404": response } } } },
    });
    let imported = openapi::import(&specification.to_string(), None).expect("imports");

    assert_eq!(imported.environment.routes[0].responses.len(), 200);
    assert_eq!(
        imported.warnings,
        ["6 example(s) over the limit of 100 for one response left out: GET /a 200, GET /a 404"]
    );
}

#[test]
fn swagger_examples_have_the_same_limit() {
    let examples: serde_json::Map<_, _> = (0..101).map(|n| (format!("e{n}"), json!(n))).collect();
    let specification = json!({
        "swagger": "2.0",
        "paths": { "/a": { "get": { "responses": { "200": { "examples": examples } } } } },
    });
    let imported = openapi::import(&specification.to_string(), None).expect("imports");

    assert_eq!(imported.environment.routes[0].responses.len(), 100);
    assert_eq!(
        imported.warnings,
        ["1 example(s) over the limit of 100 for one response left out: GET /a 200"]
    );
}

#[test]
fn a_schema_example_of_another_media_type_is_warned_about() {
    let own = json!({ "type": "string", "example": "x" });
    let shared = json!({ "$ref": "#/components/schemas/Shared" });
    let ok = |json_schema: &Value, xml_schema: &Value| {
        json!({ "get": { "responses": { "200": { "content": {
            "application/json": { "schema": json_schema },
            "application/xml": { "schema": xml_schema },
        } } } } })
    };
    let specification = json!({
        "openapi": "3.0.0",
        // One schema for both media types loses nothing.
        "paths": { "/own": ok(&own, &own), "/shared": ok(&shared, &shared) },
        "components": { "schemas": { "Shared": own } },
    });

    assert_eq!(
        warnings_of(&specification),
        ["1 other media type(s) with examples left out: GET /own 200 application/xml"]
    );
}

#[test]
fn a_body_that_is_not_described_is_no_warning() {
    let specification = json!({
        "openapi": "3.0.0",
        "paths": { "/a": { "get": { "responses": {
            "200": { "description": "d", "content": { "application/json": {} } },
            "204": { "description": "d" },
            "205": { "content": { "text/plain": { "example": "" } } },
        } } } },
    });
    let imported = openapi::import(&specification.to_string(), None).expect("imports");

    assert_eq!(imported.warnings, Vec::<String>::new());
    let bodies: Vec<_> = imported.environment.routes[0]
        .responses
        .iter()
        .map(|r| &r.body)
        .collect();
    assert_eq!(bodies, ["", "", ""]);
}

#[test]
fn number_and_boolean_enums_are_not_quoted() {
    let integers = json!({ "type": "object", "properties": {
        "n": { "type": "integer", "enum": [0, 1, 2, 3] },
        "b": { "type": "boolean", "enum": [true, false] },
    } });

    assert_eq!(
        body_of(&integers),
        "{\n  \"n\": {{oneOf 0 1 2 3}},\n  \"b\": {{oneOf true false}}\n}"
    );
}

#[test]
fn string_enums_stay_quoted() {
    let strings = json!({ "type": "string", "enum": ["draft", "published"] });

    assert_eq!(body_of(&strings), "\"{{oneOf 'draft' 'published'}}\"");
}

#[test]
fn types_and_formats_become_mockoon_templates() {
    let schema = json!({ "type": "object", "properties": {
        "i": { "type": "integer" },
        "f": { "type": "number", "format": "double" },
        "d": { "type": "string", "format": "date" },
        "t": { "type": "string", "format": "date-time" },
        "e": { "type": "string", "format": "email" },
        "u": { "type": "string", "format": "uuid" },
        "b": { "type": "boolean" },
        "a": { "type": "array", "items": { "type": "string" } },
        "false": { "type": "boolean", "default": false },
    } });

    assert_eq!(
        body_of(&schema),
        r#"{
  "i": {{faker 'number.int' max=99999}},
  "f": {{faker 'number.float'}},
  "d": "{{date '2019' (now) 'yyyy-MM-dd'}}",
  "t": "{{faker 'date.recent' 365}}",
  "e": "{{faker 'internet.email'}}",
  "u": "{{faker 'string.uuid'}}",
  "b": {{faker 'datatype.boolean'}},
  "a": [
    ""
  ],
  "false": false
}"#
    );
}

#[test]
fn a_schema_that_refers_to_itself_stops_at_the_second_visit() {
    let specification = r##"
openapi: 3.0.0
info: { title: tree, version: "1" }
paths:
  /tree:
    get:
      responses:
        200:
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Node" }
components:
  schemas:
    Node:
      type: object
      properties:
        name: { type: string }
        children:
          type: array
          items: { $ref: "#/components/schemas/Node" }
"##;

    assert_eq!(
        import(specification).routes[0].responses[0].body,
        "{\n  \"name\": \"\",\n  \"children\": [\n    \"\"\n  ]\n}"
    );
}

#[test]
fn references_in_a_pointer_can_name_keys_with_slashes() {
    let specification = r##"{
      "openapi": "3.0.0",
      "paths": {
        "/a": { "get": { "responses": { "200": { "description": "one" } } } },
        "/b": { "$ref": "#/paths/~1a" }
      }
    }"##;

    assert_eq!(route(&import(specification), "b").responses[0].label, "one");
}

#[test]
fn responses_are_listed_by_status_with_the_default_one_last() {
    let specification = r"
openapi: 3.0.0
paths:
  /a:
    get:
      responses:
        default: { description: other }
        404: { description: missing }
        2XX: { description: range }
        201: { description: created }
";
    let environment = import(specification);

    let responses: Vec<_> = environment.routes[0]
        .responses
        .iter()
        .map(|r| (r.status_code, r.label.as_str()))
        .collect();
    assert_eq!(
        responses,
        [(201, "created"), (404, "missing"), (200, "other")]
    );
}

#[test]
fn yaml_is_read_as_version_1_2() {
    let specification = r"
openapi: 3.0.0
info: { title: no, version: 2019-01-01 }
paths:
  /a:
    get:
      responses:
        200:
          content:
            application/json:
              schema:
                example: { on: yes, date: 2019-01-01, whole: 1.0, half: 0.5 }
";
    let environment = import(specification);

    assert_eq!(environment.name, "no");
    assert_eq!(
        environment.routes[0].responses[0].body,
        "{\n  \"on\": \"yes\",\n  \"date\": \"2019-01-01\",\n  \"whole\": 1,\n  \"half\": 0.5\n}"
    );
}

#[test]
fn something_else_is_refused() {
    for text in ["{}", "hello", "openapi: 4.0.0\npaths: {}"] {
        let result = openapi::import(text, None);
        assert!(
            matches!(result, Err(ImportError::NotASpecification)),
            "{text}: {result:?}"
        );
    }
    let broken = openapi::import("{ not: [yaml", None);
    assert!(matches!(broken, Err(ImportError::Syntax(_))), "{broken:?}");
}

#[test]
fn yaml_aliases_that_multiply_are_refused() {
    let mut bomb = String::from("openapi: 3.0.0\npaths: {}\na0: &a0 [x,x,x,x,x,x,x,x,x]\n");
    for level in 1..10 {
        let previous = format!("*a{}", level - 1);
        let items = [previous.as_str(); 9].join(",");
        bomb += &[
            "a",
            &level.to_string(),
            ": &a",
            &level.to_string(),
            " [",
            &items,
            "]\n",
        ]
        .concat();
    }

    let result = openapi::import(&bomb, None);

    assert!(matches!(result, Err(ImportError::Syntax(_))), "{result:?}");
}

#[test]
fn references_that_multiply_are_refused() {
    let mut schemas = serde_json::Map::new();
    schemas.insert("S0".to_owned(), json!({ "type": "integer" }));
    for level in 1..40 {
        let previous = json!({ "$ref": format!("#/components/schemas/S{}", level - 1) });
        schemas.insert(
            format!("S{level}"),
            json!({ "type": "object", "properties": { "a": previous, "b": previous } }),
        );
    }
    let specification = json!({
        "openapi": "3.0.0",
        "paths": { "/a": { "get": { "responses": { "200": {
            "content": { "application/json": {
                "schema": { "$ref": "#/components/schemas/S39" }
            } }
        } } } } },
        "components": { "schemas": schemas },
    });

    let result = openapi::import(&specification.to_string(), None);

    assert!(matches!(result, Err(ImportError::TooLarge)), "{result:?}");
}

#[test]
fn a_very_long_chain_of_references_is_refused_instead_of_crashing() {
    let mut schemas = serde_json::Map::new();
    for level in 0..5000 {
        let next = json!({ "$ref": format!("#/components/schemas/S{}", level + 1) });
        schemas.insert(format!("S{level}"), json!({ "items": next }));
    }
    let specification = json!({
        "openapi": "3.0.0",
        "paths": {},
        "components": { "schemas": schemas },
    });

    let result = openapi::import(&specification.to_string(), None);

    assert!(matches!(result, Err(ImportError::TooLarge)), "{result:?}");
}
