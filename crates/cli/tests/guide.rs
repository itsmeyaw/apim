//! `mockaw skill` and `mockaw init`, run as programs: the guide must not say what the program does
//! not do.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(30);
const SKILL: &str = include_str!("../../../skills/mockaw/SKILL.md");
const RULES: &str = include_str!("../../../skills/mockaw/references/rules.md");
const TEMPLATES: &str = include_str!("../../../skills/mockaw/references/templates.md");
const DATA: &str = include_str!("../../../skills/mockaw/references/data.md");
const TOPICS: [(&str, &str); 6] = [
    (
        "format",
        include_str!("../../../skills/mockaw/references/format.md"),
    ),
    ("rules", RULES),
    ("templates", TEMPLATES),
    ("data", DATA),
    (
        "testing",
        include_str!("../../../skills/mockaw/references/testing.md"),
    ),
    (
        "openapi",
        include_str!("../../../skills/mockaw/references/openapi.md"),
    ),
];

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// A folder of its own for each test, also used as the home folder.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("guide-{name}"));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(&folder).expect("folder");
    folder
}

fn command(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mockaw"));
    command
        .args(args)
        .current_dir(folder)
        .env("HOME", folder)
        .env("USERPROFILE", folder);
    command
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn mockaw(folder: &Path, args: &[&str]) -> Run {
    let output = command(folder, args).output().expect("runs");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("utf-8"),
        stderr: String::from_utf8(output.stderr).expect("utf-8"),
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn write(folder: &Path, file: &str, content: &str) {
    std::fs::write(folder.join(file), content).expect("write");
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn parse(json: &str) -> Value {
    serde_json::from_str(json).expect(json)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn read(folder: &Path, file: &str) -> String {
    std::fs::read_to_string(folder.join(file)).expect("read")
}

/// The file `mockaw init` writes.
fn initial(folder: &Path) -> Value {
    let run = mockaw(folder, &["init", "initial.json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    parse(&read(folder, "initial.json"))
}

/// A running `mockaw start`, on a free port.
struct Server {
    child: Child,
    port: u16,
}

impl Server {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new(folder: &Path, file: &str) -> Self {
        let args = [
            "start",
            "--data",
            file,
            "--port",
            "0",
            "--hostname",
            "127.0.0.1",
            "--disable-log-to-file",
        ];
        let mut command = command(folder, &args);
        command.stdout(Stdio::piped()).stderr(Stdio::inherit());
        let mut child = command.spawn().expect("runs");
        let lines = BufReader::new(child.stdout.take().expect("piped"));
        let (send, started) = channel();
        // Reads on, so that the server never waits for a full pipe.
        thread::spawn(move || {
            let marker = "Server started on port ";
            for line in lines.lines().map_while(Result::ok) {
                if let Some((_, rest)) = line.split_once(marker) {
                    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                    let _sent = send.send(digits.parse().expect("a port"));
                }
            }
        });
        let port = started.recv_timeout(PATIENCE).expect("starts");
        Self { child, port }
    }

    /// The status and body of one request. A body is sent as JSON.
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn call(&self, method: &str, path: &str, body: &str, header: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connects");
        stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
        let header = if header.is_empty() {
            String::new()
        } else {
            format!("{header}\r\n")
        };
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             Content-Type: application/json\r\n{header}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .expect("sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("answered");
        let (head, body) = answer.split_once("\r\n\r\n").expect("head");
        let status = head
            .split(' ')
            .nth(1)
            .and_then(|status| status.parse().ok());
        (status.expect("status"), body.to_owned())
    }

    fn get(&self, path: &str) -> (u16, String) {
        self.call("GET", path, "", "")
    }

    fn post(&self, path: &str, body: &str) -> (u16, String) {
        self.call("POST", path, body, "")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// Writes `file`, which `validate --strict` must accept, and serves it.
fn serve(folder: &Path, file: &Value) -> Server {
    write(folder, "served.json", &file.to_string());
    let run = mockaw(folder, &["validate", "--strict", "--data", "served.json"]);
    assert_eq!(run.code, Some(0), "{}{file:#}", run.stdout);
    Server::new(folder, "served.json")
}

/// The fenced blocks of a text whose fence says `kind`.
fn blocks<'a>(text: &'a str, kind: &str) -> Vec<&'a str> {
    let fenced = text.split("\n```").skip(1).step_by(2);
    fenced
        .filter_map(|block| block.split_once('\n'))
        .filter(|(info, _)| info.trim() == kind)
        .map(|(_, content)| content)
        .collect()
}

fn texts() -> impl Iterator<Item = &'static str> {
    [SKILL].into_iter().chain(TOPICS.map(|(_, text)| text))
}

fn examples(kind: &str) -> Vec<Value> {
    texts()
        .flat_map(|text| blocks(text, kind))
        .map(parse)
        .collect()
}

#[test]
fn skill_prints_a_short_skill_file_that_names_every_topic() {
    let folder = folder("skill");

    let run = mockaw(&folder, &["skill"]);

    assert_eq!((run.stdout.as_str(), run.code), (SKILL, Some(0)));
    let front = SKILL
        .strip_prefix("---\nname: mockaw\ndescription: ")
        .and_then(|rest| rest.split_once("\n---\n"));
    let description = front.map_or("", |(description, _)| description);
    assert!(description.contains("Use when"), "{description}");
    assert!(description.len() <= 1024 && !description.contains('\n'));
    assert!(SKILL.lines().count() < 150, "{}", SKILL.lines().count());
    for (topic, _) in TOPICS.into_iter().chain([("schema", "")]) {
        let command = format!("`mockaw skill {topic}`");
        assert!(SKILL.contains(&command), "{command}");
    }
}

#[test]
fn each_topic_prints_its_file_and_an_unknown_one_lists_them() {
    let folder = folder("topics");
    for (topic, text) in TOPICS {
        let run = mockaw(&folder, &["skill", topic]);

        assert_eq!((run.stdout.as_str(), run.code), (text, Some(0)), "{topic}");
    }

    let run = mockaw(&folder, &["skill", "crud"]);

    assert_eq!(
        run.stderr,
        "Error: there is no topic `crud`; the topics are: format, rules, templates, data, \
         testing, openapi, schema\n"
    );
    assert_eq!((run.stdout.as_str(), run.code), ("", Some(2)));
}

#[test]
fn help_points_to_the_guide() {
    let run = mockaw(&folder("help"), &["--help"]);

    assert!(run.stdout.contains("`mockaw skill`"), "{}", run.stdout);
}

#[test]
fn every_flag_in_the_guide_exists() {
    let folder = folder("flags");
    let commands = [
        "start",
        "validate",
        "init",
        "skill",
        "import",
        "export",
        "mcp",
        "dockerize",
    ];
    let help: String = commands
        .map(|command| mockaw(&folder, &[command, "--help"]).stdout)
        .concat();
    let known: Vec<&str> = flags(&help).collect();

    for flag in texts().flat_map(flags) {
        assert!(known.contains(&flag), "{flag} is not a flag of mockaw");
    }
}

/// The long flags a text names.
fn flags(text: &str) -> impl Iterator<Item = &str> {
    let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
    words.filter(|word| {
        word.strip_prefix("--")
            .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_lowercase()))
    })
}

/// Every property and every allowed value of a schema.
fn words(schema: &Value, properties: &mut Vec<String>, values: &mut Vec<String>) {
    for (name, property) in schema["properties"].as_object().into_iter().flatten() {
        properties.push(name.clone());
        words(property, properties, values);
    }
    let allowed = schema["enum"].as_array().into_iter().flatten();
    values.extend(allowed.filter_map(Value::as_str).map(str::to_owned));
    if schema["items"].is_object() {
        words(&schema["items"], properties, values);
    }
}

#[test]
fn the_guide_names_every_property_and_allowed_value() {
    let run = mockaw(&folder("words"), &["skill", "schema"]);
    let schema = parse(&run.stdout);
    let (mut properties, mut values) = (Vec::new(), Vec::new());

    words(&schema, &mut properties, &mut values);

    assert_eq!(schema["$schema"], "http://json-schema.org/draft-07/schema#");
    assert!(properties.len() > 60 && values.len() > 40);
    let format = TOPICS[0].1;
    for name in &properties {
        assert!(format.contains(&format!("`{name}`")), "property {name}");
    }
    let guide = format!("{format}{RULES}");
    for value in values.iter().filter(|value| !value.is_empty()) {
        assert!(guide.contains(&format!("`{value}`")), "value {value}");
    }
    for list in ["target", "operator"] {
        let rule = &schema["properties"]["routes"]["items"]["properties"]["responses"]["items"]["properties"]
            ["rules"]["items"]["properties"][list]["enum"];
        for value in rule.as_array().into_iter().flatten() {
            let value = value.as_str().unwrap_or_default();
            assert!(RULES.contains(&format!("| `{value}` |")), "{list} {value}");
        }
    }
}

/// Whether the file fits the schema, as our draft-07 validator sees it, and whether `validate`
/// accepts it.
fn verdicts(folder: &Path, judge: &Server, file: &Value) -> (bool, bool) {
    write(folder, "judged.json", &file.to_string());
    let run = mockaw(folder, &["validate", "--data", "judged.json"]);
    let (status, _) = judge.post("/judge", &file.to_string());
    (status == 200, run.code == Some(0))
}

/// A server that answers 200 to a body that fits the schema and 400 to any other.
fn judge(folder: &Path) -> Server {
    let schema = mockaw(folder, &["skill", "schema"]).stdout;
    let mut file = initial(folder);
    file["data"][0] = json!({
        "uuid": "6b4dcfa7-b08e-42d5-8376-9fa1c0235e68", "id": "schema", "name": "schema",
        "documentation": "", "value": schema
    });
    let mut route = file["routes"][2].clone();
    route["endpoint"] = json!("judge");
    route["responses"][0]["statusCode"] = json!(200);
    route["responses"][0]["body"] = json!("fits");
    route["responses"][1]["statusCode"] = json!(400);
    route["responses"][1]["rules"] = json!([{
        "target": "body", "modifier": "", "value": "schema", "invert": true,
        "operator": "valid_json_schema"
    }]);
    file["rootChildren"] = json!([{ "type": "route", "uuid": route["uuid"] }]);
    file["routes"] = json!([route]);
    write(folder, "judge.json", &file.to_string());
    Server::new(folder, "judge.json")
}

/// `good` with the value at `pointer` replaced.
fn changed(good: &Value, pointer: &str, value: Value) -> Value {
    let mut file = good.clone();
    if let Some(found) = file.pointer_mut(pointer) {
        *found = value;
    }
    file
}

fn without(good: &Value, pointer: &str, key: &str) -> Value {
    let mut file = good.clone();
    let object = file.pointer_mut(pointer).and_then(Value::as_object_mut);
    if let Some(object) = object {
        object.remove(key);
    }
    file
}

/// Where a number may be written as a string, the strings `validate` accepts and refuses there.
const STRINGS: [(&str, &[&str], &[&str]); 4] = [
    (
        "/port",
        &[
            "0", "9", "1234", "59999", "65529", "65534", "65535", "65535.0", "1e3", " 80", "+80",
            "-0", "007", "80.", ".5",
        ],
        &[
            "65536", "65540", "66000", "70000", "100000", "65535.5", "-1", "", " ", "8 0", "0x50",
            "inf", "http",
        ],
    ),
    (
        "/routes/0/responses/0/statusCode",
        &["100", "200", "999", "999.0", "998.5", "0100"],
        &["99", "99.9", "1000", "999.5", "0", "-200", ""],
    ),
    (
        "/latency",
        &["0", "2500", "1.5", "-0.0"],
        &["-1", "-0.5", ""],
    ),
    (
        "/lastMigration",
        &["33", "32.9"],
        &["34", "33.5", "100", ""],
    ),
];

#[test]
fn the_schema_agrees_with_validate_on_numbers_written_as_strings() {
    let folder = folder("strings");
    let judge = judge(&folder);
    let good = initial_twice(&folder);
    for (pointer, accepted, refused) in STRINGS {
        for (texts, fits) in [(accepted, true), (refused, false)] {
            for text in texts {
                let file = changed(&good, pointer, json!(text));
                assert_eq!(
                    verdicts(&folder, &judge, &file),
                    (fits, fits),
                    "(schema, validate): {pointer} {text:?}"
                );
            }
        }
    }
}

/// Files that `validate` accepts.
fn accepted(good: &Value) -> Vec<(&'static str, Value)> {
    vec![
        ("as written", good.clone()),
        ("the smallest file", examples("json")[0].clone()),
        ("Mockoon's", parse(include_str!("data/mock1.json"))),
        ("a number as text", changed(good, "/port", json!("3000"))),
        ("a fraction", changed(good, "/latency", json!(1.5))),
        ("no tlsOptions", without(good, "", "tlsOptions")),
        ("an unknown property", changed(good, "/name", json!("x"))),
    ]
}

/// Files that `validate` refuses.
fn refused(good: &Value) -> Vec<(&'static str, Value)> {
    let response = "/routes/0/responses/0";
    let changes = [
        ("a port in words", "/port", json!("http")),
        ("a port too high", "/port", json!(70000)),
        ("a newer version", "/lastMigration", json!(34)),
        ("a negative latency", "/latency", json!(-1)),
        ("a name that is no text", "/name", json!(3)),
        ("an unknown method", "/routes/0/method", json!("fetch")),
        ("an unknown mode", "/routes/0/responseMode", json!("ALL")),
        ("no UUID", "/routes/0/uuid", json!("one")),
        ("a list that is none", "/headers", json!({})),
        (
            "a status too low",
            "/routes/0/responses/0/statusCode",
            json!(99),
        ),
        (
            "an empty crudKey",
            "/routes/0/responses/0/crudKey",
            json!(""),
        ),
        (
            "an unknown operator",
            "/routes/2/responses/1/rules/0/operator",
            json!("is"),
        ),
    ];
    let mut files: Vec<_> = changes
        .map(|(name, pointer, value)| (name, changed(good, pointer, value)))
        .into();
    files.push(("no routes", without(good, "", "routes")));
    files.push(("no default", without(good, response, "default")));
    files
}

#[test]
fn the_schema_agrees_with_validate() {
    let folder = folder("schema");
    let judge = judge(&folder);
    let good = initial_twice(&folder);
    for (files, fits) in [(accepted(&good), true), (refused(&good), false)] {
        for (name, file) in files {
            assert_eq!(
                verdicts(&folder, &judge, &file),
                (fits, fits),
                "(schema, validate): {name}"
            );
        }
    }
}

fn initial_twice(folder: &Path) -> Value {
    drop(std::fs::remove_file(folder.join("initial.json")));
    initial(folder)
}

#[test]
fn every_whole_file_in_the_guide_is_served() {
    let folder = folder("whole");
    let files = examples("json");
    assert_ne!(files, [] as [Value; 0]);
    for file in files {
        let server = serve(&folder, &file);

        assert_eq!(server.get("/hello").0, 200);
    }
}

/// The initial file with these Routes in place of its own.
fn with_routes(folder: &Path, routes: &[Value]) -> Value {
    let mut file = initial_twice(folder);
    let listed = routes
        .iter()
        .map(|route| json!({ "type": "route", "uuid": route["uuid"] }));
    file["rootChildren"] = listed.collect();
    file["routes"] = json!(routes);
    file
}

#[test]
fn the_route_of_the_guide_does_what_it_says() {
    let folder = folder("route");
    let server = serve(&folder, &with_routes(&folder, &examples("json route")));

    let (status, body) = server.post("/people", r#"{"name":"Jo \"J\""}"#);
    assert_eq!((status, parse(&body)), (201, json!({ "name": "Jo \"J\"" })));
    assert_eq!(server.post("/people", "{}").0, 422);
    // The trap the guide warns of.
    assert_eq!(server.post("/people", "{bad").0, 201);
}

#[test]
fn every_response_of_the_guide_answers_as_it_says() {
    let folder = folder("responses");
    let responses = examples("json response");
    assert!(responses.len() >= 3);
    for partial in responses {
        let mut file = initial_twice(&folder);
        let default = file["routes"][1]["responses"][0].clone();
        let mut response = default.clone();
        for (key, value) in partial.as_object().into_iter().flatten() {
            response[key] = value.clone();
        }
        // One that is not the default comes in front of it.
        file["routes"][1]["responses"] = if response["default"] == false {
            response["uuid"] = json!("7c5ed0b8-c19f-43e6-9487-a0b2d1346f79");
            json!([response, default])
        } else {
            json!([response])
        };
        let server = serve(&folder, &file);
        let started = Instant::now();

        let (status, body) = server.get("/users/999");

        assert_eq!(json!(status), response["statusCode"], "{partial}: {body}");
        assert_eq!(json!(body), response["body"], "{partial}");
        let latency = response["latency"].as_u64().unwrap_or_default();
        assert!(started.elapsed() >= Duration::from_millis(latency));
        if response["default"] == false {
            let right = server.call("GET", "/users/1", "", "Authorization: Bearer secret");
            assert_eq!(right.0, 200, "{partial}");
        }
    }
}

#[test]
fn the_rules_of_the_guide_hold_when_it_says() {
    let folder = folder("rules");
    let rules = examples("json rule");
    let schema = examples("json data")
        .into_iter()
        .find(|bucket| bucket["id"] == "person");
    let mut file = initial_twice(&folder);
    if let Some(data) = file["data"].as_array_mut() {
        data.extend(schema);
    }
    let [third, person] = rules.as_slice() else {
        panic_with(&format!("two rules, not {rules:?}"));
    };
    file["routes"][2]["responses"][1]["rules"] = json!([person]);
    file["routes"][1]["responses"] = json!([
        file["routes"][1]["responses"][0].clone(),
        file["routes"][2]["responses"][1].clone()
    ]);
    file["routes"][1]["responses"][1]["uuid"] = json!("7c5ed0b8-c19f-43e6-9487-a0b2d1346f79");
    file["routes"][1]["responses"][1]["rules"] = json!([third]);
    let server = serve(&folder, &file);

    assert_eq!(server.post("/users", "{bad").0, 422);
    assert_eq!(server.post("/users", "{}").0, 422);
    assert_eq!(server.post("/users", r#"{"name":"Jo"}"#).0, 201);
    let statuses = [1, 2, 3, 4].map(|_| server.get("/users/1").0);
    assert_eq!(statuses, [200, 200, 422, 200]);
}

#[expect(clippy::panic, reason = "a test helper fails the test")]
fn panic_with(message: &str) -> ! {
    panic!("{message}")
}

#[test]
fn every_data_bucket_of_the_guide_fills() {
    let folder = folder("data");
    let buckets = examples("json data");
    assert!(buckets.len() >= 2);
    for bucket in buckets {
        let mut file = initial_twice(&folder);
        file["data"][0] = bucket.clone();
        file["routes"][0]["responses"][0]["databucketID"] = bucket["id"].clone();
        // The other Routes read the Data Bucket that was here.
        file["routes"] = json!([file["routes"][0]]);
        file["rootChildren"] = json!([file["rootChildren"][0]]);
        let server = serve(&folder, &file);

        let (status, body) = server.get("/users");

        assert_eq!(status, 200);
        assert!(!body.contains("Error"), "{body}");
        assert!(parse(&body).is_object() || parse(&body).is_array());
    }
}

#[test]
fn every_template_of_the_guide_renders_json() {
    let folder = folder("templates");
    let templates: Vec<&str> = texts()
        .flat_map(|text| blocks(text, "handlebars"))
        .collect();
    assert!(templates.len() >= 5);
    for template in templates {
        let mut file = initial_twice(&folder);
        file["routes"][1]["responses"][0]["body"] = json!(template);
        let server = serve(&folder, &file);

        let (status, body) = server.get("/users/2?page=3");

        assert!(
            status == 200 || status == 500,
            "{template}: {status} {body}"
        );
        assert!(!body.contains("Error while"), "{template}: {body}");
        let body = parse(&body);
        assert!(body.is_object() || body.is_array());
    }
}

#[test]
fn init_writes_a_mock_that_works_at_once() {
    let folder = folder("init");

    let run = mockaw(&folder, &["init", "shop.json"]);

    assert_eq!(
        run.stdout,
        "Wrote shop.json. Start it with `mockaw start --data shop.json`; \
         `mockaw skill format` explains it.\n"
    );
    assert_eq!((run.stderr.as_str(), run.code), ("", Some(0)));
    let run = mockaw(&folder, &["validate", "--strict", "--data", "shop.json"]);
    assert_eq!(run.code, Some(0), "{}", run.stdout);
    let server = Server::new(&folder, "shop.json");
    let (status, list) = server.get("/users");
    assert_eq!(status, 200);
    assert_eq!(parse(&list).as_array().map(Vec::len), Some(2));
    let (status, one) = server.get("/users/2");
    assert_eq!((status, &parse(&one)["name"]), (200, &json!("Grace")));
    for unknown in ["/users/3", "/users/abc"] {
        assert_eq!(server.get(unknown).0, 404, "{unknown}");
    }
    assert_eq!(server.post("/users", "{}").0, 422);
    let (status, made) = server.post("/users", r#"{"name":"Jo"}"#);
    assert_eq!((status, &parse(&made)["name"]), (201, &json!("Jo")));
    for wrong in ["{}", "{bad", "[1]", "\"title\"", r#"{"title":""}"#, ""] {
        assert_eq!(server.post("/todos", wrong).0, 422, "{wrong}");
    }
    assert_eq!(server.post("/todos", r#"{"title":"new"}"#).0, 201);
    let (status, second) = server.get("/todos/2");
    assert_eq!((status, &parse(&second)["title"]), (200, &json!("new")));
    assert_eq!(server.get("/todos/9").0, 404);
}

#[test]
fn init_takes_a_port_and_gives_each_file_its_own_uuids() {
    let folder = folder("port");

    let run = mockaw(&folder, &["init", "a.json", "--port", "4100"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let run = mockaw(&folder, &["init", "b.json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);

    let (a, b) = (read(&folder, "a.json"), read(&folder, "b.json"));
    let (a, b) = (parse(&a), parse(&b));
    assert_eq!((&a["port"], &b["port"]), (&json!(4100), &json!(3000)));
    for pointer in [
        "/uuid",
        "/routes/0/uuid",
        "/routes/0/responses/0/uuid",
        "/data/0/uuid",
    ] {
        assert_ne!(a.pointer(pointer), b.pointer(pointer), "{pointer}");
    }
    assert_eq!(a["routes"][0]["uuid"], a["rootChildren"][0]["uuid"]);
}

#[test]
fn init_never_overwrites() {
    let folder = folder("keep");
    write(&folder, "mine.json", "mine");

    let run = mockaw(&folder, &["init", "mine.json"]);

    assert_eq!(
        run.stderr,
        "Error: mine.json exists already, and init does not overwrite a file\n"
    );
    assert_eq!((run.stdout.as_str(), run.code), ("", Some(2)));
    assert_eq!(read(&folder, "mine.json"), "mine");
}

/// The initial file with one Route for each of these paths.
fn with_paths(folder: &Path, endpoints: &[&str]) -> Value {
    let route = initial_twice(folder)["routes"][0].clone();
    let routes: Vec<Value> = endpoints
        .iter()
        .enumerate()
        .map(|(index, endpoint)| {
            let mut route = route.clone();
            route["uuid"] = json!(format!("00000000-0000-4000-8000-{index:012}"));
            route["responses"][0]["uuid"] = json!(format!("00000000-0000-4000-9000-{index:012}"));
            route["endpoint"] = json!(endpoint);
            route
        })
        .collect();
    with_routes(folder, &routes)
}

#[test]
fn strict_reports_paths_that_no_request_has() {
    let folder = folder("paths");
    let query = "holds \"?\", which starts no query string";
    let never = [
        ("search?q=1", query),
        ("bad?query", query),
        (
            r"why\?",
            "cannot be served: a request path never holds \"?\"",
        ),
        ("a#b", "cannot be served: a request path never holds \"#\""),
        ("a<b", "cannot be served: a request path never holds \"<\""),
        ("a>b", "cannot be served: a request path never holds \">\""),
        ("a`b", "cannot be served: a request path never holds \"`\""),
        (
            "a\tb",
            "cannot be served: a request path never holds \"\\t\"",
        ),
    ];
    let file = with_paths(&folder, &never.map(|(endpoint, _)| endpoint));
    write(&folder, "never.json", &file.to_string());

    let run = mockaw(&folder, &["validate", "--strict", "--data", "never.json"]);

    let lines: Vec<&str> = run.stdout.lines().skip(1).collect();
    assert_eq!(lines.len(), never.len(), "{}", run.stdout);
    for (index, (line, (_, why))) in lines.iter().zip(never).enumerate() {
        let start = format!("\"routes[{index}].endpoint\" {why}");
        assert!(line.contains(&start), "{line} lacks {start}");
    }
    assert_eq!(run.code, Some(2));
}

/// Mockoon's old syntax, where `?` makes what is before it optional, is not a mistake where it
/// cannot be taken for a query string.
#[test]
fn strict_accepts_every_path_that_a_request_can_have() {
    let folder = folder("served-paths");
    let endpoints = [
        ("colo{u}r", "/color"),
        ("users?", "/user"),
        ("things/:id?", "/things"),
        ("(ab)?cd", "/cd"),
        ("file?.json", "/fil.json"),
        ("two words", "/two%20words"),
        (r#"q"\{x\}"#, "/q\"{x}"),
        ("opt{#}ional", "/optional"),
    ];
    let file = with_paths(&folder, &endpoints.map(|(endpoint, _)| endpoint));

    let server = serve(&folder, &file);

    for (endpoint, path) in endpoints {
        assert_eq!(server.get(path).0, 200, "{endpoint} at {path}");
    }
}

/// What the guide shows of the file that `init` writes is in it.
#[test]
fn the_parts_of_the_initial_file_that_the_guide_shows_are_in_it() {
    let file = initial_twice(&folder("parts"));
    let responses = file["routes"].as_array().into_iter().flatten();
    let responses = responses.flat_map(|route| route["responses"].as_array().into_iter().flatten());
    let parts: Vec<&Value> = responses
        .chain(file["data"].as_array().into_iter().flatten())
        .collect();
    let shown = examples("json init");
    assert_eq!(shown.len(), 2);
    for shown in shown {
        let properties = shown.as_object().into_iter().flatten();
        let has = |part: &&Value| properties.clone().all(|(key, value)| &part[key] == value);

        assert!(parts.iter().any(has), "{shown}");
    }
}
