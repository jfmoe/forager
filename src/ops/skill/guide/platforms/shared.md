# What every platform shares

- **Refs and URLs**: pass a platform URL, ref or cursor exactly as the user gave it or forager
  returned it, single-quoted. Build no ref, ID or URL yourself from a title, slug or snippet.
- **One platform**: a platform command never falls back to another platform.
- **Empty is not an error**: an empty `items` with exit 0 means nothing matched.
- **Fields**: a field without a value is absent, never `null`. A list gives `depth` or
  `item_type` once beside `items` when every item shares it. A cut `text` or `snippet` comes
  with `text_chars` or `snippet_chars`, its full length.

## Content depth

`depth` is the content an item actually holds. State the depth behind each claim.

- `metadata`: the item's fields only; it supports claims about title, author, date and counts.
- `snippet`: an excerpt the search showed, never the abstract or the body.
- `abstract`: the abstract or description the publisher wrote.
- `full_text`: the body, as a `doc`.
- `thread`: a post with its discussion; the platform's topic says whether it is a `doc` or inline.

A body read from elsewhere than the item's `url` adds `content_url` and `content_provider`.

## Pages

`next_cursor` continues a search: pass it alone with `--cursor`, without the query, options or
`--limit`; it restores the whole request. Without it no page follows, up to a cap the platform
topic names. A search that cannot continue gives `has_more` instead; its topic says what to do.

## Recover

- Exit 2 naming an option the route does not support: retry once without it and tell the user
  which condition you dropped.
- A cursor that fails: drop it and search again from the first page.
- `timeout`: the deadline includes waiting for the platform's request pace; retry once with a
  larger `--timeout`.

A platform task is complete when the items or content it needs are read at the depth the answer
rests on, or a failure is reported with what was tried.
