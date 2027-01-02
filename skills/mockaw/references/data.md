# Data Buckets and CRUD Routes

## Data Bucket

Named data in the file's `data` list. `value` is a string, usually JSON, and may be a Template:

```json data
{
  "uuid": "5a3cbe96-af7d-41c4-9265-8e90bf124d57",
  "id": "books", "name": "books", "documentation": "",
  "value": "[{{#repeat 3}}{ \"id\": {{add @index 1}}, \"title\": \"Book {{add @index 1}}\" }{{/repeat}}]"
}
```

It is filled once, when the server starts. Changes stay in memory: the file is not written, and a
restart brings the original back. A Response sends it with `"bodyType": "DATABUCKET"` and
`"databucketID": "books"`. A Template reads it with `{{{data 'books'}}}` or `dataRaw`, and changes it
with `setData`.

## CRUD Route

One Route that lists, reads, creates, changes and deletes the items of a Data Bucket. It needs:

- `"type": "crud"` and `"method": ""`
- `endpoint` such as `todos`, without `:id`
- a Response with `"default": true`, `"bodyType": "DATABUCKET"`, the bucket's `id` in
  `databucketID` and `"crudKey": "id"`

`mockaw init` writes one for `todos`:

| Request | Does | Status |
| --- | --- | --- |
| `GET /todos` | the list | 200 |
| `GET /todos/1` | one item | 200, or 404 |
| `POST /todos` | adds the body, with an `id` if it has none | 201 |
| `PUT /todos` | replaces the list | 200 |
| `PUT /todos/1` | replaces one item | 200, or 404 |
| `PATCH /todos/1` | merges into one item | 200, or 404 |
| `PATCH /todos` | appends a list | 200 |
| `DELETE /todos/1` | removes one item | 200, or 404 |
| `DELETE /todos` | removes the data: the list is then an empty body, not `[]` | 200 |

A new `id` is one more than the highest number there, or a UUID when no item has a number, as in an
empty list `[]`. Start with one item if you need `1`, `2`, `3`.

Send `Content-Type: application/json`. Bodies are not checked: anything is stored, and a `PUT` with
a body that is not JSON empties the item, with status 200.

The list takes `?page=2&limit=10`, `?sort=title&order=desc`, `?search=word` and filters such as
`?done_eq=false` (`eq`, `ne`, `gt`, `gte`, `lt`, `lte`, `like`, `start`, `end`). The headers
`X-Total-Count` and `X-Filtered-Count` count the items.

## Refuse a wrong body

Add a second Response to the CRUD Route. `mockaw init` has this one on `todos`:

```json init
{ "statusCode": 422, "default": false, "bodyType": "INLINE",
  "body": "{ \"error\": \"title is required\" }", "rulesOperator": "AND", "rules": [
    { "target": "method", "modifier": "", "value": "post", "invert": false, "operator": "equals" },
    { "target": "body", "modifier": "", "value": "todoSchema", "invert": true,
      "operator": "valid_json_schema" }] }
```

and the JSON Schema it names, as a Data Bucket:

```json init
{ "id": "todoSchema", "name": "todoSchema",
  "value": "{\"type\": \"object\", \"required\": [\"title\"], \"properties\": {\"title\": {\"type\": \"string\", \"minLength\": 1}}}" }
```

`AND` with the `method` Rule keeps the check off `GET` and `DELETE`, which have no body. The
inverted schema Rule holds for every body that does not fit, one that is not JSON included. For `PUT`,
add such a Response with `"value": "put"`. Without Rules the CRUD Response answers, so leave it the
default.

A CRUD Route can fail on purpose in other ways too: add Responses with `"bodyType": "INLINE"` and
Rules, or set `responseMode`, as on any Route.

## Start over

Restart the server, or:

```sh
curl -X POST -H 'Authorization: Bearer secret' http://127.0.0.1:3000/mockoon-admin/state/purge
```

See one Data Bucket with `GET /mockoon-admin/data-buckets/todos` (see `mockaw skill testing`).
