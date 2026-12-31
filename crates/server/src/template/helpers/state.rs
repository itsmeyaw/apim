//! Variables, global variables, Data Buckets, environment variables and the status code.

use std::sync::Arc;

use super::number::integer;
use super::{Args, Helper, value_at};
use crate::env_vars;
use crate::request_data::RequestData;
use crate::template::render::Render;
use crate::template::value::{Object, Value};
use crate::template::{Error, MAX_OUTPUT, Scope, Templates};

/// Data Buckets that read the request, parsed inside each other.
const MAX_BUCKET_DEPTH: usize = 4;
pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "setVar" => |render, args| set_var(render, &args),
        "getVar" => |render, args| get_var(render, &args),
        "setGlobalVar" => |render, args| set_global(render, &args),
        "getGlobalVar" => |render, args| get_global(render, &args),
        "getEnvVar" => |render, args| env_var(render, &args),
        "data" => |render, args| data(render, &args),
        "dataRaw" => |render, args| data_raw(render, &args),
        // Data Buckets cannot change until they are live.
        "setData" => |_, _| Err(Error::new("the `setData` helper is not supported yet")),
        _ => return None,
    })
}

fn set_var(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() >= 2 {
        let name = args.text(0)?;
        render.set_var(&name, args.plain(1));
    }
    Ok(Value::Undefined)
}

fn get_var(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() == 0 {
        return Ok(Value::Undefined);
    }
    Ok(render.var(&args.text(0)?))
}

fn set_global(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() < 2 {
        return Ok(Value::Undefined);
    }
    let name: Arc<str> = args.text(0)?.into();
    let size = render.templates.globals.set(name, args.plain(1))?;
    render.charge(size)?;
    Ok(Value::Undefined)
}

fn get_global(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() == 0 {
        return Ok(Value::Undefined);
    }
    let name = args.text(0)?;
    let default = match args.plain(2) {
        Value::Undefined | Value::Null => Value::string(""),
        default => default,
    };
    let found = render.templates.globals.get(&name);
    match found {
        Some(value) if !matches!(value, Value::Undefined) => {
            value_at(render, value, &args.plain(1), default)
        }
        _ => Ok(default),
    }
}

/// Only variables whose name starts with the prefix can be read; the name may leave it out.
fn env_var(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() == 0 {
        return Ok(Value::Undefined);
    }
    let name = env_vars::prefixed(&render.templates.env_vars_prefix, &args.text(0)?);
    Ok(match env_vars::get(&name) {
        Some(value) => Value::string(value),
        None => match args.plain(1) {
            Value::Undefined | Value::Null => Value::string(""),
            default => default,
        },
    })
}

/// The content of the first Data Bucket with this id, or this in its name.
fn bucket(render: &mut Render<'_>, name: &Value) -> Result<Option<Value>, Error> {
    let name = name.to_text(MAX_OUTPUT)?;
    let lower = name.to_lowercase();
    let templates = render.templates;
    let found = templates
        .buckets
        .iter()
        .enumerate()
        .find(|(_, bucket)| bucket.id == name || bucket.name.contains(&lower));
    let Some((index, _)) = found.filter(|(index, _)| *index < render.visible_buckets) else {
        return Ok(None);
    };
    content(render, index)
}

/// The content of the Data Bucket at `index`, parsed now if it reads the request.
fn content(render: &mut Render<'_>, index: usize) -> Result<Option<Value>, Error> {
    let templates = render.templates;
    let Some(bucket) = templates.buckets.get(index) else {
        return Ok(None);
    };
    if let Some(value) = bucket.value.get() {
        return Ok(Some(value.clone()));
    }
    if render.request.is_none() {
        return Ok(Some(Value::string(bucket.source.as_str())));
    }
    if render.bucket_depth >= MAX_BUCKET_DEPTH {
        return Err(Error::new("Data Buckets read each other too deeply"));
    }
    let mut inner = Render::new(
        templates,
        Scope {
            request: render.request,
            response: false,
        },
    );
    inner.visible_buckets = index;
    inner.bucket_depth = render.bucket_depth + 1;
    let value = templates.parse_bucket(bucket, &mut inner);
    // Whichever request got here first decides.
    Ok(Some(bucket.value.get_or_init(|| value).clone()))
}

impl Templates {
    /// The Data Buckets as Rules see them, under their ids and names. Of those that read the
    /// request, only the ones `path` names are parsed, so that others are not parsed early.
    pub(crate) fn bucket_values(&self, path: &str, request: &RequestData) -> Value {
        let path = path.replace("\\.", ".");
        let names = |key: &str| {
            let rest = path.strip_prefix(key);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                || path.starts_with('$') && path.contains(key)
        };
        let scope = Scope {
            request: Some(request),
            response: false,
        };
        let mut all = Object::new();
        for (index, bucket) in self.buckets.iter().enumerate() {
            if bucket.value.get().is_none() && !names(&bucket.id) && !names(&bucket.title) {
                continue;
            }
            // One that cannot be parsed is not there.
            if let Ok(Some(value)) = content(&mut Render::new(self, scope), index) {
                all.insert(bucket.id.as_str().into(), value.clone());
                all.insert(bucket.title.as_str().into(), value);
            }
        }
        Value::shallow_object(all)
    }
}

fn data_at(render: &mut Render<'_>, args: &Args<'_>) -> Result<Option<Value>, Error> {
    if args.count() == 0 {
        return Ok(None);
    }
    let Some(content) = bucket(render, &args.plain(0))? else {
        return Ok(None);
    };
    value_at(render, content, &args.plain(1), Value::string("")).map(Some)
}

fn data(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let Some(value) = data_at(render, args)? else {
        return Ok(Value::Undefined);
    };
    let text = if value.is_object_type() {
        value.to_json(0, MAX_OUTPUT)?.unwrap_or_default()
    } else {
        value.to_text(MAX_OUTPUT)?
    };
    Ok(Value::safe(text))
}

fn data_raw(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    Ok(data_at(render, args)?.unwrap_or_default())
}

/// `{{status 404}}`: codes outside 100 to 999 are ignored.
pub(super) fn status(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() > 0 {
        let code = integer(&args.text(0)?);
        if (100.0..=999.0).contains(&code) {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "from 100 to 999"
            )]
            let code = code as u16;
            render.status = Some(code);
        }
    }
    Ok(Value::string(""))
}
