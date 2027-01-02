# Templates

Response bodies, header values, file paths, Data Bucket values and Callbacks are Handlebars
templates, with Mockoon's helpers. `{{helper 'argument' key=value}}` calls one, `{{#helper}}…
{{/helper}}` is a block, `(helper …)` passes a result to another helper.

- `{{ }}` escapes `& < > " ' =` as HTML. `{{{ }}}` does not: use it in JSON.
- `body`, `queryParam` and `data` are never escaped. Without their `true` (below), a `"` in the value
  breaks your JSON.
- A name that is no helper gives nothing, without an error. `mockaw validate --strict` reports one
  that is called with arguments, not a lone `{{name}}`, which may be a value.
- A Template that fails gives `Error while serving the content: …` as the body, with the
  Response's status. `mockaw validate --strict` finds those that cannot be parsed.
- In a `body` string of the file, quote with `'` to save escaping `"`.
- `"disableTemplating": true` sends the body as written.

## Helpers

- Blocks: `if`, `unless`, `each`, `with`, `repeat`, `switch`, `case`, `default`, `lookup`, `log`
- Request: `body`, `bodyRaw`, `queryParam`, `queryParamRaw`, `queryParams`, `urlParam`,
  `urlParams`, `header`, `headers`, `cookie`, `method`, `hostname`, `ip`, `baseUrl`
- Answer: `status`
- Data Buckets and variables: `data`, `dataRaw`, `setData`, `setVar`, `getVar`, `setGlobalVar`,
  `getGlobalVar`, `getEnvVar`
- Lists and objects: `array`, `object`, `objectMerge`, `len`, `join`, `slice`, `reverse`,
  `filter`, `find`, `sort`, `sortBy`, `stringify`, `jsonParse`, `jsonPath`, `jmesPath`,
  `objectPath`, `jwtHeader`, `jwtPayload`
- Numbers: `add`, `subtract`, `multiply`, `divide`, `modulo`, `ceil`, `floor`, `round`, `toFixed`,
  `parseInt`, `gt`, `gte`, `lt`, `lte`, `eq`
- Text: `includes`, `indexOf`, `substr`, `replace`, `replaceAll`, `split`, `lowercase`,
  `uppercase`, `padStart`, `padEnd`, `concat`, `newline`, `base64`, `base64url`, `base64Decode`,
  `base64urlDecode`
- Dates: `now`, `date`, `time`, `dateFormat`, `dateTimeShift`, `isValidDate`
- Random: `boolean`, `int`, `float`, `lat`, `long`, `guid`, `uuid`, `objectId`, `hexColor`,
  `ipv4`, `ipv6`, `oneOf`, `someOf`
- Fake data: `faker`, `title`, `firstName`, `lastName`, `email`, `phone`, `company`, `domain`,
  `tld`, `street`, `city`, `postcode`, `zipcode`, `country`, `countryCode`, `color`, `lorem`

## Values from the request

`body 'path' 'default'` and `queryParam 'name' 'default'` read the request. Add `true` to get JSON
with its quotes, which is safe for any text:

```handlebars
{
  "name": {{body 'name' 'nobody' true}},
  "page": "{{queryParam 'page' '1'}}",
  "agent": "{{header 'user-agent'}}",
  "path": "{{urlParam 'id'}}",
  "status": "{{method}}"
}
```

## A list of fake items

`repeat` adds the commas:

```handlebars
[
  {{#repeat 3}}
  { "id": {{add @index 1}}, "name": "{{firstName}} {{lastName}}", "email": "{{email}}",
    "created": "{{faker 'date.past'}}", "price": {{faker 'commerce.price'}} }
  {{/repeat}}
]
```

`faker` takes the method names of faker.js, such as `person.jobTitle` or `string.alphanumeric`.
`--faker-seed 1` makes the values, and what `RANDOM` picks, the same after every start.

## Dates, status, choices

```handlebars
{
  "expires": "{{dateTimeShift days=7 format='yyyy-MM-dd'}}",
  "state": "{{oneOf (array 'new' 'paid' 'sent')}}",
  "count": {{len (dataRaw 'users')}}
}
```

One item of a Data Bucket, or 404 (`GET users/:id`):

```handlebars
{{#with (find (dataRaw 'users') (object id=(parseInt (urlParam 'id'))))}}
{{{stringify this}}}
{{else}}
{{status 404}}{ "error": "no such user" }
{{/with}}
```
