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
- URLs are not accepted yet, only file paths.
- Colours are only used on a terminal.
- Help and usage error texts are our own.
