//! The fake data Helpers.
//!
//! `faker_reference.json` holds what faker.js 9.9.0 gives for each of its method names: the kind,
//! and bounds on the shape. `scripts/gen-faker-data.mjs` writes it. Some Templates are those of
//! Mockoon's tests of the `faker` Helper, which are MIT licensed, see `THIRD_PARTY_NOTICES.md`.

use std::time::SystemTime;

use mockaw_server::Options;
use serde_json::{Value, json};

use crate::support::{Server, environment, route, start_with};

const REFERENCE: &str = include_str!("faker_reference.json");
/// How often each name is called.
const SAMPLES: usize = 100;

/// A server with a Route `/n` for the n-th body.
async fn serving(bodies: &[String], options: Options) -> Server {
    let routes: Vec<Value> = bodies
        .iter()
        .enumerate()
        .map(|(index, body)| route("get", &index.to_string(), body))
        .collect();
    start_with(environment(&routes, json!({})), options).await
}

fn seeded(seed: u64) -> Options {
    Options {
        faker_seed: Some(seed),
        ..Options::default()
    }
}

async fn text(server: &Server, index: usize) -> String {
    server.get(&format!("/{index}")).await.text().to_owned()
}

async fn render(body: &str) -> String {
    let server = serving(&[body.to_owned()], seeded(1)).await;
    text(&server, 0).await
}

/// A run of upper case letters is `A`, of lower case ones `a` and of digits `9`.
fn skeleton(text: &str) -> String {
    let mut shape = String::new();
    for c in text.chars() {
        let class = match c {
            'A'..='Z' => 'A',
            'a'..='z' => 'a',
            '0'..='9' => '9',
            other => {
                shape.push(other);
                continue;
            }
        };
        if !shape.ends_with(class) {
            shape.push(class);
        }
    }
    shape
}

/// Days from 1970 to the date `text` starts with.
fn day_of(text: &str) -> Option<i64> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let year = year - i64::from(month <= 2);
    let month = (month + 9) % 12;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 1;
    Some(days - 719_468)
}

#[expect(clippy::expect_used, reason = "a test fails")]
fn today() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    i64::try_from(since.expect("after 1970").as_secs() / 86_400).expect("a day")
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(text) if day_of(text).is_some() && text.ends_with('Z') => "date",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[expect(clippy::expect_used, reason = "a test fails")]
fn bounds(expected: &Value, name: &str) -> (f64, f64) {
    let bound = |index: usize| expected[name][index].as_f64().expect("a bound");
    (bound(0), bound(1))
}

fn check_text(expected: &Value, text: &str) -> bool {
    let (shortest, longest) = bounds(expected, "length");
    // Random calls of faker.js do not reach the shortest and longest of what is put together.
    let slack = (longest - shortest) / 4.0;
    #[expect(clippy::cast_precision_loss, reason = "a short text")]
    let length = text.chars().count() as f64;
    let chars = expected["chars"].as_str().unwrap_or_default();
    let shaped = expected["shapes"]
        .as_array()
        .is_none_or(|shapes| shapes.iter().any(|shape| *shape == skeleton(text)));
    (shortest - slack..=longest + slack).contains(&length)
        && text.chars().all(|c| chars.contains(c))
        && shaped
}

fn check(expected: &Value, value: &Value) -> bool {
    let wanted = expected["kind"].as_str().unwrap_or_default();
    if kind(value) != wanted && !(wanted == "string" && value.is_string()) {
        return false;
    }
    match value {
        Value::String(text) if wanted == "date" => {
            expected["days"].is_null() || {
                let (first, last) = bounds(expected, "days");
                #[expect(clippy::cast_precision_loss, reason = "a few thousand days")]
                let days = day_of(text).map(|day| (day - today()) as f64);
                days.is_some_and(|days| (first - 2.0..=last + 2.0).contains(&days))
            }
        }
        Value::String(text) => check_text(expected, text),
        Value::Number(number) => {
            let (low, high) = bounds(expected, "range");
            let slack = (high - low) * 0.05 + 1e-9;
            let number = number.as_f64().unwrap_or(f64::NAN);
            (low - slack..=high + slack).contains(&number)
                && (expected["integer"] == false || number.fract() == 0.0)
        }
        Value::Array(items) => {
            let (shortest, longest) = bounds(expected, "length");
            #[expect(clippy::cast_precision_loss, reason = "a short array")]
            let length = items.len() as f64;
            (shortest..=longest).contains(&length)
                && items.iter().all(|item| kind(item) == expected["items"])
        }
        Value::Object(object) => {
            let keys: Vec<&String> = object.keys().collect();
            expected["keys"] == json!(keys)
        }
        _ => true,
    }
}

#[tokio::test]
async fn every_name_of_faker_js_gives_a_value_of_its_kind_and_shape() {
    let names: Vec<Value> = serde_json::from_str(REFERENCE).expect("the reference");
    assert_eq!(names.len(), 265);
    let bodies: Vec<String> = names
        .iter()
        .map(|expected| {
            let name = expected["name"].as_str().unwrap_or_default();
            let args = expected["args"].as_str().unwrap_or_default();
            format!(
                "[{{{{#repeat {SAMPLES}}}}}{{{{{{stringify (object v=(faker '{name}' {args}))}}}}}}{{{{/repeat}}}}]"
            )
        })
        .collect();
    let server = serving(&bodies, seeded(1)).await;
    let mut wrong = Vec::new();
    for (index, expected) in names.iter().enumerate() {
        let body = text(&server, index).await;
        let Ok(samples) = serde_json::from_str::<Vec<Value>>(&body) else {
            wrong.push(format!("{}: {body:.200}", expected["name"]));
            continue;
        };
        assert_eq!(samples.len(), SAMPLES, "{}", expected["name"]);
        if let Some(sample) = samples.iter().find(|sample| !check(expected, &sample["v"])) {
            wrong.push(format!(
                "{}: {:.200}",
                expected["name"],
                sample["v"].to_string()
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

/// Random values of every sort that do not depend on the date or the time zone.
const SEEDED: &str = "{{faker 'person.fullName'}}|{{faker 'internet.email'}}|{{firstName}}|\
    {{int 1 1000}}|{{float}}|{{boolean}}|{{uuid}}|{{ipv6}}|{{oneOf (array 'a' 'b' 'c' 'd' 'e')}}|\
    {{faker 'location.nearbyGPSCoordinate' (object origin=(array 10 20))}}|\
    {{faker 'finance.iban'}}|{{faker 'helpers.fromRegExp' '[a-z]{8}'}}";

#[tokio::test]
async fn a_seed_gives_the_same_values_after_every_start() {
    let bodies = [SEEDED.to_owned()];
    let mut runs = Vec::new();
    for seed in [1234, 1234, 99] {
        let server = serving(&bodies, seeded(seed)).await;
        runs.push([text(&server, 0).await, text(&server, 0).await]);
    }
    assert_eq!(runs[0], runs[1]);
    assert_ne!(runs[0][0], runs[0][1]);
    assert_ne!(runs[0], runs[2]);
    // The same on every platform, and in every release until the generator or the lists change.
    assert_eq!(
        runs[0][0],
        "Saul Johnston|Ignacio.OHara81@gmail.com|Kathleen|689|0.3254773019|true|\
         c40ad58a-8af9-45ea-b65a-80411b8046f8|9f51:aaa3:cfa5:b67f:5484:aaa1:417f:16f0|c|\
         9.99423944,20.02876545|ES8933690957629466333664|sgmvbwoq"
    );
    // Without a seed, each start differs.
    let mut unseeded = Vec::new();
    for _ in 0..2 {
        let server = serving(&bodies, Options::default()).await;
        unseeded.push(text(&server, 0).await);
    }
    assert_ne!(unseeded[0], unseeded[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_at_the_same_time_get_the_values_of_requests_one_after_another() {
    let bodies = ["{{faker 'string.uuid'}} {{int}} {{faker 'person.firstName'}}".to_owned()];
    let server = serving(&bodies, seeded(5)).await;
    let mut one_by_one = Vec::new();
    for _ in 0..24 {
        one_by_one.push(text(&server, 0).await);
    }
    let server = std::sync::Arc::new(serving(&bodies, seeded(5)).await);
    let mut requests = tokio::task::JoinSet::new();
    for _ in 0..24 {
        let server = std::sync::Arc::clone(&server);
        requests.spawn(async move { text(&server, 0).await });
    }
    let mut at_once = requests.join_all().await;
    at_once.sort();
    one_by_one.sort();
    assert_eq!(at_once, one_by_one);
}

#[tokio::test]
async fn a_method_that_does_not_exist_is_an_error_in_mockoons_words() {
    let examples = r#"(valid: "location.zipCode", "date.past", etc) line 1"#;
    for (template, problem) in [
        ("{{faker}}", "Faker method name is missing"),
        ("{{faker 'random'}}", "random is not a valid Faker method"),
        ("{{faker 'random.'}}", "random. is not a valid Faker method"),
        (
            "{{faker 'donotexists.donotexists'}}",
            "donotexists.donotexists is not a valid Faker method",
        ),
        // Lists of ours are not methods.
        (
            "{{faker 'location.state_abbr'}}",
            "location.state_abbr is not a valid Faker method",
        ),
        ("{{faker 1}}", "Faker method name must be a string"),
    ] {
        assert_eq!(
            render(template).await,
            format!("Error while serving the content: {problem} {examples}")
        );
    }
    assert_eq!(
        render("{{faker 'string.alpha' '{nonsense}'}}").await,
        "Error while serving the content: Error in parsing object argument {nonsense} line 1"
    );
}

#[tokio::test]
async fn arguments_reach_the_method() {
    let parts = [
        "{{faker 'number.int' min=10 max=12}}",
        "{{faker 'string.alphanumeric' 1}}",
        r#"{{faker 'string.alpha' '{ length: 5, casing: "upper", exclude: ["A"] }'}}"#,
        "{{len (faker 'location.nearbyGPSCoordinate')}}",
        "{{#repeat (faker 'number.int' min=2 max=2) comma=false}}x{{/repeat}}",
        "{{setVar 'nb' (faker 'number.int' min=5 max=5)}}{{@nb}}",
        "{{#if (faker 'datatype.boolean' 1)}}on{{else}}off{{/if}}",
        "{{dateFormat (faker 'date.between' from='2022-01-10T12:00:00Z' to='2022-01-10T12:00:00Z') 'yyyy-MM-dd'}}",
        "{{{stringify (faker 'date.between' from='2022-01-10T12:00:00Z' to='2022-01-10T12:00:00Z')}}}",
        "{{faker 'person.firstName' 'female'}}",
        "{{faker 'helpers.arrayElement' (array 'z')}}",
        "{{faker 'location.zipCode' '##-###'}}",
        // A `FakerError` gives nothing.
        "[{{faker 'number.int' min=2 max=1}}{{faker 'date.past' years=-1}}]",
    ];
    let text = render(&parts.join("\n")).await;
    let lines: Vec<&str> = text.lines().collect();
    assert!(["10", "11", "12"].contains(&lines[0]), "{text}");
    assert_eq!(lines[1].len(), 1, "{text}");
    assert!(
        lines[2].len() == 5 && lines[2].chars().all(|c| ('B'..='Z').contains(&c)),
        "{text}"
    );
    assert_eq!(
        &lines[3..9],
        [
            "2",
            "xx",
            "5",
            "on",
            "2022-01-10",
            "\"2022-01-10T12:00:00.000Z\""
        ],
        "{text}"
    );
    assert!(!lines[9].is_empty(), "{text}");
    assert_eq!(lines[10], "z", "{text}");
    assert_eq!(skeleton(lines[11]), "9-9", "{text}");
    assert_eq!(lines[12], "[]", "{text}");
}

#[tokio::test]
async fn the_shortcut_helpers_give_fake_data() {
    let names = [
        "city",
        "color",
        "company",
        "country",
        "countryCode",
        "domain",
        "email",
        "firstName",
        "lastName",
        "lorem",
        "phone",
        "postcode",
        "street",
        "title",
        "tld",
        "zipcode",
    ];
    for name in names {
        let text = render(&format!("{{{{{name}}}}}")).await;
        assert!(
            !text.is_empty() && !text.starts_with("Error"),
            "{name}: {text}"
        );
    }
    let text = render("{{lorem 4}}|{{title 'male'}}").await;
    let (sentence, title) = text.split_once('|').unwrap_or_default();
    assert_eq!(sentence.split(' ').count(), 4, "{text}");
    assert!(["Dr.", "Mr."].contains(&title), "{text}");
}

#[tokio::test]
async fn data_buckets_use_fake_data_and_repeat_with_the_seed() {
    let data = json!({ "data": [{
        "uuid": crate::support::uuid("bucket"), "id": "abcd", "name": "people",
        "value": "[{{#repeat 3}}\"{{faker 'person.firstName'}}\"{{/repeat}}]",
    }] });
    let routes = [route("get", "people", "{{{data 'people'}}}")];
    let mut answers = Vec::new();
    for _ in 0..2 {
        let environment = environment(&routes, data.clone());
        let server = start_with(environment, seeded(3)).await;
        answers.push(server.get("/people").await.text().to_owned());
    }
    assert_eq!(answers[0], answers[1]);
    let people: Vec<String> = serde_json::from_str(&answers[0]).expect("JSON");
    assert_eq!(people.len(), 3, "{}", answers[0]);
}

#[tokio::test]
async fn asking_for_too_much_is_an_error_and_the_server_goes_on() {
    for template in [
        "{{faker 'lorem.words' 1000000000}}",
        "{{faker 'string.alpha' 1000000000}}",
        "{{faker 'date.betweens' from=0 to=1 count=1000000000}}",
        "{{faker 'lorem.paragraphs' 1000000}}",
        "{{faker 'helpers.fromRegExp' 'a{999999999}'}}",
    ] {
        let server = serving(&[template.to_owned()], Options::default()).await;
        let answer = text(&server, 0).await;
        assert!(
            answer.starts_with("Error while serving the content: "),
            "{template}: {answer:.100}"
        );
    }
}

#[tokio::test]
async fn another_locale_gives_english_and_is_reported_once() {
    let options = Options {
        faker_locale: "de".to_owned(),
        ..Options::default()
    };
    let server = serving(&["{{faker 'location.continent'}}".to_owned()], options).await;
    let continents = [
        "Africa",
        "Antarctica",
        "Asia",
        "Australia",
        "Europe",
        "North America",
        "South America",
    ];
    for _ in 0..2 {
        assert!(continents.contains(&text(&server, 0).await.as_str()));
    }
    let events = format!("{:?}", server.events.lock());
    let warning = "Faker locale `de` is not available, so fake data is in English";
    assert_eq!(events.matches(warning).count(), 1, "{events}");
}

/// Every option a method reads.
const OPTIONS: &str = "abbreviated addLeadingZeros aircraftType allowLeadingZeros allowNumerics \
    allowSpecialCharacters allowVisuallySimilarCharacters appendSlash autoFormat blur casing \
    category cidrBlock color count countryCode dec ellipsis eol exclude extensionCount firstName \
    format formatted fractionDigits from grayscale header includeAlpha includeBranchCode \
    includeNonStandard includeYear interfaceSchema interfaceType isMetric issuer lastName length \
    max memorable merge min multipleOf network origin parens pattern payload precision prefix \
    probability protocol provider radius refDate separator sex size space state strategy style \
    symbol text to type types useFullAddress variant";

/// A request can reach a method's arguments, so none may stop the server.
#[tokio::test]
#[expect(clippy::expect_used, reason = "a test fails")]
async fn no_argument_makes_a_method_fail_the_server() {
    let values = [
        "-1",
        "0",
        "1000000000000",
        "'Infinity'",
        "'NaN'",
        "''",
        "'é😀'",
        "(array)",
        "(object)",
        "(array -1 'é')",
        "(object min=1000000000000 max=-1)",
    ];
    let mut arguments: Vec<String> = Vec::new();
    for value in values {
        arguments.push([value; 3].join(" "));
        let options = OPTIONS.split_whitespace();
        let options: Vec<String> = options.map(|key| format!("{key}={value}")).collect();
        arguments.push(options.join(" "));
    }
    let bodies: Vec<String> = arguments
        .iter()
        .map(|arguments| format!("{{{{faker (queryParam 'n') {arguments}}}}}"))
        .collect();
    let server = serving(&bodies, seeded(1)).await;
    let names: Vec<Value> = serde_json::from_str(REFERENCE).expect("the reference");
    for expected in &names {
        let name = expected["name"].as_str().unwrap_or_default();
        for index in 0..bodies.len() {
            let answer = server.get(&format!("/{index}?n={name}")).await;
            assert_eq!(answer.status, 200, "{name} {}", arguments[index]);
            // The method was reached.
            assert!(!answer.text().contains("Faker method"), "{}", answer.text());
        }
    }
}
