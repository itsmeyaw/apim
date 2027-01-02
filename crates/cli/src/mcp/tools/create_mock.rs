//! `create_mock`: writes the example of `mockaw init` to a new file.

use std::path::Path;
use std::{fs, io};

use serde::Deserialize;
use serde_json::json;

use super::schema::{changes, integer, kind, object, only, told};
use super::{Done, Mocks, Tool, arguments, fingerprint, shown};
use crate::init;

#[derive(Deserialize)]
struct Create {
    data: String,
    name: String,
    port: Option<u16>,
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "create_mock",
        description: "Creates a new mock file with a small working example: GET /users and \
             /users/:id from a Data Bucket, POST /users that needs a name, and a \
             CRUD Route /todos that refuses a new todo without a title. Change it \
             with set_response. A file that exists is never overwritten."
            .to_owned(),
        input: only(
            json!({
                "data": told(
                    "string",
                    "Absolute path of the new .json file, in a folder that exists inside the \
                     Mockaw app's data folder or one given with --data-dir",
                ),
                "name": told("string", "Name of the mock"),
                "port": integer(
                    0,
                    Some(u16::MAX),
                    &format!("Port the file names; {} without it", init::PORT),
                ),
            }),
            &["data", "name"],
        ),
        output: object(
            json!({
                "uuid": kind("string"),
                "name": kind("string"),
                "port": kind("integer"),
                "file": kind("string"),
            }),
            &["uuid", "name", "port", "file"],
        ),
        annotations: changes(false, false),
        action: |mocks, given| Box::pin(async move { mocks.create(&arguments::<Create>(given)?) }),
    }
}

impl Mocks {
    /// Writes the example of `mockaw init` to a new file.
    fn create(&mut self, asked: &Create) -> Result<Done, String> {
        let data = &asked.data;
        let failed = |why: &str| format!("cannot create {data}: {why}");
        let path = Path::new(data);
        if path.extension().is_none_or(|extension| extension != "json") {
            return Err(failed("the name of a mock file ends in .json"));
        }
        if asked.name.is_empty() {
            return Err(failed("give the mock a name"));
        }
        // The folder must be there, and be allowed once links and `..` are followed.
        let folder = path.parent().filter(|_| path.is_absolute());
        let file = folder
            .and_then(|folder| fs::canonicalize(folder).ok())
            .filter(|folder| {
                let mut allowed = self.folders.iter();
                allowed.any(|one| fs::canonicalize(one).is_ok_and(|one| folder.starts_with(one)))
            })
            .zip(path.file_name())
            .map(|(folder, name)| folder.join(name));
        let file = file.ok_or_else(|| {
            let folders = self.list_folders();
            failed(&format!(
                "it must be an absolute path in one of the allowed folders ({folders}), in a \
                 folder that exists"
            ))
        })?;
        let environment = init::example(Some(&asked.name), asked.port)?;
        let json = environment.to_json().map_err(|error| error.to_string())?;
        init::create(&file, &json).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => failed("it exists already, and is left as it is"),
            _ => failed(&error.to_string()),
        })?;
        self.seen.insert(file.clone(), fingerprint(json.as_bytes()));
        let text = format!(
            "Created the mock '{}' in {}. It holds the example of `mockaw init`; see it with \
             get_mock, change it with set_response and serve it with start_mock.",
            environment.name,
            shown(&file)
        );
        let data = json!({
            "uuid": environment.uuid,
            "name": environment.name,
            "port": environment.port,
            "file": shown(&file),
        });
        Ok(Done::new(text, data))
    }
}
