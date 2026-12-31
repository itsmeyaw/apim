//! Upgrading old Environment Files, one test per migration.
//!
//! Cases for migrations 9 to 33 are ported from Mockoon's `packages/commons/test/specs/
//! migrations.test.ts`, MIT license, see `THIRD_PARTY_NOTICES.md`.
//!
//! The schema repair that follows the migrations fills in the same defaults many of them add, but
//! it reports what it fills in. So "added by the migration" is checked as "not reported".

use mockaw_core::{Environment, Opened};
use serde_json::{Value, json};

struct Upgraded {
    opened: Opened,
    file: Value,
}

/// Opens `file` as last saved after migration `from`.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn upgrade(from: u32, mut file: Value) -> Upgraded {
    file["lastMigration"] = from.into();
    let opened = Environment::parse(&file.to_string()).expect("opens");
    let file = serde_json::to_value(&opened.environment).expect("serialises");
    assert_eq!(file["lastMigration"], 33);
    Upgraded { opened, file }
}

impl Upgraded {
    #[expect(clippy::panic, reason = "a test helper fails the test")]
    fn at(&self, pointer: &str) -> &Value {
        self.file
            .pointer(pointer)
            .unwrap_or_else(|| panic!("no {pointer} in {:#}", self.file))
    }

    /// The migration set this property, the repair had nothing to do.
    fn migrated(&self, pointer: &str, expected: &Value) {
        assert_eq!(self.at(pointer), expected, "{pointer}");
        let mut name = String::new();
        for part in pointer.split('/').skip(1) {
            match part.parse::<usize>() {
                Ok(index) => name = format!("{name}[{index}]"),
                Err(_) if name.is_empty() => part.clone_into(&mut name),
                Err(_) => name = format!("{name}.{part}"),
            }
        }
        let reported = format!("\"{name}\" ");
        assert!(
            !self.opened.repairs.iter().any(|r| r.starts_with(&reported)),
            "{name} was repaired: {:#?}",
            self.opened.repairs
        );
    }
}

fn route(route: &Value) -> Value {
    json!({ "routes": [route] })
}

fn response(response: &Value) -> Value {
    route(&json!({ "responses": [response] }))
}

const UUID: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn migration_1_adds_proxy_settings() {
    let upgraded = upgrade(0, json!({}));

    upgraded.migrated("/proxyMode", &json!(false));
    upgraded.migrated("/proxyHost", &json!(""));
    upgraded.migrated("/tlsOptions/enabled", &json!(false));
}

#[test]
fn migration_2_turns_cors_on_and_moves_the_content_type_into_the_headers() {
    let mut file = route(&json!({
        "contentType": "text/csv",
        "customHeaders": [{"uuid": UUID, "key": "X-A", "value": "a"}]
    }));
    file["cors"] = false.into();

    let upgraded = upgrade(1, file);

    upgraded.migrated("/cors", &json!(true));
    // As in Mockoon, the old header ids do not survive.
    upgraded.migrated(
        "/routes/0/responses/0/headers",
        &json!([{"key": "Content-Type", "value": "text/csv"}, {"key": "X-A", "value": "a"}]),
    );
    assert!(upgraded.at("/routes/0").get("contentType").is_none());
}

#[test]
fn migration_3_gives_routes_a_uuid() {
    let upgraded = upgrade(2, route(&json!({})));

    assert!(
        !upgraded
            .opened
            .repairs
            .iter()
            .any(|r| r.contains("\"routes[0].uuid\""))
    );
}

#[test]
fn migration_4_adds_headers_and_documentation() {
    let upgraded = upgrade(
        3,
        route(&json!({"customHeaders": [{"key": "a", "value": "b"}], "file": {"path": "f"}})),
    );

    upgraded.migrated("/headers", &json!([{"key": "", "value": ""}]));
    upgraded.migrated("/routes/0/documentation", &json!(""));
    upgraded.migrated(
        "/routes/0/responses/0/headers",
        &json!([{"key": "a", "value": "b"}]),
    );
    upgraded.migrated("/routes/0/responses/0/sendFileAsBody", &json!(false));
}

#[test]
fn migration_5_flattens_the_file_object() {
    let mut file =
        route(&json!({"file": {"path": "./a.json", "sendAsBody": true}, "duplicates": []}));
    file["duplicates"] = json!([]);

    let upgraded = upgrade(4, file);

    upgraded.migrated("/routes/0/responses/0/filePath", &json!("./a.json"));
    upgraded.migrated("/routes/0/responses/0/sendFileAsBody", &json!(true));
    assert!(upgraded.at("").get("duplicates").is_none());
    for key in ["file", "duplicates"] {
        assert!(upgraded.at("/routes/0").get(key).is_none(), "{key}");
    }
}

#[test]
fn migration_6_moves_the_response_out_of_the_route() {
    let upgraded = upgrade(
        5,
        route(&json!({
            "statusCode": "201",
            "latency": 5,
            "filePath": "",
            "sendFileAsBody": false,
            "headers": [{"key": "a", "value": "b"}],
            "body": "hello"
        })),
    );

    upgraded.migrated("/routes/0/responses/0/statusCode", &json!(201));
    upgraded.migrated("/routes/0/responses/0/latency", &json!(5));
    upgraded.migrated("/routes/0/responses/0/body", &json!("hello"));
    upgraded.migrated(
        "/routes/0/responses/0/headers",
        &json!([{"key": "a", "value": "b"}]),
    );
    for key in [
        "statusCode",
        "latency",
        "headers",
        "body",
        "filePath",
        "sendFileAsBody",
    ] {
        assert!(upgraded.at("/routes/0").get(key).is_none(), "{key}");
    }
}

#[test]
fn migration_7_renews_response_uuids() {
    let upgraded = upgrade(6, response(&json!({"uuid": UUID})));

    assert_ne!(upgraded.at("/routes/0/responses/0/uuid"), UUID);
}

#[test]
fn migration_8_enables_every_route() {
    let upgraded = upgrade(7, route(&json!({})));

    assert_eq!(upgraded.opened.disabled_routes.len(), 0);
}

#[test]
fn migration_9_adds_the_response_label() {
    upgrade(8, response(&json!({}))).migrated("/routes/0/responses/0/label", &json!(""));
}

#[test]
fn migration_10_adds_proxy_headers() {
    let upgraded = upgrade(9, json!({}));

    upgraded.migrated("/proxyReqHeaders", &json!([{"key": "", "value": ""}]));
    upgraded.migrated("/proxyResHeaders", &json!([{"key": "", "value": ""}]));
}

#[test]
fn migration_11_makes_the_status_code_a_number() {
    // `parseInt` reads the leading digits, which the schema alone would not accept.
    let upgraded = upgrade(10, response(&json!({"statusCode": "201 Created"})));

    upgraded.migrated("/routes/0/responses/0/statusCode", &json!(201));
    upgraded.migrated("/routes/0/responses/0/disableTemplating", &json!(false));
}

#[test]
fn migration_12_adds_the_rules_operator() {
    upgrade(11, response(&json!({}))).migrated("/routes/0/responses/0/rulesOperator", &json!("OR"));
}

#[test]
fn migrations_13_14_and_21_turn_two_flags_into_a_response_mode() {
    // 13 and 14 add the flags that 21 reads and removes.
    for (flags, mode) in [
        (json!({}), json!(null)),
        (
            json!({"randomResponse": false, "sequentialResponse": false}),
            json!(null),
        ),
        (json!({"randomResponse": true}), json!("RANDOM")),
        (json!({"sequentialResponse": true}), json!("SEQUENTIAL")),
    ] {
        let upgraded = upgrade(12, route(&flags));

        upgraded.migrated("/routes/0/responseMode", &mode);
        assert!(upgraded.at("/routes/0").get("randomResponse").is_none());
        assert!(upgraded.at("/routes/0").get("sequentialResponse").is_none());
    }
}

#[test]
fn migration_15_adds_proxy_remove_prefix() {
    upgrade(14, json!({})).migrated("/proxyRemovePrefix", &json!(false));
}

#[test]
fn migration_16_adds_the_hostname() {
    // 27 then turns the added "0.0.0.0" into "".
    upgrade(15, json!({})).migrated("/hostname", &json!(""));
}

#[test]
fn migration_17_adds_fallback_to_404() {
    upgrade(16, response(&json!({})))
        .migrated("/routes/0/responses/0/fallbackTo404", &json!(false));
}

#[test]
fn migration_18_replaces_is_regex_with_an_operator() {
    let rule =
        |is_regex| json!({"target": "body", "modifier": "m", "value": "v", "isRegex": is_regex});
    let upgraded = upgrade(17, response(&json!({"rules": [rule(false), rule(true)]})));

    upgraded.migrated("/routes/0/responses/0/rules/0/operator", &json!("equals"));
    upgraded.migrated("/routes/0/responses/0/rules/1/operator", &json!("regex"));
    assert!(
        upgraded
            .at("/routes/0/responses/0/rules/1")
            .get("isRegex")
            .is_none()
    );
}

#[test]
fn migration_19_replaces_https_with_tls_options() {
    let upgraded = upgrade(18, json!({"https": true}));

    upgraded.migrated(
        "/tlsOptions",
        &json!({"enabled": true, "type": "CERT", "pfxPath": "", "certPath": "", "keyPath": "",
            "caPath": "", "passphrase": ""}),
    );
    assert!(upgraded.at("").get("https").is_none());
}

#[test]
fn migration_20_marks_the_first_response_as_default() {
    let upgraded = upgrade(19, route(&json!({"responses": [{}, {}]})));

    upgraded.migrated("/routes/0/responses/0/default", &json!(true));
    upgraded.migrated("/routes/0/responses/1/default", &json!(false));
}

#[test]
fn migration_22_adds_invert_to_rules() {
    upgrade(21, response(&json!({"rules": [{"operator": "equals"}]})))
        .migrated("/routes/0/responses/0/rules/0/invert", &json!(false));
}

#[test]
fn migration_23_adds_data_buckets() {
    upgrade(22, json!({})).migrated("/data", &json!([]));
}

#[test]
fn migration_24_adds_the_body_type() {
    let upgraded = upgrade(
        23,
        route(&json!({"responses": [{"filePath": "./file"}, {"filePath": ""}]})),
    );

    upgraded.migrated("/routes/0/responses/0/bodyType", &json!("FILE"));
    upgraded.migrated("/routes/0/responses/1/bodyType", &json!("INLINE"));
    upgraded.migrated("/routes/0/responses/0/databucketID", &json!(""));
}

#[test]
fn migration_25_adds_folders_and_lists_the_routes() {
    let second = "22222222-2222-4222-8222-222222222222";
    let upgraded = upgrade(24, json!({"routes": [{"uuid": second}, {"uuid": UUID}]}));

    upgraded.migrated("/folders", &json!([]));
    upgraded.migrated(
        "/rootChildren",
        &json!([{"type": "route", "uuid": second}, {"type": "route", "uuid": UUID}]),
    );
}

#[test]
fn migration_26_adds_the_route_type() {
    upgrade(25, route(&json!({}))).migrated("/routes/0/type", &json!("http"));
}

#[test]
fn migration_27_empties_the_catch_all_hostname() {
    upgrade(26, json!({"hostname": "0.0.0.0"})).migrated("/hostname", &json!(""));
    upgrade(26, json!({"hostname": "127.0.0.1"})).migrated("/hostname", &json!("127.0.0.1"));
}

#[test]
fn migration_28_adds_the_crud_key() {
    let upgraded = upgrade(27, route(&json!({"responses": [{}, {"crudKey": "uuid"}]})));

    upgraded.migrated("/routes/0/responses/0/crudKey", &json!("id"));
    upgraded.migrated("/routes/0/responses/1/crudKey", &json!("uuid"));
}

#[test]
fn migration_29_renames_faker_methods_in_bodies_and_data_buckets() {
    let mut file = response(&json!({"body": concat!(
        "{\n  \"name\": \"{{{faker 'datatype.number'}}}\",\n  \"name\": \"{{{faker 'name.firstName'}}}\"\n",
        "    \"title\": \"{{{setVar 'x' (faker 'name.prefix' sex='male')}}}\"\n}"
    )}));
    file["data"] = json!([{"value": concat!(
        "{\n  \"name\": \"{{faker 'name.firstName'}}\"\n",
        "    \"image\": \"{{faker 'image.abstract' width=128 height=128}}\"\n}"
    )}]);

    let upgraded = upgrade(28, file);

    upgraded.migrated(
        "/routes/0/responses/0/body",
        &json!(concat!(
            "{\n  \"name\": \"{{{faker 'number.int' max=99999}}}\",\n  \"name\": \"{{{faker 'person.firstName'}}}\"\n",
            "    \"title\": \"{{{setVar 'x' (faker 'person.prefix' sex='male')}}}\"\n}"
        )),
    );
    upgraded.migrated(
        "/data/0/value",
        &json!(concat!(
            "{\n  \"name\": \"{{faker 'person.firstName'}}\"\n",
            "    \"image\": \"{{faker 'image.urlLoremFlickr' width=128 height=128 category=\"abstract\"}}\"\n}"
        )),
    );
}

#[test]
fn migration_30_starts_without_callbacks() {
    let upgraded = upgrade(29, response(&json!({"callbacks": [{"uuid": UUID}]})));

    upgraded.migrated("/callbacks", &json!([]));
    upgraded.migrated("/routes/0/responses/0/callbacks", &json!([]));
}

#[test]
fn migration_31_takes_route_toggling_out_of_the_file() {
    let off = "22222222-2222-4222-8222-222222222222";
    let upgraded = upgrade(
        30,
        json!({"routes": [{"uuid": UUID, "enabled": true}, {"uuid": off, "enabled": false}]}),
    );

    assert_eq!(upgraded.opened.disabled_routes, [off]);
    assert!(upgraded.at("/routes/0").get("enabled").is_none());
    assert!(upgraded.at("/routes/1").get("enabled").is_none());
}

#[test]
fn migration_32_takes_folder_collapsing_out_of_the_file() {
    let collapsed = "22222222-2222-4222-8222-222222222222";
    let upgraded = upgrade(
        31,
        json!({"folders": [{"uuid": UUID, "collapsed": false}, {"uuid": collapsed, "collapsed": true}]}),
    );

    assert_eq!(upgraded.opened.collapsed_folders, [collapsed]);
    assert!(upgraded.at("/folders/1").get("collapsed").is_none());
}

#[test]
fn migration_33_adds_websocket_settings() {
    let upgraded = upgrade(32, route(&json!({"streamingMode": "UNICAST"})));

    upgraded.migrated("/routes/0/streamingMode", &json!(null));
    upgraded.migrated("/routes/0/streamingInterval", &json!(0));
}
