//! Which Route answers a request.
//!
//! The expected matches were recorded from Mockoon 9.12.0 (MIT licence, see
//! `THIRD_PARTY_NOTICES.md`).

use crate::support::{environment, route, start, start_with, uuid};
use mockaw_server::{Event, Options};
use serde_json::json;

/// Route paths, each with the request paths it matches and those it does not.
const PATTERNS: &[(&str, &[&str], &[&str])] = &[
    ("", &["/", "//"], &["/x"]),
    (
        "users/:id",
        &[
            "/users/1",
            "/users/1/",
            "/users/1//",
            "//users//1",
            "/USERS/1",
            "/users/a%20b",
            "/users/a%2Fb",
            "/users/1?x=%zz",
            "/users/.",
            "/users/..",
        ],
        &["/users", "/a/../users/1"],
    ),
    (
        "optional/:id?",
        &["/optional", "/optional/", "/optional/1"],
        &["/optional/1/2"],
    ),
    (
        "files/*",
        &["/files/a", "/files/a/b"],
        &["/files", "/files/"],
    ),
    ("deep/:path+", &["/deep/a/b"], &["/deep"]),
    ("zero/:path*", &["/zero", "/zero/a/b"], &["/zeroa"]),
    ("ab?cd", &["/acd", "/abcd"], &["/abbcd"]),
    ("ef+gh", &["/efgh", "/effgh"], &["/egh", "/efffgh"]),
    ("grp(xy)?z", &["/grpz", "/grpxyz"], &["/grpxz"]),
    // Parentheses are optional text, as in Mockoon 9.12.0, not a regular expression.
    ("alt/(a|b)", &["/alt/", "/alt/a|b"], &["/alt/a"]),
    (
        "file/:name.:ext?",
        &["/file/a", "/file/a.txt", "/file/a.b.txt"],
        &["/file/"],
    ),
    ("with space", &["/with%20space"], &["/with+space"]),
    ("Case/Path", &["/case/path", "/CASE/PATH"], &["/case"]),
    (
        "wild/*/end",
        &["/wild/a/end", "/wild/a/b/end"],
        &["/wild/end"],
    ),
    ("brace{/:x}", &["/brace", "/brace/1"], &["/brace/1/2"]),
    ("star/*splat", &["/star/a"], &["/star"]),
    ("dash/:a-:b", &["/dash/x-y", "/dash/x-y-z"], &["/dash/xy"]),
    ("trail/", &["/trail/", "/trail//"], &["/trail"]),
    ("two/:a/:a", &["/two/1/2"], &["/two/1"]),
    ("café", &[], &["/caf%C3%A9", "/cafe"]),
    ("mid/x:y", &["/mid/x1"], &["/mid/x"]),
    ("q/:\"a-b\"", &["/q/1"], &["/q/"]),
    (
        "dot/.well-known/*",
        &["/dot/.well-known/x"],
        &["/dot/xwell-known/x"],
    ),
    ("mixed/*-:x", &["/mixed/a-b-c"], &["/mixed/abc"]),
    ("esc/\\(x\\)", &["/esc/(x)"], &["/esc/x"]),
];

#[tokio::test]
async fn route_paths_match_as_in_mockoon() {
    for (endpoint, matching, other) in PATTERNS {
        let server = start(&[route("get", endpoint, "found")], json!({})).await;

        for path in *matching {
            assert_eq!(server.get(path).await.status, 200, "{endpoint} {path}");
        }
        for path in *other {
            assert_eq!(server.get(path).await.status, 404, "{endpoint} {path}");
        }
    }
}

#[tokio::test]
async fn the_endpoint_prefix_comes_before_every_route_path() {
    let routes = [route("get", "", "root"), route("get", "users/:id", "user")];
    let server = start(&routes, json!({ "endpointPrefix": "api/v1" })).await;

    assert_eq!(server.get("/api/v1/").await.text(), "root");
    assert_eq!(server.get("/API/V1/users/1").await.text(), "user");
    assert_eq!(server.get("/api/v1").await.status, 404);
    assert_eq!(server.get("/users/1").await.status, 404);

    let server = start(&routes, json!({ "endpointPrefix": "/api/" })).await;

    assert_eq!(server.get("/api/users/1").await.text(), "user");
}

#[tokio::test]
async fn the_first_route_in_folder_order_wins() {
    let routes = [
        route("get", "a/:id", "listed second"),
        route("get", "a/1", "listed first, in a folder"),
    ];
    let folders = json!([
        { "uuid": uuid("outer"), "name": "outer",
          "children": [{ "type": "folder", "uuid": uuid("inner") }] },
        { "uuid": uuid("inner"), "name": "inner", "children": [
            { "type": "route", "uuid": routes[1]["uuid"] },
        ] },
    ]);
    let children = json!([
        { "type": "folder", "uuid": uuid("outer") },
        { "type": "route", "uuid": routes[0]["uuid"] },
    ]);
    let changes = json!({ "folders": folders, "rootChildren": children });
    let mut environment = environment(&routes, changes);
    // Opening a file removes such a loop, but the caller may hand over any Environment.
    let back = environment.root_children[0].clone();
    environment.folders[1].children.push(back);
    let server = start_with(environment, Options::default()).await;

    assert_eq!(server.get("/a/1").await.text(), "listed first, in a folder");
    assert_eq!(server.get("/a/2").await.text(), "listed second");
}

#[tokio::test]
async fn a_route_answers_its_method_and_all_answers_every_method() {
    let routes = [
        route("post", "x", "posted"),
        route("all", "x", "any"),
        route("get", "only-get", "got"),
        route("propfind", "dav", "found"),
    ];
    let server = start(&routes, json!({})).await;

    assert_eq!(server.request("POST", "/x").await.text(), "posted");
    for method in ["GET", "PUT", "DELETE", "OPTIONS", "PROPFIND"] {
        assert_eq!(server.request(method, "/x").await.text(), "any", "{method}");
    }
    assert_eq!(server.request("PROPFIND", "/dav").await.text(), "found");
    // As in Mockoon, a GET Route does not answer HEAD.
    assert_eq!(server.request("HEAD", "/only-get").await.status, 404);
    let head = server.request("HEAD", "/x").await;
    assert_eq!(
        (head.status, head.header("content-length")),
        (200, Some("3"))
    );
    assert_eq!(head.body, b"");
}

#[tokio::test]
async fn disabled_routes_are_given_by_uuid_path_or_folder_name() {
    let routes = [
        route("get", "one", "one"),
        route("get", "two", "two"),
        route("get", "three", "three"),
    ];
    let folders = json!([{
        "uuid": uuid("f"), "name": "legacy api",
        "children": [{ "type": "route", "uuid": routes[2]["uuid"] }],
    }]);
    let children = json!([
        { "type": "route", "uuid": routes[0]["uuid"] },
        { "type": "route", "uuid": routes[1]["uuid"] },
        { "type": "folder", "uuid": uuid("f") },
    ]);
    let changes = json!({ "folders": folders, "rootChildren": children });
    let first = uuid("get one one");
    let cases: [(&[&str], [u16; 3]); 5] = [
        (&[], [200, 200, 200]),
        (&[&first], [404, 200, 200]),
        (&["tw"], [200, 404, 200]),
        (&["legacy"], [200, 200, 404]),
        (&["*"], [404, 404, 404]),
    ];
    for (disabled, expected) in cases {
        let options = Options {
            disabled_routes: disabled.iter().map(|&d| d.to_owned()).collect(),
            ..Options::default()
        };
        let server = start_with(environment(&routes, changes.clone()), options).await;

        for (path, status) in ["/one", "/two", "/three"].into_iter().zip(expected) {
            assert_eq!(server.get(path).await.status, status, "{disabled:?} {path}");
        }
    }
}

#[tokio::test]
async fn an_invalid_path_disables_only_that_route_and_is_reported() {
    let too_many = "{a}".repeat(9);
    let too_deep = format!("{}{}", "{".repeat(5000), "}".repeat(5000));
    let paths = [
        "bad/[x]",
        "regex/:id(\\d+)",
        "bad/:",
        "multi/:a:b",
        &too_many,
        &too_deep,
    ];
    let mut routes: Vec<_> = paths.iter().map(|path| route("all", path, "bad")).collect();
    routes.push(route("get", "good", "fine"));

    let server = start(&routes, json!({})).await;

    assert_eq!(server.get("/good").await.text(), "fine");
    assert_eq!(server.get("/bad/x").await.status, 404);
    let events = server.events.lock().expect("lock");
    let reported: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::Error {
                message,
                route: Some(route),
            } => {
                assert!(message.starts_with("Invalid route path: "), "{message}");
                Some(route.path.as_str())
            }
            _ => None,
        })
        .collect();
    let expected: Vec<String> = paths.iter().map(|path| format!("/{path}")).collect();
    assert_eq!(reported, expected);
}

#[tokio::test]
async fn badly_encoded_paths_get_mockoons_error() {
    let server = start(&[route("get", ":a", "found")], json!({})).await;

    for (path, segment) in [("/%zz", "%zz"), ("/users/%C3/%", "%C3")] {
        let reply = server.get(path).await;

        assert_eq!(reply.status, 500, "{path}");
        assert_eq!(reply.text(), format!("Failed to decode param '{segment}'"));
        assert_eq!(
            reply.header("content-type"),
            Some("text/plain; charset=utf-8")
        );
    }
}
