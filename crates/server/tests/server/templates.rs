//! Templates in bodies and headers.
//!
//! `template_cases.json` holds the Templates of Mockoon's helper tests, with more for how requests
//! are read, and what Mockoon 9.12.0 answers for each. The tests of Mockoon are MIT licensed, see
//! `THIRD_PARTY_NOTICES.md`.

use mockaw_server::{Event, Options};
use serde_json::{Value, json};

use crate::support::{Reply, Server, environment, route, send, start, start_with, uuid};

/// A server whose one Route, at `/t/:name`, answers every method with `body`.
async fn serving(body: &str) -> Server {
    start(&[route("all", "t/:name", body)], json!({})).await
}

async fn render(body: &str) -> String {
    serving(body).await.get("/t/a").await.text().to_owned()
}

/// Sends `body` with a Content-Type to a Route that answers with `template`.
async fn render_with(template: &str, content_type: &str, body: &str) -> String {
    let server = serving(template).await;
    let request = format!(
        "POST /t/a HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(server.address(), &request).await.text().to_owned()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn errors(server: &Server) -> Vec<String> {
    let events = server.events.lock().expect("lock").clone();
    events
        .into_iter()
        .filter_map(|event| match event {
            Event::Error { message, .. } => Some(message),
            _ => None,
        })
        .collect()
}

#[expect(clippy::expect_used, reason = "a test fails")]
async fn answer_of(case: &Value) -> (Reply, u16) {
    let text = |name: &str| case[name].as_str();
    let params: Vec<String> = case["params"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| Some(format!("/:{}", name.as_str()?)))
        .collect();
    let endpoint = format!("c{}", params.concat());
    let body = text("t").expect("a Template");
    let data: Vec<Value> = case["buckets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|bucket| {
            let mut bucket = bucket.clone();
            bucket["uuid"] = uuid(&bucket.to_string()).into();
            bucket
        })
        .collect();
    let changes = json!({ "data": data, "endpointPrefix": text("prefix").unwrap_or("") });
    let server = start(&[route("all", &endpoint, body)], changes).await;
    let port = server.address().port();
    let mut request = format!(
        "{} {} HTTP/1.1\r\n",
        text("method").unwrap_or("GET"),
        text("path").unwrap_or("/c")
    );
    // In Node's order, which the `headers` Helper shows.
    let headers = case["headers"].as_object().cloned().unwrap_or_default();
    let mut add = |name: &str, value: &str| {
        request = format!("{request}{name}: {value}\r\n");
    };
    for (name, value) in &headers {
        add(name, value.as_str().expect("a header value"));
    }
    let sent = text("body").unwrap_or("");
    if case.get("body").is_some() {
        add("Content-Length", &sent.len().to_string());
    }
    if !headers.keys().any(|name| name.eq_ignore_ascii_case("host")) {
        add("Host", &format!("127.0.0.1:{port}"));
    }
    request.push_str("Connection: close\r\n\r\n");
    request.push_str(sent);
    (send(server.address(), &request).await, port)
}

#[tokio::test]
async fn templates_render_as_in_mockoon() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("template_cases.json")).expect("cases");
    let mut wrong = Vec::new();
    for case in &cases {
        let (reply, port) = answer_of(case).await;
        // `repeat` ends its lines as the system does.
        let got = reply
            .text()
            .replace("\r\n", "\n")
            .replace(&format!(":{port}"), ":PORT");
        let right = match case["e"].as_str() {
            Some(expected) => got == expected,
            // Mockoon's parser words its errors differently.
            None => got.starts_with("Error while serving the content: "),
        };
        let status = case["status"].as_u64().unwrap_or(200);
        if !right || u64::from(reply.status) != status {
            wrong.push(format!(
                "{} -> {} {got:?}, not {status} {}",
                case["t"], reply.status, case["e"]
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[tokio::test]
async fn header_templates_read_the_request_and_say_when_they_fail() {
    let mut route = route("get", "h/:id", "");
    route["responses"][0]["headers"] = json!([
        { "key": "X-Id", "value": "{{urlParam 'id'}}" },
        { "key": "Content-Type", "value": "{{concat 'text/' 'csv'}}" },
        { "key": "X-Bad", "value": "{{#if}}" },
        { "key": "X-Empty", "value": "{{queryParam 'none'}}" },
    ]);
    let environment_headers = json!({ "headers": [
        { "key": "X-Method", "value": "{{method}}" },
        // There are no parameters before a Route is found.
        { "key": "X-Early", "value": "[{{urlParam 'id'}}]" },
    ] });
    let server = start(&[route], environment_headers).await;
    let reply = server.get("/h/7").await;
    assert_eq!(reply.header("x-id"), Some("7"));
    assert_eq!(reply.header("x-method"), Some("GET"));
    assert_eq!(reply.header("x-early"), Some("[]"));
    assert_eq!(
        reply.header("content-type"),
        Some("text/csv; charset=utf-8")
    );
    assert_eq!(
        reply.header("x-bad"),
        Some("-- Header parsing error, see logs for more details --")
    );
    assert_eq!(reply.header("x-empty"), Some(""));
    let missing = server.get("/none").await;
    assert_eq!(
        (missing.status, missing.header("x-method")),
        (404, Some("GET"))
    );
    assert!(errors(&server)[0].starts_with("Header parsing error: "));
}

#[tokio::test]
async fn a_failing_template_is_answered_and_the_server_goes_on() {
    let mut failing = route("get", "bad", "{{#each}}");
    failing["responses"][0]["statusCode"] = 201.into();
    let server = start(&[failing, route("get", "good", "{{method}}")], json!({})).await;
    let reply = server.get("/bad").await;
    assert_eq!(reply.status, 201);
    assert_eq!(
        reply.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert!(
        reply
            .text()
            .starts_with("Error while serving the content: Parse error on line 1")
    );
    assert_eq!(errors(&server), [reply.text()]);
    assert_eq!(server.get("/good").await.text(), "GET");
}

#[tokio::test]
async fn templating_can_be_turned_off_for_a_response() {
    let mut route = route("get", "raw", "{{method}}");
    route["responses"][0]["disableTemplating"] = true.into();
    let server = start(&[route], json!({})).await;
    assert_eq!(server.get("/raw").await.text(), "{{method}}");
}

#[tokio::test]
async fn the_status_helper_sets_the_status() {
    let server = serving("{{status 404}}gone").await;
    let reply = server.get("/t/a").await;
    assert_eq!((reply.status, reply.text()), (404, "gone"));
}

#[tokio::test]
async fn no_template_takes_the_server_down() {
    let nested = format!("{}{}", "{{#if 1}}".repeat(10_000), "{{/if}}".repeat(10_000));
    let parentheses = format!(
        "{{{{add {}1{}}}}}",
        "(add ".repeat(10_000),
        ")".repeat(10_000)
    );
    let deep_value = "{{setVar 'a' (array 1)}}{{#repeat 1000}}{{setVar 'a' (array @a)}}{{/repeat}}";
    let doubling = "{{setVar 'a' 'xxxxxxxxxxxxxxxx'}}{{#repeat 40}}{{setVar 'a' (concat @a @a)}}\
                    {{/repeat}}";
    for template in [
        "{{#repeat 1000000000}}x{{/repeat}}",
        "{{#repeat 10000}}{{#repeat 10000}}{{/repeat}}{{/repeat}}",
        "{{len (split (padStart 'x' 1000000000 'y') '')}}",
        "{{#repeat 100}}{{padEnd 'x' 10000000 'y'}}{{/repeat}}",
        &nested,
        &parentheses,
        deep_value,
        doubling,
    ] {
        let server = serving(template).await;
        let reply = server.get("/t/a").await;
        let start: String = reply.text().chars().take(200).collect();
        assert!(
            start.starts_with("Error while serving the content: "),
            "{start}"
        );
        assert_eq!(server.get("/t/a").await.status, 200);
    }
}

#[tokio::test]
async fn only_environment_variables_with_the_prefix_are_read() {
    // Cargo sets `CARGO_PKG_NAME` for the tests it runs.
    let template = "{{getEnvVar 'CARGO_PKG_NAME' 'no'}} {{getEnvVar 'NAME' 'no'}}";
    let routes = [route("get", "env", template)];
    let options = Options {
        env_vars_prefix: "CARGO_PKG_".to_owned(),
        ..Options::default()
    };
    let server = start_with(environment(&routes, json!({})), options).await;
    assert_eq!(
        server.get("/env").await.text(),
        "mockaw-server mockaw-server"
    );
    // The default prefix is Mockoon's, `MOCKOON_`.
    let server = start(&routes, json!({})).await;
    assert_eq!(server.get("/env").await.text(), "no no");
}

#[tokio::test]
async fn base_url_is_the_public_one_when_given() {
    let routes = [route("get", "url", "{{baseUrl}}")];
    let options = Options {
        public_base_url: Some("https://example.com/x".to_owned()),
        ..Options::default()
    };
    let environment = environment(&routes, json!({ "endpointPrefix": "api" }));
    let server = start_with(environment, options).await;
    assert_eq!(
        server.get("/api/url").await.text(),
        "https://example.com/x/api"
    );
}

#[tokio::test]
async fn wildcards_and_cookies_are_read_from_the_request() {
    let template = "{{stringify (urlParams)}} {{cookie 'a'}}";
    let server = start(&[route("get", "w/*", template)], json!({})).await;
    let request = "GET /w/x%20y/z HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
                   Cookie: a=1%202\r\n\r\n";
    assert_eq!(
        send(server.address(), request).await.text(),
        "{\n  &quot;wildcard0&quot;: &quot;x y/z&quot;\n} 1 2"
    );
}

#[tokio::test]
async fn bodies_are_read_by_their_content_type() {
    let form = "application/x-www-form-urlencoded";
    assert_eq!(render_with("{{body 'a.b'}}", form, "a[b]=c+d").await, "c d");
    let xml = "<r id=\"1\"><a>x &amp; y</a></r>";
    let template = "{{body 'r._attributes.id'}} {{{body 'r.a._text'}}}";
    assert_eq!(render_with(template, "text/xml", xml).await, "1 x & y");
    let multipart = "--x\r\nContent-Disposition: form-data; name=\"n\"\r\n\r\nv\r\n--x\r\n\
                     Content-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\r\n\r\nabc\r\n\
                     --x--\r\n";
    let content_type = "multipart/form-data; boundary=x";
    let template = "{{body 'n'}} {{body 'f.filename'}} {{body 'f.size'}}";
    assert_eq!(
        render_with(template, content_type, multipart).await,
        "v a.txt 3"
    );
}

#[tokio::test]
async fn fields_that_take_turns_nest_five_times_and_then_get_numbers() {
    let template = "[{{{stringify (queryParams)}}},{{{stringify (bodyRaw)}}}]";
    let server = serving(template).await;
    let nested = json!({ "k": "1" });
    let nested = json!({ "0": nested, "1": "2", "k": "3" });
    let nested = json!({ "0": nested, "1": "4", "k": "5" });
    let nested = json!({ "0": nested, "1": "6", "k": "7" });
    let nested = json!({ "0": nested, "1": "8", "k": "9" });
    let below = json!({ "0": nested, "1": "10", "k": "11" });
    let at = json!({ "0": nested, "1": "10", "k": "11", "3": "12" });
    for (pairs, expected) in [(11, below), (12, at)] {
        let fields: Vec<String> = (1..=pairs)
            .map(|i| format!("{}={i}", if i % 2 == 1 { "a[k]" } else { "a" }))
            .collect();
        let fields = fields.join("&");
        let request = format!(
            "POST /t/a?{fields} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{fields}",
            fields.len()
        );
        let reply = send(server.address(), &request).await;
        let seen: Value = serde_json::from_str(reply.text()).expect("JSON");
        let expected = json!({ "a": expected });
        assert_eq!(seen, json!([expected, expected]), "{pairs} pairs");
    }
}

#[tokio::test]
async fn multipart_fields_that_take_turns_do_not_nest_without_end() {
    let field =
        |name| format!("--x\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\nv\r\n");
    let turn = field("a[k]") + &field("a");
    let body = field("n") + &turn.repeat(50_000) + "--x--\r\n";
    let content_type = "multipart/form-data; boundary=x";
    assert_eq!(render_with("{{body 'n'}}", content_type, &body).await, "v");
}

#[tokio::test]
async fn a_body_that_cannot_be_read_is_reported_and_the_request_answered() {
    let server = serving("[{{body 'a'}}]").await;
    let request = "POST /t/a HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\
                   Content-Type: application/json\r\nContent-Length: 1\r\n\r\n{";
    assert_eq!(send(server.address(), request).await.text(), "[]");
    let start = "Error while trying to parse request body with compatible Content-Type";
    assert!(errors(&server)[0].starts_with(start));
}

#[tokio::test]
async fn random_helpers_stay_within_what_they_are_asked() {
    for _ in 0..20 {
        let text = render(
            "{{int 1 3}} {{oneOf (array 'a' 'b')}} {{uuid}} {{objectId}} {{hexColor}} \
             {{len (someOf (array 1 2 3) 2 2)}} {{#repeat 2 4 comma=false}}.{{/repeat}}",
        )
        .await;
        let parts: Vec<&str> = text.split(' ').collect();
        assert!(["1", "2", "3"].contains(&parts[0]), "{text}");
        assert!(["a", "b"].contains(&parts[1]), "{text}");
        assert_eq!((parts[2].len(), &parts[2][14..15]), (36, "4"), "{text}");
        assert_eq!(
            (parts[3].len(), parts[4].len(), parts[5]),
            (24, 7, "2"),
            "{text}"
        );
        assert!((2..=4).contains(&parts[6].len()), "{text}");
    }
}

#[tokio::test]
async fn the_last_day_of_year_9999_is_a_date() {
    let template = "{{dateFormat '9999-12-31T23:59:59' 'yyyy-MM-dd HH:mm:ss'}}";
    assert_eq!(render(template).await, "9999-12-31 23:59:59");
}

#[tokio::test]
async fn helpers_of_the_clock_keep_to_their_bounds() {
    let same = "'2024-01-01T10:00:00' '2024-01-01T10:00:00'";
    let template = format!(
        "{{{{date {same} 'yyyy-MM-dd HH:mm'}}}}|{{{{time '10:00' '10:00' 'HH:mm'}}}}|\
         {{{{float 2 2}}}}|{{{{now 'yyyy'}}}}"
    );
    let text = render(&template).await;

    let (fixed, year) = text.rsplit_once('|').unwrap_or_default();
    assert_eq!(fixed, "2024-01-01 10:00|10:00|2");
    assert!(
        year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()),
        "{text}"
    );
}

#[tokio::test]
async fn random_helpers_keep_their_shape() {
    let text = render("{{boolean}} {{lat}} {{long}} {{ipv4}} {{ipv6}} {{guid}}").await;
    let parts: Vec<&str> = text.split(' ').collect();
    let [boolean, lat, long, ipv4, ipv6, guid] = parts[..] else {
        panic!("{text}");
    };

    assert!(["true", "false"].contains(&boolean), "{text}");
    for (number, bound) in [(lat, 90.0), (long, 180.0)] {
        let number: f64 = number.parse().expect("a number");
        assert!((-bound..=bound).contains(&number), "{text}");
    }
    assert!(ipv4.parse::<std::net::Ipv4Addr>().is_ok(), "{text}");
    assert!(ipv6.parse::<std::net::Ipv6Addr>().is_ok(), "{text}");
    assert_eq!(
        guid.split('-').map(str::len).collect::<Vec<_>>(),
        [8, 4, 4, 4, 12]
    );
}
