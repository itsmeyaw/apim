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

## Where bodies come from

For each response, the first of:

1. the media type's `example`
2. its `examples`: one Response for each, the first the default (Swagger 2.0: `examples` by media
   type)
3. the schema's `example`
4. a body made from the schema

An example that has `{{` is sent as written, not run as a Template. `import` and `start` say on
stderr how many Responses have an empty body although the specification describes one, and what was
left out, such as `externalValue`.

## Choose between the Responses

Imported Responses have no Rules, so only the default one is given. Add Rules to the others (see
`mockaw skill rules`), or set `responseMode`.

After editing, run `mockaw validate --strict --data mock.json`.

`export` writes OpenAPI 3 as JSON, or YAML with `--format yaml`. It keeps paths, methods, statuses
and headers, but not Rules, Templates, latency or most of a specification you imported before.
