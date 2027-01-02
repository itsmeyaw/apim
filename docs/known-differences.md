# Known differences from Mockoon

## Environment Files

- Properties we do not know are kept when a file is saved. Mockoon removes them. This includes
  obsolete properties left in a damaged old file.
- A UUID used twice is renewed for the second holder, and references stay with the first. The
  Mockoon app moves them to the second one; the Mockoon CLI keeps the duplicate.
- Each Data Bucket or Callback without an `id` gets its own. Mockoon gives all of them the same one.
- A number with a fraction, such as a latency of `1.5`, is cut to a whole number.
- A Response's reference to a Callback with an unusable `latency` is kept with a latency of 0.
  Mockoon removes the reference.
- Files are always saved indented with two spaces. The Mockoon app can also save them on one line.
- A `lastMigration` that is not a number counts as missing.
- JSON that is not an object is refused. Mockoon replaces it with an empty Environment.
- A file that is not valid UTF-8 is refused. Mockoon replaces the bad bytes. So is a string with half
  of a UTF-16 surrogate pair (a lone `\ud800`), which Mockoon accepts.
- A damaged old file is upgraded as far as possible. When one of Mockoon's migrations fails, Mockoon
  skips all the ones after it.

## `validate`

- A file from a newer format version is invalid. Mockoon calls it valid.
- Colours are only used on a terminal.
- Help and usage error texts are our own.

## Extensions of the command line

Mockoon has none of these. Without the new flags, `validate` writes what it did to stdout and exits
as it did; a failure adds one line to stderr that names `mockaw skill format`. For an OpenAPI file it
says that it is one and to run `import` first, where Mockoon lists the properties it lacks.

- `mockaw skill` prints a guide for coding agents, and `mockaw skill schema` a JSON Schema of the
  Environment File.
- `mockaw init` writes a small Environment File to start from.
- `validate --strict` also reports unknown properties; Route paths that cannot be served, that read
  like a query string (`users?page=1`) or that have a segment such as `{id}`; statuses and headers
  that cannot be sent; Templates that do not parse or call a helper that does not exist; Data Buckets that start like JSON and do not parse;
  references to Data Buckets, Callbacks, Routes and Folders that are not there; and UUIDs that two
  Routes, Folders or Callbacks share.
- `start` says on stderr, in one line, how many problems `validate --strict` finds in its
  Environment Files of the newest format, and the command that lists them. It starts all the same,
  and writes nothing else to stdout or to its log file.
- `import` says on stderr how many Routes it wrote and under which prefix.
- `start`, `import` and `export` say on stderr which invalid values of an Environment File they
  replaced, such as a port that is not a number: the first ten, and how many more. What was missing
  is counted in one line.
- An Environment File is told from its content, whatever its name ends in. Mockoon reads a `.yaml` or
  `.yml` file as a specification only, and tries every file as a specification first.
- `validate --json` prints the result as one JSON document, and goes on to the next file
  when one cannot be read. A path given to `validate` has to be valid UTF-8.

## Serving

- An invalid Route path is reported once, when the server starts. Mockoon reports it at each request
  that reaches the Route.
- A request for `//` is answered. Mockoon's server crashes on it.
- A request target with a raw `<`, `>` or `\` is refused with 400. Mockoon accepts it.
- A request head may hold at most 100 headers (and, as in Node, 16 KiB).
- Response header names are sent in title case, such as `X-Api-Key`, not as they are written.
- A response status from 100 to 199 cannot be sent; the request gets a 500.
- A conditional request is not answered with 304 because of an `ETag` or `Last-Modified` header of
  the Response.
- A `Content-Type` without a slash, such as `json`, is sent as written. Mockoon expands it.
- A stopped server gives requests in progress up to a second to finish. Mockoon cuts them off.
- A Mock Server holds at most 1,024 connections open at once, WebSocket ones included. Further
  clients wait until one closes. Mockoon has no limit.

## Rules and response modes

- Regular expressions, in Rules, `jsonPath` and JSON Schemas, are limited: a pattern of 2,000
  characters, a text of 1 MiB (64 KiB for a pattern with a lookaround or backreference), a million
  backtracks and half a second. A Rule past a limit is not fulfilled, inverted or not, and an error
  is reported. The time is checked between searches: one with a lookaround or backreference can
  take about 2 s, while other requests go on. Mockoon has no limits and can stall.
- `valid_json_schema` is checked by our own draft-07 validator, which follows the Ajv setup of
  Mockoon. A `$ref` must point inside the schema with `#/...`; `$id`, anchors and other files are not
  followed, and such a schema is never valid. A schema may nest 64 deep, and one check applies at
  most 200,000 schemas.
- The text after `Invalid regular expression: /…/:` is our own.

## Data Buckets and CRUD Routes

- A Data Bucket that reads the request is rendered when something first uses it. Mockoon renders it
  at the first request of a Route that names it, so a Data Bucket read only by another one may hold
  the values of an earlier request there.
- Requests are answered in parallel. Each change of a Data Bucket is whole, and a Template that calls
  `setData` runs without another change in between.
- A new item's id is left out where it cannot be set, such as `data.id` of an item whose `data` is
  text. Mockoon's process ends.
- A `setData` path may set an array index up to 100,000 past the end, and a value may nest 200 deep.
- A Data Bucket body may be up to 512 MiB, about as much as Mockoon can write.
- A list in which some items lack the property to `sort` by comes out as from Mockoon up to 64
  items; longer ones may differ in order.
- A Data Bucket that is not JSON is served as text, and one whose JSON nests deeper than 128 levels
  counts as not JSON.

## File bodies

- A file that is a Template may hold at most 32 MiB; a larger one needs templating disabled. Mockoon
  has no limit. Other files are sent in parts and may be of any size.
- A pipe, a device or a folder is not opened; it counts as a file that cannot be read.
- The text after `Error while serving the file content:` is our own.
- A file that becomes shorter while it is sent ends the connection, without a report.

## WebSocket Routes

- `baseUrl` gives the address with its port once. Mockoon writes `localhost:3000:3000`.
- `urlParam`, `urlParams` and `params` Rules work when the Environment has a prefix. Mockoon finds no
  parameter then.
- Header names in Rules and the `header` helper may be written in any case. Mockoon needs lower case.
- A query such as `a[b]=1` is read as on an HTTP Route. Mockoon keeps `a[b]` as the name.
- A `templating` Rule, and a Rule's path, see the message. Mockoon fills them from the upgrade
  request alone.
- A stopped server closes each connection with code 1001, and a Route that is changed or disabled
  while it runs with 1012. Mockoon cuts the connections.
- A client is pinged every 30 seconds. One that sends nothing back until the next ping, or takes no
  message for a minute, is dropped. Mockoon keeps it.
- A client that reads too slowly gets fewer messages of a streaming Route: the ticks it misses on a
  `UNICAST` Route are not made up for, and on a `BROADCAST` Route it misses messages once it is 16
  behind. While 64 replies, or replies to 16 MiB of messages, wait for their latency, no more
  messages are read. Mockoon queues without limit.
- A message larger than `--max-request-body-size` closes the connection with code 1009. Mockoon's
  limit is always 100 MiB.
- A `BROADCAST` Route pauses while it has no client and then goes on; the next message is made for
  the request of the first new client. Mockoon keeps running, for the first client it ever had.
- A file is sent to every client of a `BROADCAST` Route. Mockoon sends it to the first one only.
- A file may be at most 32 MiB, templated or not.
- A WebSocket upgrade on a server without a WebSocket Route is answered as an ordinary request.
  Mockoon closes the connection without an answer.

## HTTP streaming Routes

Mockoon has none: it ignores `streamingMode` on an HTTP Route. Mockaw streams it.

- The request picks a Response as on any HTTP Route. That gives the status, the headers and the
  latency. The head is sent without `Content-Length`.
- Then every `streamingInterval` (at least 10 ms) a Response is picked as for a streaming WebSocket
  Route, and its body is sent as one chunk, exactly as written. Server-sent events need
  `Content-Type: text/event-stream` and bodies such as `data: x` followed by an empty line.
- `UNICAST` gives each client its own chunks, `BROADCAST` sends all clients the same ones.
- The stream ends when the client leaves, the Mock Server stops or the Route changes.
- The Transaction is kept when the stream ends, with the first 1 MiB that was sent.
- A client that reads nothing stays connected; no more chunks are made for it meanwhile.
- A file is sent as text. A CRUD Route does not stream.
- Callbacks are those of the Response that gave the head, sent when it is.

## TLS

- Without a certificate of its own, an Environment gets a self-signed certificate made on this
  computer for `localhost`, `127.0.0.1` and `::1`. Mockoon ships one certificate and private key that
  every installation shares. Ours is kept in `~/.mockaw/tls/`: trust `certificate.pem` there once. It
  is made again after 825 days, or at each start when the folder cannot be written.
- TLS 1.2 and 1.3 are offered with forward secrecy and AEAD ciphers only. Node also offers older
  cipher suites.
- A private key must be RSA of 2048 to 4096 bits, ECDSA P-256 or P-384, or Ed25519.
- PFX files with the old RC2 or 3DES encryption are opened. Node needs an OpenSSL option for RC2.
  Other old algorithms, such as RC4, are refused.

## Proxy Mode

- Headers that belong to one connection are not passed on, in either direction: `Connection` and
  those it names, `Keep-Alive`, `Proxy-Authenticate`, `Proxy-Authorization`, `Proxy-Connection`,
  `TE`, `Trailer`, `Transfer-Encoding` and `Upgrade`. Mockoon passes most of them on. A WebSocket
  upgrade that no Route takes reaches the proxy host as a plain request; Mockoon does not forward it.
- A `Set-Cookie` proxy response header is added to the target's cookies. Mockoon replaces them with
  it, unless its name is written in lower case.
- `Content-Length` and `Transfer-Encoding` proxy headers are ignored.
- The Environment's prefix is removed only as whole path segments, and is not read as a pattern:
  with the prefix `api`, `/apiary` is forwarded unchanged. Mockoon forwards `ary`.
- `//` in a query is forwarded as it is. Mockoon makes it `/`.
- A query in the proxy host's URL is ignored. Mockoon mangles the forwarded path with it.
- A proxy host that is not an `http` or `https` URL is reported when the server starts.
- A user name and password in the proxy host's URL are shown as `[REDACTED]` in the error answer,
  the log and the Transactions. Mockoon writes them out.
- Bodies are streamed. The target may see the start of a chunked body that then turns out to be
  over the size limit.
- Connections to the proxy host are reused for up to 4 idle seconds. Mockoon closes each one.
- Certificates, when checked, are checked against the system's (or `SSL_CERT_FILE`), not Node's
  list, and `NODE_EXTRA_CA_CERTS` is not read. TLS 1.0 and 1.1 are not supported.
- The text after `An error occurred while trying to proxy to …:` is our own.

## Callbacks

- At most 1,024 Callbacks of one Mock Server wait or are being sent, and their bodies together
  hold at most 64 MiB. One that does not fit is not sent and is reported. Mockoon has no limit.
- A Callback that is not answered within 60 seconds fails. Node's `fetch` waits 300 seconds.
- Stopping or restarting a Mock Server drops the Callbacks that have not finished.
- A file is read up to 32 MiB. A file sent as the body that is no Template is sent byte for byte;
  Mockoon reads it as UTF-8, which damages a binary file.
- Callback files obey the allowed folders, as file bodies do.
- A relative URL to a server that listens on every interface goes to the loopback address.
- `status` in a Callback's Template does nothing. In Mockoon it can change the status of the
  Response that is being sent.
- A request that has reached the depth limit is only reported when its Response has Callbacks.
  Mockoon reports it for every Response.
- Callbacks without a `User-Agent` are sent as `mockaw`, and no `Accept-Encoding` is sent, so
  targets answer uncompressed unless they compress anyway.
- A header that HTTP cannot carry is left out; in Mockoon the whole Callback fails.
- A host name with characters that are not ASCII is not converted, so the Callback fails.
- A user name or password in a URL is replaced by `[REDACTED]` in the record and in errors, also if
  it is not escaped or the scheme is missing. An `@` after something that reads as a host is taken
  for a part of the path or query, so `http://first.last:12/x@host` and `http://name/x@host` are
  shown whole, and `http://u:p@s.s/w@host` as `http://[REDACTED]@s.s/w@host`.
- The recorded request headers are those sent. Mockoon leaves out the ones `fetch` adds.
- Only the first 64 KiB of the answer are kept, as for other Transactions.

## Transactions and the Admin API

- 1,000 Transactions are kept for each Environment, not 100. `--max-transaction-logs 0` keeps none;
  Mockoon then keeps them all.
- Each body is cut to 64 KiB, in the Admin API, the event stream and `--log-transaction`. A cut body
  has `"truncated": true` next to it. Mockoon keeps bodies whole.
- A compressed response body that cannot be decompressed is shown as it is.
- A Transaction is recorded when its answer is ready, not once it has been sent; for a forwarded
  request, when the target's answer ends. `urlPath` is the path as received; Mockoon resolves `.`
  and `..` in it.
- A forwarded request body is `"truncated": true` if the target's answer ended before it was all
  sent.
- With the Admin API on, Proxy Mode forwards nothing under `/mockoon-admin`, so its token does not
  leave the Mock Server. This includes other spellings that the target could read as such a path:
  `//mockoon-admin/logs`, `/%6dockoon-admin/logs` or `/x/../mockoon-admin/logs`. A Route may take
  them, else the answer is 404. Mockoon forwards these, and paths there that it does not know. The
  path is checked as it was sent: if the prefix `api` is removed, `/api/mockoon-admin/logs` asks for
  the target's own Admin API and is forwarded, with any token that the client put in it.
- A reader of the event stream gets the kept Transactions on its own connection only; Mockoon sends
  them again to every open stream. A reader that falls more than 1,024 Transactions behind misses
  some.
- Global variables set here have the same limits as those a Template sets; over them is a 400.
- A new reader of the event stream is told the current state of the Data Buckets once. Mockoon sends
  it every `data-bucket-processed` event since the start.
- `PUT /mockoon-admin/environment` also upgrades an Environment from an older format version.

## Templates

Templates are read by our own engine, which follows handlebars.js 4.7.10 and Mockoon's helpers.

- Partials and decorators fail.
- The text of a Template error differs, such as that of `Parse error on line N: …`. So does that of a
  request body that cannot be parsed.
- Random values (`int`, `uuid`, `oneOf`, …) are not those Node would give.
- `faker` follows faker.js 9.9.0 with its own generators. Values have the same kind and form, not the
  same content, also with the same seed. Each word list holds at most 100 of faker.js's entries.
- Fake data is English only. `--faker-locale` takes Mockoon's locales; any other than `en` gives
  English and one warning.
- A seed (`--faker-seed`) covers `faker`, its shortcuts, the other random helpers and the `RANDOM`
  response mode, which Mockoon's seed does not. Random latency is not covered. The same
  requests, one after another, get the same values after every start of a Mock Server. Requests that
  arrive at the same time may get each other's values. Dates relative to now move with the clock;
  give `refDate` to fix them.
- `helpers.maybe` and `helpers.multiple` give nothing, as they need a JavaScript function.
- `helpers.fromRegExp` takes a text with `[...]`, `.`, `{n}`, `{n,m}`, `?`, `*` and `+`. It does not
  read flags, groups or `|`.
- One `faker` call may ask for up to 1,000,000 items.
- A Template is limited: 100 blocks and subexpressions inside each other, values 200 levels deep,
  2,000,000 steps, 32 MiB of output and 256 MiB of work. Within them the slowest Template found,
  one that shuffles a long list again and again, takes about 20 s; other requests go on meanwhile.
  Mockoon has no limits.
- A Mock Server holds up to 10,000 global variables, 16 MiB altogether.
- Data Buckets that read the request can read each other 4 deep.
- `jsonPath` and `jmesPath` take up to 1,000 characters and look at up to 1,000,000 values. A
  `jsonPath` filter compares and matches only; it runs no other script, and the `^`, `~` and `@type()`
  operators of `jsonpath-plus` find nothing.
- Dates are read as ISO 8601, RFC 2822 and a few other common forms. Other text is an invalid date,
  where Node may still guess one. Local time comes from the system's time zone data.
- Years after 9999 and before -9999 are invalid dates.
- In a request body, a multipart field name may have 32 parts and XML may nest 100 elements.
- The fields `a[k]` and `a` in turn, in a query string or a form, nest one level deeper at each `a`,
  but at most five times, and the value of each further `a` is then added to the outermost object under
  a number; Mockoon nests them once at most.

## `start`

- Logs name the app `mockaw-server`, and log files are in `~/.mockaw/logs/`.
- With `--watch`, a file that cannot be loaded is reported and the server keeps running. So is one
  that cannot be served, such as for a port in use: the content before it is served again. Mockoon
  exits.
- A new log file, and the folder made for it, can be read by their owner only.
- The token for data URLs is read from `MOCKAW_TOKEN`, or else from `MOCKOON_PRO_TOKEN`.
- Cloud features and their flags are left out.
- A file that needs repair is only asked about when stdin is a terminal. Otherwise `start` fails at
  once and names `--repair`. Mockoon asks and waits for the answer.

## OpenAPI import

- `$ref` also follows references to other files (`.json`, `.yaml`, `.yml`), relative to the file
  that has them. Mockoon leaves them unresolved. Only files under the folder of the specification are
  read, and a file that cannot be read fails the import. `--disable-external-refs` turns this off
  too. Files loaded with an absolute path follow the same rules.
- One import loads at most 100 MiB and 1000 documents, the specification included, and takes at
  most 120 s to load them. A `$ref` past one of these limits fails the import. A specification
  without such a `$ref` is not measured: a file has no size limit, a URL stays at 100 MiB and 60 s.
  Mockoon has no limits.
- A relative `$ref` in a specification read from a URL is fetched relative to that URL. No local
  file is read for it. Mockoon looks on disk.
- `#/...` inside a referenced document points into that document. Mockoon looks in the
  specification.
- `~1` and `~0` in a `$ref` mean `/` and `~`.
- A specification whose references describe more than about 128 MiB of example bodies, or that is
  nested deeper than 2000 levels, is refused.
- A missing `info`, `responses` or server variable is not an error. A specification without `paths`
  is refused with a message.
- A response header whose example is not text is written as JSON.
- A Swagger `host` port outside 1 to 65535 is ignored.
- A `.` or `..` in a server URL's path is kept.
- An unquoted `0b1` in YAML is a number. Mockoon reads it as text.
- Examples become the bodies, an explicit `null` too. A body is the media type's `example`; else there is one Response for
  each of its `examples`, the first being the default; else the schema's `example`; else one is
  generated from the schema. Mockoon drops `example`, puts a generated Response before those of
  `examples` and keeps an `externalValue` as an empty Response. We do not fetch it.
- An example that is JSON, or JSON written as a string, is indented JSON; other text stays as it is.
  The body is taken from the media type with the best of these sources, a JSON one among equals,
  and sent with its `Content-Type`; none is generated from a schema of another type. Mockoon uses
  the JSON one only.
- A `{{` of an example is sent as written: the Response has templating off, or in a generated body
  and in a header it is written `\{{`. Mockoon runs it as a Template.
- A Swagger 2 response's `examples` are sent with their media type as `Content-Type`, and are read
  whatever `produces` says. A specification without `produces` or `consumes` is read as JSON.
- One response of a specification gives at most 100 of its `examples`; the rest are left out and
  counted in a warning. Mockoon takes them all.
- `import` and `start` say on stderr which Responses have an empty body although the specification
  describes one, and which examples and status codes were left out. The result of an `mcp` tool says
  so as well.
- The app says in a notice above the Environment what an import or reimport left out.

## OpenAPI export

- YAML is not folded: long lines stay long. The values are the same.
- The `example` of a Response holds its body itself where that is what is sent: for a media type
  that is not JSON, the text; with templating off, the JSON value, or the text if it is no JSON; and
  the value of a JSON body without `{{` that is not an object or array. Mockoon writes the text of a
  body that parses as JSON and `{}` for any other, so such bodies come back changed.

## OpenAPI reimport

- A Response added to an existing Route is never its Default Response. The Mockoon app can leave a
  Route with two.
- The app lists what is new and adds all of it or nothing. Single Routes and Responses cannot be
  left out. The list cannot be undone once added.

## `import` and `export`

- An Environment File without `lastMigration` is refused. Mockoon asks whether to repair it.
- The output file is replaced only once it is completely written, and a read-only file is refused.
- Help and error texts are our own.

## `mcp`

- Only the app's data folder (`id.itsmeyaw.mockaw`) and the folders given with `--data-dir` are
  read or written. Mockoon reads any path the assistant names. Its storage folder is not searched, and
  `MOCKOON_DATA_DIRS` is not read: pass `--data-dir` instead. The same holds for the TLS files an
  Environment names and the files its Responses send. Links and `..` are followed first.
- `start_mock` takes local files only, not URLs, and refuses a file without `lastMigration`.
  Mockoon repairs it.
- A mock without a hostname listens on `127.0.0.1` only. Mockoon listens on every interface.
- Mocks started this way have no Admin API.
- Mocks started this way send their Callbacks, as Mockoon's do, to any URL the file names. Only
  the files they read are limited to the allowed folders.
- The requests of a mock are logged to `~/.mockaw/logs/` only; errors also go to stderr.
- `start_mock` lists what `validate --strict` reports of the file, and starts it all the same.
  `list_mocks` lists every mock file, marking a UUID that several have, and OpenAPI specifications.
  `create_mock` writes the example of `mockaw init` to a new file.
- There are more tools. `get_mock` gives the content of a mock file, one Route or a summary,
  without the TLS passphrase and the credentials of the proxy URL. `get_requests` gives the newest
  requests a mock received, with secret headers hidden; each mock keeps 100. `reset_mock` puts a
  mock back to how it was at its start and clears its requests. A connection that stays open keeps
  its count of its own messages and replies; a `BROADCAST` Route counts from the start again. `set_response`
  changes one Response in the file, or with `add: true` adds a Route, and the running mock answers
  that way at once.
- `set_response` refuses a change that adds something `validate --strict` reports. What the file
  had before does not stop it.
- `set_response` writes nothing if the file is found changed on disk since it was last read, if its
  path is a link that leads to another file since, if it is from an older version, or if it would
  lose or change something else when saved. A saved file is formatted as the app writes it.
- The app and `set_response` look at a file last just before they replace it. A change by another
  program between that look and the replacing, a very short time, is not noticed and is lost.
- Every tool gives its result as data too (`structuredContent`), says which data with an
  `outputSchema` and has annotations. A long result is cut and says so: it holds about 64 KiB of
  data, sent both as text and as data.
- Ports in messages are the ones really listened on.
- The tool descriptions are our own.
- A tool refuses an argument that it does not have, and names it. `null` for an optional argument
  is the same as leaving it out.
- A message of more than 4 MiB ends the program.
- No tool reads a file over 64 MiB, also not one that a specification refers to, by path or by URL.
  `list_mocks` names those it leaves out.
- On Linux the tools read no file without `/proc`, which tells whether an open file is in the allowed
  folders.
- `get_mock` and `start_mock` say what the import of a specification left out, and which values of
  an Environment File were replaced (`warnings`).
- `get_guide` gives the guide of `mockaw skill`, and the server's `instructions` point to it.
- Cloud tools are left out.

## Docker image

- The image is `ghcr.io/itsmeyaw/mockaw`, tagged with the version. It is not published yet.
- It holds `mockaw`, CA certificates and time zone data. There is no shell, `curl` or `npm`, so a
  health check or a script that needs one of them does not work.
- It runs as user 65532. Mockoon's runs as a user named `mockoon`.

## `dockerize`

- A space or another special character in a file name becomes `-`. Mockoon writes a Dockerfile that
  does not build, or means something else.
- Two data files with the same name get `-1`, `-2` and so on. Mockoon writes one over the other.
- A `--data` file is never overwritten with other content; the command fails instead.
- A URL that answers with an error status fails the command. Mockoon saves the error page.
- `COPY` sets the owner of the files, so they can be read whatever their permissions were.

## Desktop app

- A file that is missing or cannot be read stays in the list of open Environments with its error.
  Mockoon drops it from the list.
- What was repaired on open is worded for a person and names the Route and Response:
  `"responseMode" of Route GET /search was not valid, so it is now not set`. `validate` prints
  Mockoon's wording. The notice has the first three; "Show all repairs" lists all of them.
- A failed Callback is told in few words; its tooltip has the message of the server. Logs do not
  repeat it above their list.
- A running Mock Server has a Restart button and a Stop button. Mockoon has one button that becomes
  "restart" only after a change that needs it.
- A disabled Route has an icon that says so, besides being dimmed.
- Icons are Lucide's, not Material's. The monitor of an Environment changes its shape with the state,
  not only its colour, and what needs a look (why it did not start, "Needs restart", "Changed on
  disk") is also said in words. The view tabs have no icons when the window is too narrow for them.
- Environments are reordered with "Move up" and "Move down" in their menu, not by dragging.
- An HTTP Route's streaming is set in the Settings tab of a Response, and that tab says when the
  Route streams.
- Instead of a footer under the Response, a body meant as JSON that is not valid JSON and has no
  Template gets a note that names the Content-Type it is sent with. Bodies above 256 KiB are not
  checked.
- An OpenAPI specification imported in the app follows `$ref`s to other files and URLs. There is no
  switch to turn that off, as `--disable-external-refs` does in the CLI.
- An OpenAPI specification that is dropped on the window, chosen in Open…, given by the system or
  named on the command line is imported: Mockaw asks where to save the new Environment, one
  specification at a time, and the next only when the import before it is done. It gets no entry in the list, and `--start` does not start it. Mockoon
  imports a specification only from its menu.
- While one of Mockaw's dialogs is open, the window takes no dropped files and says so.
- Open files are watched by default. A change by another program is loaded when there are no
  unsaved edits; otherwise, or when the file was deleted or cannot be read, the user chooses, and
  nothing is written before that. Mockoon's watcher is off by default, and its automatic reload
  drops unsaved edits. With watching off, the change is noticed at the next save.
- Mockaw keeps its own copies of Mockoon's Environments. It offers to copy them at the first start
  and from the "⋯" menu, and never writes to Mockoon's files. In a copy, relative paths of body and
  certificate files are made absolute, so that they still point to the files beside Mockoon's. A copy
  whose name is taken gets a number: `name-2.json`.
- New Environments go to `environments/` in the app's data folder, or to the folder chosen in
  Settings. The file dialog still lets the user pick any place.
- The Admin API is off by default. Mockoon has it on. When switched on, it needs the token shown in
  Settings, which is new at each start of the app.
- Certificates of HTTPS proxy targets are not checked by default, as in Mockoon. While Proxy Mode is
  on and the target may be HTTPS, the Proxy view says so in text; Mockoon says it in a tooltip.
- Fields are explained by tooltips on the field itself, which also show on keyboard focus, or by text.
  Mockoon puts them behind info icons that only the pointer reaches. A switched-off button says why.
- Quitting or closing with changes that cannot be saved asks first.
- A Folder's add menu also offers a WebSocket Route. Mockoon's leaves it out.
- A new Environment takes the port after the selected one, or 3000. It does not try random ports.
- The body editor always wraps long lines (Mockoon has a setting), and Tab moves to the next control
  instead of indenting.
- Alt with an arrow key moves the focused Route or Folder. Responses, Rules, Data Buckets,
  Callbacks and the Callbacks a Response sends are moved with up and down buttons, not by dragging.
- The Response is picked from a list that can be searched.
- Data Buckets and Callbacks have no filter. Their ids are shown and cannot be copied with a button.
- Deleting a Data Bucket or Callback can be undone, which also gives it back to the Responses that
  used it. The notice says how many did. As in Mockoon, a Callback that used a deleted Data Bucket
  and Rules that name it are left as they are.
- A Route is flagged as a duplicate only when earlier Routes take all its requests, such as
  `/users/:id` those of `/users/me`. While a path is typed the marks stay as they were, until typing
  pauses.
- The menus are File, Routes, Run and View; there is no Tools or Help menu. Where the system shows
  no menu bar, as on most Linux desktops, it is in the window.
- The shortcuts are Mockoon's, for what Mockaw has. There is no zoom, and no new Environment or
  Route from the clipboard. A focused text field gets its keys first, so for example Cmd or Ctrl
  with an arrow moves the cursor there instead of changing the Environment.
- The command palette scores as Mockoon's does, but what has the typed text in one piece comes
  first. It has no list of recently used commands. It also jumps to Callbacks. It has no commands to switch proxy
  or recording, clear the logs, add a header, show a part of the Response, or copy to the clipboard.
- A new version is downloaded only when the user asks for it, and installed only when they agree to
  the restart. Mockoon downloads it by itself. Looking for it can be switched off (docs/update-key.md
  says what is asked of whom).

## Desktop features left out

The Mockoon app has these and Mockaw's does not:

- Selecting several Routes or other items, and actions on all of them.
- Completions while a Template is typed.
- A link from a Response to the last Transaction it answered.
- The `Content-Type` a body is served with: the Body tab only shows the language it is highlighted as.
- Importing an OpenAPI specification from pasted text.
- Moving an Environment File to another folder.
- A list of recently opened files.
- Starting Mock Servers when the app is launched.
- A choice of the timestamp format in the logs.
- Saving Environment Files as JSON on one line.
- A setting for the Faker locale: Templates use English.

## Logs and recorded Routes

A Route made from a Transaction gives the same status, headers and body again.

- Its Response has templating off and `"mockawAsWritten": true`: headers are sent as written, and no
  `Content-Type` or charset is added. Mockoon leaves templating on, so a recorded `{{` runs there,
  and it would add a charset to this Response.
- A compressed body is stored decompressed, without `Content-Encoding`, so that it can be edited, as
  in Mockoon. JSON is stored as received, not reformatted.
- A binary body goes into a `recorded-<uuid>` file next to the Environment File. Mockoon stores a
  placeholder.
- A body of which only the first 64 KiB were kept, or one sent from a file, is refused with the
  reason. Mockoon records the cut or missing text.
- A body whose text is `#######BINARY-CONTENT#######` is shown, copied and exported as that text.
  Mockoon takes it for a file, as it marks those with the same text.
- A request that a Route answered gets the new Route in front of it, so that the new one answers.
- Headers of the connection (such as `Connection` and `Transfer-Encoding`) are left out.
- Recording makes no Route for a request that a Route answered. Mockoon makes one unless a Route with
  the same method and path exists.
- "Copy as cURL" quotes for a POSIX shell, and refuses a binary or cut request body.
- The list shows each request's time and duration. There is no filter by kind.
- A Callback in the list offers no "Create a Route", as it was sent, not received.
- A WebSocket connection is listed when it opens, for each message from its client, and when it
  ends. Mockoon lists the connection only. What a Route sends is not listed. The limit on
  Transactions also limits these entries, and the two together in the list. They are not part of the
  Admin API's logs.

## HAR export

The file holds what Mockoon's holds, with these differences.

- The creator is Mockaw.
- `time` and `timings.wait` are how long the request took, and `startedDateTime` is when it began.
  Mockoon has no durations and writes 0.
- Header names are in lower case, and `statusText` is always the standard reason of the status.
- A body of which only the first 64 KiB were kept has a `comment` that says so. A binary body is left
  out, with a `comment`, also from the request.
- With sensitive data, `content.size` is how long the whole response body was, also when it is cut or
  left out, and -1 when that cannot be told. Without it, sizes are 0 and the file says so.
- The `comment` of the file says how many WebSocket connections were left out.
- A Callback's entry has a `comment`, with the Callback's name only with sensitive data.
- "Export all" takes every kept request of the Environment, also those the filter hides.
- A request's URL is built from where the Mock Server listens now.
- A file with sensitive data can be read by its owner only, on macOS and Linux.
