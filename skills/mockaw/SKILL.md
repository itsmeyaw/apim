---
name: mockaw
description: Make, run and check a mock HTTP API with the mockaw command. Use when you need a fake or stub HTTP server, have to write, change or debug a Mockoon Environment File, or want to see which requests an application sends.
---

# Mockaw

`mockaw` serves a mock HTTP API that one JSON file describes: the Environment File, in the format of
Mockoon. A **Route** is a method and path. Its **Responses** are the answers it can give. **Rules**
on a Response choose it. A **Data Bucket** is data kept in memory while the server runs.

This is the overview. `mockaw skill <topic>` prints the details; read the topic before you write
what it covers. `mockaw <command> --help` lists every flag.

## Over MCP

With the tools of `mockaw mcp` you need no shell. `get_guide` with `topic` gives what
`mockaw skill <topic>` prints. In place of the commands below:

| To | Use the tool |
|---|---|
| make a mock file with the example of `init` | `create_mock` |
| find a mock file, and read it | `list_mocks`, `get_mock` |
| start it (an OpenAPI file too), see what runs, stop it | `start_mock`, `list_running_mocks`, `stop_mock` |
| see what arrived | `get_requests` (these mocks have no Admin API) |
| start over | `reset_mock` |
| change a Response, or add a Route with `add: true` | `set_response` |

`set_response` saves and the running mock answers that way at once. It refuses what
`validate --strict` would newly report; `start_mock` lists what it reports of the file. No tool adds a
Response to a Route, or changes Rules or Data Buckets: edit the file for that, or ask the user to.

## The loop

1. Make: `mockaw init mock.json` writes a working example: a list, one item with a 404, a POST with
   a 422 and a CRUD Route that refuses a wrong body. Change it. Or start from a specification:
   `mockaw import --input openapi.yaml --output mock.json`
2. Check: `mockaw validate --strict --data mock.json` (exit 0 is good, 2 is not). `start` does not
   refuse a file with problems; it only says on stderr how many there are.
3. Start, in the background, and wait until it is ready:

```sh
mockaw start --data mock.json --port 3000 --hostname 127.0.0.1 --log-transaction \
  --admin-api-token secret > mock.log 2>&1 &
pid=$!
until grep -q 'Server started on port' mock.log; do kill -0 $pid || { cat mock.log; break; }; sleep 0.2; done
```

4. Call it: `curl -i http://127.0.0.1:3000/users`
5. See what arrived, oldest first:
   `curl -H 'Authorization: Bearer secret' 'http://127.0.0.1:3000/mockoon-admin/logs?limit=1000'`
6. Change the file, check it, and start again (or start with `--watch`).
7. Stop: `kill $pid`

## The smallest file that works

Every property below has to be there. `uuid` values are UUIDs, different from each other.
`rootChildren` lists the Routes in the order they are tried.

```json
{
  "uuid": "8d1f4c2a-3b7e-4a19-9c55-0e6a2f9b1d34", "lastMigration": 33, "name": "Small",
  "endpointPrefix": "", "latency": 0, "port": 3000, "hostname": "127.0.0.1", "cors": true,
  "proxyMode": false, "proxyHost": "", "proxyRemovePrefix": false,
  "headers": [{ "key": "Content-Type", "value": "application/json" }],
  "proxyReqHeaders": [], "proxyResHeaders": [], "folders": [], "data": [], "callbacks": [],
  "rootChildren": [{ "type": "route", "uuid": "c0a8a1de-55b4-4f0e-8a3c-7d2b91e64f10" }],
  "routes": [{
    "uuid": "c0a8a1de-55b4-4f0e-8a3c-7d2b91e64f10", "type": "http", "documentation": "",
    "method": "get", "endpoint": "hello",
    "responseMode": null, "streamingMode": null, "streamingInterval": 0,
    "responses": [{
      "uuid": "5e3b7f91-2c4d-4b8a-b1f6-9a0c8d7e6f52", "default": true, "label": "",
      "statusCode": 200, "latency": 0, "headers": [], "rules": [], "rulesOperator": "OR",
      "bodyType": "INLINE", "body": "{ \"hello\": \"world\" }", "filePath": "",
      "databucketID": "", "crudKey": "id", "sendFileAsBody": false, "disableTemplating": false,
      "fallbackTo404": false, "callbacks": []
    }]
  }]
}
```

## Mistakes to avoid

- **A path parameter is `:id`, not `{id}`** as in OpenAPI.
- **Storing data needs a CRUD Route**: `"type": "crud"`, `"method": ""`, and a Response with
  `"bodyType": "DATABUCKET"` and the Data Bucket's `id` in `databucketID`. A `post` Route of type
  `http` answers but stores nothing. See `mockaw skill data`.
- **Which Response answers**: the first one in the list whose Rules hold. If none does, the one with
  `"default": true`, or else the first. Set `default` on your success Response.
- **Send `Content-Type: application/json`.** `curl -d` alone sends a form, so no property of your
  JSON is found.
- **A body that is not JSON passes a `null` Rule**: `{bad` is not caught by "`name` is missing" and
  gets the default Response. `mockaw skill rules` shows a check that catches it.
- **A failing Template is not a failing request**: the answer keeps its status (often 200) and the
  body says `Error while serving the content: …`. Look at bodies, not only statuses.
- **Quotes in JSON**: write `{{body 'name' '' true}}` for a value from the request: without `true` a
  `"` in it breaks the JSON. Other helpers escape as HTML; use `{{{ }}}` for them.
- **Latency**: `latency` in milliseconds, on a Response, or on the file for every Route. They add up.
- **Random failures**: `"responseMode": "RANDOM"` picks any Response of the Route, each as likely.
  For one that repeats use `"SEQUENTIAL"`. See `mockaw skill rules`.
- **Edits do nothing without `--watch`.** With `--watch` the file is loaded again within 2 seconds,
  and data and counters start over.
- **`--port 0`** picks a free port, and the log line `Server started on port N` names it. With
  `--watch` too, each change takes a new port, so give a fixed one then.
- **Bodies are only in the log with `-t`** (`--log-transaction`).
- **The Admin API's log list** starts with the oldest request and holds 10. Ask for `?limit=1000`.
- **It listens on every network interface** unless `hostname` is set. Keep `"127.0.0.1"`.
- **No `Content-Type` header** in the file or Response means the answer is `text/html`.
- **`import` overwrites its output file**, with your edits in it.

## Topics

- `mockaw skill format` — every property of the file and its allowed values
- `mockaw skill rules` — response modes and Rules: 404, 422, authorisation, random failures
- `mockaw skill templates` — values from the request and fake data; all helper names
- `mockaw skill data` — Data Buckets and CRUD Routes
- `mockaw skill testing` — free port, readiness, reading requests, reset, stop, CI
- `mockaw skill openapi` — import from and export to OpenAPI
- `mockaw skill schema` — JSON Schema (draft-07) of the file, for `jq` or an editor
