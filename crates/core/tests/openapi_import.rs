//! `OpenAPI` and Swagger to Environment.
//!
//! The specifications and expected Environments in `data/openapi/` and most cases are Mockoon's, MIT
//! license, see `THIRD_PARTY_NOTICES.md`.

use mockaw_core::openapi::{self, Document, ImportError};
use mockaw_core::{Environment, Route};
use serde_json::{Value, json};

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn import(specification: &str) -> Environment {
    openapi::import(specification, None).expect("imports")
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
fn every_example_is_a_response_after_the_default_one() {
    let environment = import(V3);
    let responses = &route(&environment, "with-examples").responses;

    let labels: Vec<_> = responses.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Default response", "Sports", "Music"]);
    let defaults: Vec<_> = responses.iter().map(|r| r.is_default).collect();
    assert_eq!(defaults, [true, false, false]);
}

#[test]
fn an_example_is_the_body_of_its_response() {
    let environment = import(V3);

    assert_eq!(
        route(&environment, "with-one-example").responses[1].body,
        "[\n  {\n    \"id\": 1,\n    \"name\": \"Basketball\"\n  },\n  {\n    \"id\": 2,\n    \
         \"name\": \"Volleyball\"\n  }\n]"
    );
}

#[test]
fn swagger_examples_become_responses() {
    let environment = import(include_str!("data/openapi/swagger.json"));
    let responses = &route(&environment, "with-one-example").responses;

    assert_eq!(responses.len(), 2);
    assert_eq!(responses[1].label, "Sports");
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
