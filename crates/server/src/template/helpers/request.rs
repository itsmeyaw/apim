//! Helpers that read the request being answered.

use super::{Args, Helper, value_at};
use crate::request_data::RequestData;
use crate::template::render::Render;
use crate::template::value::Value;
use crate::template::{Error, MAX_OUTPUT};

/// Mockoon's `requestHelperNames`: a Data Bucket that calls one waits for a request.
pub(crate) const REQUEST_NAMES: [&str; 14] = [
    "bodyRaw",
    "body",
    "method",
    "ip",
    "urlParam",
    "urlParams",
    "queryParam",
    "queryParamRaw",
    "queryParams",
    "header",
    "headers",
    "cookie",
    "baseUrl",
    "hostname",
];

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "body" => |render, args| body(render, &args),
        "bodyRaw" => |render, args| body_raw(render, &args),
        "queryParam" => |render, args| query_param(render, &args),
        "queryParamRaw" => |render, args| query_param_raw(render, &args),
        "queryParams" => |render, _| Ok(request(render)?.query().clone()),
        "urlParam" => |render, args| url_param(render, &args),
        "urlParams" => |render, _| Ok(request(render)?.params().clone()),
        "header" => |render, args| header(render, &args),
        "headers" => |render, _| Ok(request(render)?.headers().clone()),
        "cookie" => |render, args| cookie(render, &args),
        "baseUrl" => |render, _| base_url(render),
        "hostname" => |render, _| Ok(Value::string(request(render)?.hostname())),
        "ip" => |render, _| Ok(Value::string(request(render)?.ip())),
        "method" => |render, _| Ok(Value::string(request(render)?.method())),
        _ => return None,
    })
}

fn request<'a>(render: &Render<'a>) -> Result<&'a RequestData, Error> {
    render
        .request
        .ok_or_else(|| Error::new("there is no request here"))
}

/// The path and default of `body` and `queryParam`.
fn asked(args: &Args<'_>) -> Result<(Value, Value), Error> {
    let path = match args.plain(0) {
        Value::Undefined | Value::Null => String::new(),
        path => path.to_text(MAX_OUTPUT)?,
    };
    let default = match args.plain(1) {
        Value::Undefined | Value::Null => Value::string(""),
        default => default,
    };
    Ok((Value::string(path), default))
}

/// Objects as JSON, and any value as JSON when asked, never escaped.
fn safe(render: &mut Render<'_>, args: &Args<'_>, value: &Value) -> Result<Value, Error> {
    let stringify = args.get(2).truthy();
    let text = if stringify || value.is_object_type() {
        render.json(value)?.unwrap_or_default()
    } else {
        value.to_text(MAX_OUTPUT)?
    };
    Ok(Value::safe(text))
}

fn body(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (path, default) = asked(args)?;
    let request = request(render)?;
    if path.as_str() == Some("") {
        return Ok(Value::Safe(request.text()));
    }
    let body = request.body().clone();
    let data = if body.truthy() { body } else { default.clone() };
    let value = value_at(render, data, &path, default)?;
    safe(render, args, &value)
}

fn body_raw(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (path, default) = asked(args)?;
    let body = request(render)?.body().clone();
    if !body.truthy() {
        return Ok(default);
    }
    value_at(render, body, &path, default)
}

fn query_param(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (path, default) = asked(args)?;
    let query = request(render)?.query().clone();
    let value = value_at(render, query, &path, default)?;
    safe(render, args, &value)
}

fn query_param_raw(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let (path, default) = asked(args)?;
    let query = request(render)?.query().clone();
    value_at(render, query, &path, default)
}

fn url_param(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let name = args.text(0)?;
    Ok(request(render)?.params().get(&name))
}

/// A default that may be missing, where Handlebars passes its options object instead.
fn default_at(args: &Args<'_>, index: usize) -> Value {
    match args.values.get(index) {
        Some(value) if !value.is_object_type() => value.clone(),
        _ => Value::string(""),
    }
}

fn header(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let default = default_at(args, 1);
    match args.values.first() {
        Some(Value::String(name)) => {
            let found = request(render)?.header(name);
            Ok(found.map_or(default, Value::string))
        }
        Some(name) if !name.is_object_type() => {
            Err(Error::new("header: the name must be a string"))
        }
        _ => Ok(default),
    }
}

fn cookie(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let found = request(render)?.cookies().get(&args.text(0)?);
    Ok(if found.truthy() {
        found
    } else {
        default_at(args, 1)
    })
}

fn base_url(render: &mut Render<'_>) -> Result<Value, Error> {
    let templates = render.templates;
    let prefix = match templates.endpoint_prefix.as_str() {
        "" => String::new(),
        prefix => format!("/{prefix}"),
    };
    let base = if let Some(public) = &templates.public_base_url {
        public.clone()
    } else {
        let protocol = if templates.https { "https" } else { "http" };
        // Mockoon writes the port twice on a WebSocket; we do not.
        let host = request(render)?.host_name();
        format!("{protocol}://{host}:{}", templates.port)
    };
    Ok(Value::string(base + &prefix))
}
