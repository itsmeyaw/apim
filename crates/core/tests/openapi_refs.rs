//! `$ref` to other documents.

use std::fs;
use std::path::{Path, PathBuf};

use mockaw_core::openapi::{self, Document, ImportError};

/// A folder for one test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    #[expect(clippy::expect_used, reason = "a test helper fails the test")]
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let path = std::env::temp_dir().join(format!("mockaw-refs-{name}-{}", std::process::id()));
        for (file, content) in files {
            let file = path.join(file);
            fs::create_dir_all(file.parent().expect("has a parent")).expect("creates");
            fs::write(file, content).expect("writes");
        }
        Self(path)
    }

    fn body(&self, specification: &str) -> Result<String, ImportError> {
        import(&self.0.join(specification))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
/// The body of the only Route, following references to files.
fn import(specification: &Path) -> Result<String, ImportError> {
    let text = fs::read_to_string(specification).expect("reads");
    let folder = fs::canonicalize(specification.parent().expect("a folder")).expect("is there");
    let mut load = |from: Option<&str>, reference: &str| {
        let path = openapi::referenced_file(&folder, from.map(Path::new), reference);
        let path = path.map_err(|error| error.to_string())?;
        Ok(Document {
            content: fs::read_to_string(&path).expect("reads"),
            location: path.to_string_lossy().into_owned(),
        })
    };
    let environment = openapi::import(&text, Some(&mut load))?.environment;
    Ok(environment.routes[0].responses[0].body.clone())
}

fn specification(reference: &str) -> String {
    format!(
        r#"{{"openapi": "3.0.0", "paths": {{"/a": {{"get": {{"responses": {{"200": {{
            "content": {{"application/json": {{"schema": {{"$ref": "{reference}"}}}}}}
        }}}}}}}}}}}}"#
    )
}

const PET: &str = r##"
Pet:
  type: object
  properties:
    name: { $ref: "#/Name" }
    owner: { $ref: "people/owner.json" }
    self: { $ref: "schemas.yaml#/Pet" }
Name: { type: string, example: Rex }
"##;

#[test]
fn files_are_followed_from_the_file_that_names_them() {
    let folder = Folder::new(
        "follow",
        &[
            ("api.json", &specification("./schemas/schemas.yaml#/Pet")),
            ("schemas/schemas.yaml", PET),
            (
                "schemas/people/owner.json",
                r#"{"type": "object", "properties": {"pet": {"$ref": "../schemas.yaml#/Name"}}}"#,
            ),
        ],
    );

    assert_eq!(
        folder.body("api.json").expect("imports"),
        "{\n  \"name\": \"Rex\",\n  \"owner\": {\n    \"pet\": \"Rex\"\n  },\n  \"self\": \"\"\n}"
    );
}

#[test]
fn nothing_is_read_when_external_references_are_disabled() {
    let text = specification("missing.yaml#/Pet");

    let environment = openapi::import(&text, None).expect("imports").environment;

    assert_eq!(environment.routes[0].responses[0].body, "\"\"");
}

#[test]
fn a_missing_file_fails_the_import() {
    let folder = Folder::new("missing", &[("api.json", &specification("no.yaml"))]);

    let error = folder.body("api.json").expect_err("fails");

    assert!(
        error.to_string().starts_with("cannot load $ref no.yaml: "),
        "{error}"
    );
}

#[test]
fn files_outside_the_folder_of_the_specification_are_not_read() {
    let folder = Folder::new(
        "outside",
        &[
            ("secret.json", r#"{"example": "secret"}"#),
            ("inner/api.json", &specification("../secret.json")),
        ],
    );

    let error = folder.body("inner/api.json").expect_err("fails");

    assert_eq!(
        error.to_string(),
        "cannot load $ref ../secret.json: it is outside the folder of the specification"
    );
}

#[test]
fn a_reference_that_is_no_specification_file_is_left_alone() {
    for reference in ["/etc/passwd", "Pet", "urn:example:pet"] {
        let folder = Folder::new("other", &[("api.json", &specification(reference))]);

        assert_eq!(folder.body("api.json").expect("imports"), "\"\"");
    }
}

#[test]
fn urls_are_handed_to_the_caller() {
    let mut asked = Vec::new();
    let mut load = |from: Option<&str>, reference: &str| {
        asked.push((from.map(str::to_owned), reference.to_owned()));
        let content = match reference {
            "https://example.test/pet.yaml" => r#"{ "Pet": { "$ref": "name#/Name" } }"#,
            _ => r#"{ "Name": { "example": "Rex" } }"#,
        };
        Ok(Document {
            location: format!("https://example.test/{}", asked.len()),
            content: content.to_owned(),
        })
    };

    let text = specification("https://example.test/pet.yaml#/Pet");
    let environment = openapi::import(&text, Some(&mut load))
        .expect("imports")
        .environment;

    assert_eq!(environment.routes[0].responses[0].body, "\"Rex\"");
    assert_eq!(
        asked,
        [
            (None, "https://example.test/pet.yaml".to_owned()),
            (Some("https://example.test/1".to_owned()), "name".to_owned()),
        ]
    );
}

#[test]
fn a_url_is_followed_whatever_the_case_of_its_scheme() {
    for scheme in ["HTTP", "Https"] {
        let mut load = |_: Option<&str>, reference: &str| {
            Ok(Document {
                location: reference.to_owned(),
                content: r#"{ "Pet": { "example": "Rex" } }"#.to_owned(),
            })
        };

        let text = specification(&format!("{scheme}://example.test/pet#/Pet"));
        let environment = openapi::import(&text, Some(&mut load))
            .expect("imports")
            .environment;

        assert_eq!(environment.routes[0].responses[0].body, "\"Rex\"");
    }
}
