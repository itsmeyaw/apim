//! Handlebars' built-in Helpers, and Mockoon's `switch` and `repeat`.

use std::sync::Arc;

use super::{Args, Block, Helper};
use crate::template::render::Render;
use crate::template::value::{Value, push};
use crate::template::{Error, MAX_OUTPUT};

pub(super) fn find(name: &str) -> Option<Helper> {
    Some(match name {
        "if" => |render, args| condition(render, &args, false),
        "unless" => |render, args| condition(render, &args, true),
        "each" => |render, args| each(render, &args),
        "with" => |render, args| with(render, &args),
        "lookup" => |_, args| lookup(&args),
        "log" => |_, _| Ok(Value::Undefined),
        "helperMissing" => |_, _| Ok(Value::string("")),
        "switch" => |render, args| switch(render, &args),
        "case" => |render, args| case(render, &args),
        "default" => |render, args| default(render, &args),
        "repeat" => |render, args| repeat(render, &args),
        _ => return None,
    })
}

/// Handlebars' `isEmpty`: nothing, but not 0.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.is_nan(),
        Value::Array(array) => array.items.is_empty(),
        value => !value.truthy(),
    }
}

fn output(text: String) -> Value {
    Value::safe(text)
}

/// Renders one side of a block with the current context.
fn side(render: &mut Render<'_>, block: Block<'_>, program: bool) -> Result<Value, Error> {
    let context = render.context();
    let nodes = if program {
        block.program
    } else {
        block.inverse
    };
    render.run(nodes, context, &[]).map(output)
}

fn single(args: &Args<'_>) -> Result<Value, Error> {
    if args.count() == 1 {
        Ok(args.get(0))
    } else {
        let message = format!("#{} requires exactly one argument", args.name);
        Err(Error::new(message))
    }
}

fn condition(render: &mut Render<'_>, args: &Args<'_>, negate: bool) -> Result<Value, Error> {
    let value = single(args)?;
    let block = args.block()?;
    let zero_counts = args.hash.get("includeZero").is_some_and(Value::truthy);
    let holds = !is_empty(&value) && (zero_counts || value.truthy());
    side(render, block, holds != negate)
}

fn with(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let value = single(args)?;
    let block = args.block()?;
    if is_empty(&value) {
        return side(render, block, false);
    }
    let params: Vec<_> = block.params.iter().take(1).collect();
    let params: Vec<_> = params
        .into_iter()
        .map(|name| (name, value.clone()))
        .collect();
    render.run(block.program, value, &params).map(output)
}

fn each(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    if args.count() == 0 {
        return Err(Error::new("Must pass iterator to #each"));
    }
    let block = args.block()?;
    each_of(render, &args.get(0), block)
}

fn each_of(render: &mut Render<'_>, value: &Value, block: Block<'_>) -> Result<Value, Error> {
    let entries = match value {
        // A `SafeString` is an object whose one property is its text.
        Value::Safe(text) => vec![(Arc::from("string"), Value::String(Arc::clone(text)))],
        value => value.entries(),
    };
    if entries.is_empty() {
        return side(render, block, false);
    }
    let is_array = matches!(value, Value::Array(_));
    let last = entries.len() - 1;
    render.in_frame(false, |render| {
        let mut out = String::new();
        render.each(
            entries.into_iter().enumerate(),
            |render, (index, (key, item))| {
                let key = if is_array {
                    Value::count(index)
                } else {
                    Value::String(key)
                };
                render.set_var("key", key.clone());
                render.set_var("index", Value::count(index));
                render.set_var("first", Value::Bool(index == 0));
                render.set_var("last", Value::Bool(index == last));
                let params: Vec<_> = block.params.iter().zip([item.clone(), key]).collect();
                push(
                    &mut out,
                    &render.run(block.program, item, &params)?,
                    MAX_OUTPUT,
                )
            },
        )?;
        Ok(Value::safe(out))
    })
}

/// What `{{#name}}` does when `name` is a value and not a Helper.
pub(crate) fn block_helper_missing(
    render: &mut Render<'_>,
    value: Value,
    block: Block<'_>,
) -> Result<Value, Error> {
    match value {
        Value::Bool(true) => side(render, block, true),
        Value::Bool(false) | Value::Null | Value::Undefined => side(render, block, false),
        value @ Value::Array(_) => each_of(render, &value, block),
        value => render.run(block.program, value, &[]).map(output),
    }
}

fn lookup(args: &Args<'_>) -> Result<Value, Error> {
    let object = args.get(0);
    if !object.truthy() {
        return Ok(object);
    }
    Ok(object.get(&args.text(1)?))
}

fn switch(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let value = single(args)?;
    let block = args.block()?;
    render.set_var("found", Value::Bool(false));
    render.set_var("switchValue", value.unsafed());
    side(render, block, true)
}

fn case(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let block = args.block()?;
    let value = single(args)?;
    let found = render.var("found").truthy();
    if found || !value.strict_equals(&render.var("switchValue")) {
        return Ok(Value::Undefined);
    }
    render.set_var("found", Value::Bool(true));
    side(render, block, true)
}

fn default(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let block = args.block()?;
    if render.var("found").truthy() {
        return Ok(Value::string(""));
    }
    render.remove_var("switchValue");
    side(render, block, true)
}

/// `repeat 5`, or `repeat 1 5` for a random number of times.
fn times(render: &mut Render<'_>, args: &Args<'_>) -> Result<f64, Error> {
    match args.values.as_slice() {
        [count] => Ok(count.to_number()),
        [from, to] => {
            let (from, to) = (from.to_number(), to.to_number());
            let lower = from.min(to).ceil();
            let span = from.max(to).floor() - lower + 1.0;
            Ok((lower + render.rng().f64() * span).floor())
        }
        _ => Err(Error::new("The repeat helper requires a numeric param")),
    }
}

/// Mockoon's EOL is the system's.
const EOL: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// Trims the repetition and leaves a comma after it unless it is the last one.
fn separate(out: &mut String, last: bool) -> Result<(), Error> {
    out.truncate(out.trim_end().len());
    if !last && !out.ends_with(',') {
        push(out, ",", MAX_OUTPUT)?;
    } else if last && out.ends_with(',') {
        out.pop();
    }
    push(out, EOL, MAX_OUTPUT)
}

fn repeat(render: &mut Render<'_>, args: &Args<'_>) -> Result<Value, Error> {
    let count = times(render, args)?;
    let block = args.block()?;
    let comma = !matches!(args.hash.get("comma"), Some(Value::Bool(false)));
    render.in_frame(true, |render| {
        let mut out = String::new();
        let indexes = (0_u32..).take_while(|&index| f64::from(index) < count);
        render.each(indexes, |render, index| {
            let last = f64::from(index) >= count - 1.0;
            render.set_var("index", Value::Number(index.into()));
            render.set_var("total", Value::Number(count));
            render.set_var("first", Value::Bool(index == 0));
            render.set_var("last", Value::Bool(last));
            let context = render.context();
            push(
                &mut out,
                &render.run(block.program, context, &[])?,
                MAX_OUTPUT,
            )?;
            if comma {
                separate(&mut out, last)?;
            }
            Ok(())
        })?;
        Ok(Value::safe(out))
    })
}
