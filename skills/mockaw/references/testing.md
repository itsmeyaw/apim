# Testing against a mock

## Start

```sh
mockaw start --data mock.json --port 0 --hostname 127.0.0.1 --log-transaction \
  --disable-log-to-file --admin-api-token secret > mock.log 2>&1 &
pid=$!
until grep -q 'Server started on port' mock.log; do
  kill -0 $pid 2>/dev/null || { cat mock.log; exit 1; }
  sleep 0.2
done
port=$(grep -o 'Server started on port [0-9]*' mock.log | tail -n 1 | grep -o '[0-9]*$')
```

- `start` runs until it is stopped, so run it in the background.
- It is ready when it logs `Server started on port N`. If it cannot start, the process ends.
- `--port 0` takes a free port, so tests can run side by side. `--port` and `--hostname` override
  the file.
- The log is JSON lines on stdout, and in `~/.mockaw/logs/` unless `--disable-log-to-file` (`-X`).
- `--log-transaction` (`-t`) logs each request and answer with headers and bodies.
- `--watch` (`-w`) loads the file again after a change. With `--port 0` that takes a new port.
- `--repair` repairs a file that is too old or damaged, instead of asking.

## Read the requests

The Admin API is at `/mockoon-admin` on the same port. It needs the token: the one given with
`--admin-api-token` or `MOCKAW_ADMIN_API_TOKEN`, or else the one `start` logs. Whoever has it can
replace the whole mock and so read files, so a token such as `secret` is only for `127.0.0.1`.

```sh
auth='Authorization: Bearer secret'
curl -s -H "$auth" "http://127.0.0.1:$port/mockoon-admin/logs?limit=1000"
```

The list is **oldest first**, 10 entries unless `limit` says more; `page=2` gives the next ones.
An entry:

```
{ "request": { "method": "post", "urlPath": "/users", "route": "/users", "query": "",
    "headers": [{ "key": "content-type", "value": "application/json" }], "body": "{…}" },
  "response": { "statusCode": 201, "headers": [], "body": "{…}" },
  "timestampMs": 1798761599999 }
```

The last POST body: `… | jq -r '[.[] | select(.request.method == "post")] | last.request.body'`

Tokens in headers show as `[REDACTED]`.

## Reset, change, stop

All with the `Authorization` header:

| Request | Does |
| --- | --- |
| `POST /mockoon-admin/state/purge` | as after a start: data, counters, variables and the request list |
| `POST /mockoon-admin/logs/purge` | empties the request list |
| `POST /mockoon-admin/data-buckets/purge` | Data Buckets as at the start |
| `GET /mockoon-admin/data-buckets` and `/data-buckets/<id>` | the Data Buckets and what they hold |
| `PUT /mockoon-admin/environment` | serves the whole file sent as the body (`Content-Type: application/json`), on the same port, without writing it |

Stop with `kill $pid` (Ctrl+C in a terminal). `--disable-admin-api` turns the Admin API off.

## In CI

`mockaw validate --strict --data mock.json` exits 2 on a mistake; `--json` prints one JSON document
with `valid` and, for each file, the `path`, `kind` and `message` of each problem.
