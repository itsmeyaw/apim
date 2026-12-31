# Rules and response modes

## Which Response answers

With `"responseMode": null`, the Route's Responses are looked at in the order of the list. The
first one that has Rules and whose Rules hold answers. If none does, the Response with
`"default": true` answers, or else the first. A Response without Rules is only given as that
default.

| `responseMode` | Which Response |
| --- | --- |
| `null` | by Rules, as above |
| `RANDOM` | any of them, each as likely; Rules are ignored |
| `SEQUENTIAL` | the first, then the second, …, then the first again |
| `DISABLE_RULES` | always the default one |
| `FALLBACK` | by Rules; if none holds, the next matching Route or the proxy answers, else 404 |

## A whole Route

A POST that answers 422 when `name` is missing and 201 otherwise:

```json route
{
  "uuid": "1c9e7a52-6b3f-4d80-9e21-4a5c7b8d0f13",
  "type": "http", "documentation": "", "method": "post", "endpoint": "people",
  "responseMode": null, "streamingMode": null, "streamingInterval": 0,
  "responses": [
    {
      "uuid": "2d0f8b63-7c4a-4e91-af32-5b6d8c9e1a24", "default": true, "label": "created",
      "statusCode": 201, "latency": 0, "headers": [], "rules": [], "rulesOperator": "OR",
      "bodyType": "INLINE", "body": "{ \"name\": {{body 'name' '' true}} }", "filePath": "",
      "databucketID": "", "crudKey": "id", "sendFileAsBody": false, "disableTemplating": false,
      "fallbackTo404": false, "callbacks": []
    },
    {
      "uuid": "3e1a9c74-8d5b-4fa2-b043-6c7e9daf2b35", "default": false, "label": "no name",
      "statusCode": 422, "latency": 0, "headers": [], "rulesOperator": "OR",
      "rules": [
        { "target": "body", "modifier": "name", "value": "", "invert": false, "operator": "null" }
      ],
      "bodyType": "INLINE", "body": "{ \"error\": \"name is required\" }", "filePath": "",
      "databucketID": "", "crudKey": "id", "sendFileAsBody": false, "disableTemplating": false,
      "fallbackTo404": false, "callbacks": []
    }
  ]
}
```

The examples below show one Rule, or only the properties of a Response that differ.

## A Rule

All five properties have to be there.

| `target` | `modifier` |
| --- | --- |
| `body` | a property: `name`, `user.name`, `items.0.id`, or JSONPath `$.items[*].id`; `""` is the whole body |
| `query` | the name of a query parameter; `""` is the whole query |
| `header` | a header name, in any case |
| `cookie` | a cookie name |
| `params` | a path parameter: `id` for `users/:id` |
| `method` | not used; the value is in lower case, such as `get` |
| `path` | not used; compares the URL of the request |
| `request_number` | not used; counts this Route's requests from 1 |
| `global_var` | the name of a global variable |
| `data_bucket` | the `id` or name of a Data Bucket, then a path: `users.0.name` |
| `templating` | a Template; what it gives is compared |

| `operator` | Holds when the target … |
| --- | --- |
| `equals` | is `value`; for a list, has it |
| `regex` | matches the regular expression in `value` |
| `regex_i` | the same, ignoring case |
| `null` | is missing, `null` or `""`; `value` is not used |
| `empty_array` | is `[]`; `value` is not used |
| `array_includes` | is a list that has `value` |
| `valid_json_schema` | fits the JSON Schema in the Data Bucket named by `value` |

`"invert": true` turns the Rule around. `value` is always a string: `"3"`, `"true"`. `modifier`
and `value` may be Templates.

## Examples

Answer 404 for one id (`GET users/:id`):

```json response
{ "statusCode": 404, "default": false, "body": "{ \"error\": \"not found\" }",
  "rules": [{ "target": "params", "modifier": "id", "value": "999", "invert": false,
    "operator": "equals" }] }
```

Answer 401 without the right token. Put this Response first:

```json response
{ "statusCode": 401, "default": false, "body": "{ \"error\": \"unauthorised\" }",
  "rules": [{ "target": "header", "modifier": "authorization", "value": "Bearer secret",
    "invert": true, "operator": "equals" }] }
```

Logs hide tokens (`Bearer [REDACTED]`), so this is also how to check which one was sent.

Fail the third request of a Route:

```json rule
{ "target": "request_number", "modifier": "", "value": "3", "invert": false, "operator": "equals" }
```

## Require fields, and refuse what is not JSON

A `null` Rule does not catch a body that is not JSON. A JSON Schema does: put it in a Data Bucket

```json data
{ "uuid": "4f2bad85-9e6c-40b3-8154-7d8fae013c46", "id": "person", "name": "person",
  "documentation": "", "value": "{ \"type\": \"object\", \"required\": [\"name\"] }" }
```

and give the 422 Response this inverted Rule:

```json rule
{ "target": "body", "modifier": "", "value": "person", "invert": true,
  "operator": "valid_json_schema" }
```

## Random failures and latency

`"responseMode": "RANDOM"` on a Route with a 200 and a 500 fails half the time. For another share,
repeat a Response (with its own `uuid`), or decide in a Template. This one fails one in ten:

```handlebars
{{#if (eq (int 1 10) 1)}}{{status 500}}{ "error": "try again" }{{else}}{ "ok": true }{{/if}}
```

For a test that must see the failure every time, use `SEQUENTIAL` or a `request_number` Rule.

A slow answer:

```json response
{ "latency": 2000, "body": "{ \"slow\": true }" }
```
