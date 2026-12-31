# Match Mockoon's behaviour without a JavaScript engine

A mock server is compatible when the same request gets the same status, headers and body as in Mockoon, apart from a published list of known differences. Mockoon relies on JavaScript for regular expressions, JSONPath filters and generated fake data. We match the first two with Rust code instead of embedding a JavaScript engine, because an engine adds download size and memory use, which this project exists to reduce.

## Consequences

- Generated fake data uses the same helper names but gives different values. A seed repeats results in this app only.
- Version 1 has English fake data. Other locales use English and show a warning.
- Mockoon's MIT-licensed tests are the reference for expected behaviour. Anything we derive from them carries Mockoon's licence notice.
