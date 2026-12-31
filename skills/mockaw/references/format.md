# The Environment File

One JSON object. `mockaw init mock.json` writes a complete example to copy from.
`mockaw validate --strict --data mock.json` checks a file; `mockaw skill schema` prints the JSON
Schema.

All properties below have to be there, except `tlsOptions` and a Callback reference's `latency`.
Properties that are not listed are kept and ignored, so a typo does nothing; `--strict` reports it.
Every `uuid` is a UUID, and no two are the same. Times are in milliseconds.

## Environment (the whole file)

| Property | Value |
| --- | --- |
| `uuid` | UUID |
| `lastMigration` | `33`, the version of the format. A file without it is not served |
| `name` | text, also names the log file |
| `endpointPrefix` | put before every Route path, without slashes: `api/v1` |
| `latency` | added to every answer |
| `port` | 0 to 65535; 0 takes a free port |
| `hostname` | address to listen on. `""` is every interface; use `127.0.0.1` for this computer only |
| `routes` | list of Routes |
| `folders` | list of Folders, which only group Routes |
| `rootChildren` | the order Routes are tried: `{ "type": …, "uuid": … }`, `type` being `route` or `folder` |
| `headers` | list of headers sent with every Route's answer, each `{ "key": …, "value": … }`: the name in `key`, the text in `value` |
| `cors` | `true` answers browsers' `OPTIONS` preflights |
| `data` | list of Data Buckets |
| `callbacks` | list of Callbacks |
| `proxyMode` | `true` forwards what no Route answers |
| `proxyHost` | where to, such as `https://api.example.com` |
| `proxyRemovePrefix` | `true` forwards without `endpointPrefix` |
| `proxyReqHeaders`, `proxyResHeaders` | headers added to forwarded requests and their answers |
| `tlsOptions` | `enabled`, `type` (`CERT` or `PFX`), `pfxPath`, `certPath`, `keyPath`, `caPath`, `passphrase` |

## Route

| Property | Value |
| --- | --- |
| `uuid` | UUID, listed in `rootChildren` or a Folder |
| `type` | `http`, `crud` (see `mockaw skill data`) or `ws` (WebSocket) |
| `method` | `get`, `post`, `put`, `patch`, `delete`, `head`, `options`, `all`, `propfind`, `proppatch`, `move`, `copy`, `mkcol`, `lock` or `unlock`; `""` for `crud` and `ws` |
| `endpoint` | the path without a leading slash: `users`, `users/:id`, `files/*`, `a{/:b}` (optional part); not `{id}`, which OpenAPI writes for `:id`; never a query string, which a Rule on `query` matches |
| `responses` | list of Responses. A Route without one is not served |
| `responseMode` | `null` (Rules), `RANDOM`, `SEQUENTIAL`, `DISABLE_RULES` or `FALLBACK` (see `mockaw skill rules`) |
| `documentation` | text |
| `streamingMode` | `null` for an ordinary answer; `UNICAST` or `BROADCAST` streams the Responses |
| `streamingInterval` | time between streamed messages |

The first Route that matches method and path answers, so list `users/me` before `users/:id`.
A `HEAD` request needs its own Route.

## Response

| Property | Value |
| --- | --- |
| `uuid` | UUID |
| `statusCode` | 100 to 999 |
| `label` | a note for people |
| `headers` | `{ "key": …, "value": … }`; a value may be a Template |
| `bodyType` | `INLINE` (use `body`), `DATABUCKET` (use `databucketID`) or `FILE` (use `filePath`) |
| `body` | text, usually JSON as a string; a Template (see `mockaw skill templates`) |
| `databucketID` | the `id` of a Data Bucket, or `""` |
| `filePath` | relative to the Environment File, or `""` |
| `sendFileAsBody` | `false` sends the file as a download |
| `disableTemplating` | `true` sends `body` or the file as written |
| `fallbackTo404` | `true` answers 404 with `body` when the file is missing |
| `latency` | wait before this answer |
| `default` | `true` on the Response to give when no Rules hold |
| `rules` | list of Rules (see `mockaw skill rules`) |
| `rulesOperator` | `OR`: one Rule is enough; `AND`: all of them |
| `crudKey` | the property that identifies an item of a CRUD Route, usually `id`; not empty |
| `callbacks` | `{ "uuid": <Callback>, "latency": 0 }`: requests to send after this answer |

A Rule has `target`, `modifier`, `value`, `invert` (`true` or `false`) and `operator`; all their
values are in `mockaw skill rules`.

## Data Bucket

| Property | Value |
| --- | --- |
| `uuid` | UUID |
| `id` | short name that `databucketID` and Templates use, such as `users` |
| `name` | text |
| `documentation` | text |
| `value` | text: the data, usually JSON as a string; may be a Template |

## Folder

| Property | Value |
| --- | --- |
| `uuid` | UUID, listed in `rootChildren` or another Folder |
| `name` | text |
| `children` | like `rootChildren` |

## Callback

A request the server sends after an answer.

| Property | Value |
| --- | --- |
| `uuid` | UUID, which Responses refer to |
| `id` | short name that Templates use |
| `name` | text, not empty |
| `documentation` | text |
| `method` | `get`, `post`, `put`, `patch`, `delete`, `head`, `options`, `propfind`, `proppatch`, `move`, `copy`, `mkcol`, `lock` or `unlock` |
| `uri` | where to; a Template |
| `headers` | `{ "key": …, "value": … }` |
| `bodyType` | `INLINE`, `DATABUCKET` or `FILE` |
| `body`, `databucketID`, `filePath` | as in a Response |
| `sendFileAsBody` | `true` sends the file as the body, `false` as a form upload |
