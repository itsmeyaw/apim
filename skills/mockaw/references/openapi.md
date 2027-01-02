# OpenAPI

```sh
mockaw import --input openapi.yaml --output mock.json --prettify
mockaw start --data openapi.yaml
mockaw export --input mock.json --output openapi.json --prettify
```

`import` reads Swagger 2.0 and OpenAPI 3, JSON or YAML, from a file or URL, and writes an
Environment File with a Route for each operation. `start` also takes a specification directly.
`$ref` to other files and URLs is followed unless `--disable-external-refs`.

**`import` overwrites the output file without asking**, with any edits in it. Import once, then edit
the Environment File.

## What the Responses hold

Each status code of an operation gives a Response (`default` counts as 200), and the first Response
of a Route is its default. The body is the first of these:

1. the media type's `example`
2. its `examples`: one Response for each `value`, at most 100 of one response (Swagger 2.0: its
   `examples` by media type)
3. the schema's `example`
4. a body made from the schema, for a JSON media type only

`null` counts as an example. Of several media types, the one with the best of these sources is taken,
a JSON one among equals, and sent as `Content-Type`. An example that has `{{` is sent as written, not
run as a Template.

The path of the first `servers.url` (Swagger 2.0: `basePath`) becomes `endpointPrefix`: with
`https://example.com/v1`, call `/v1/users`, not `/users`. `import` says on stderr how many Routes it
wrote and under which prefix. The file has `"hostname": ""`, so its server listens on every network
interface: set `"127.0.0.1"`, or start with `--hostname 127.0.0.1`.

`import` and `start` warn on stderr, one line for each kind: Responses with an empty body although
the specification describes one; examples with `externalValue`, which is not fetched; examples
without a value; examples over the 100; other media types with examples; and status codes that are
not a number, such as `2XX`. Over MCP, `get_mock` and `start_mock` give them as `warnings`. Read
these lines, then add what is missing to the Environment File.

## Choose between the Responses

Imported Responses have no Rules, so only the default one is given. Add Rules to the others (see
`mockaw skill rules`), or set `responseMode`.

After editing, run `mockaw validate --strict --data mock.json`.

## Export

`export` writes OpenAPI 3 as JSON, or YAML with `--format yaml`. It keeps paths, methods, statuses
(the last Response of each) and headers, but not Rules, Templates that give JSON, latency or most of
a specification you imported before. Each `example` holds:

- for a media type that is not JSON: the body text as it is
- for a JSON one: the body, as a string when it is an object or array and templating is on. A body
  that does not parse as JSON becomes `{}`, or stays as text with templating off.
- for a body from a file or Data Bucket: `{}`
