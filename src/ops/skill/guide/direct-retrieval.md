# Direct retrieval

Single-quote every URL so the shell passes `?` and `&` through unchanged.

- **A known page or PDF**: `forager fetch 'URL'`. Every page arrives as a `doc`, whatever its
  length; read it as the entry says. `final_url` appears when the page moved. Pass `--out-dir
  DIR` when the user wants to keep the file.
- **A site's structure**: `forager map 'URL' --instructions "GOAL"`.
- **A URL of a platform in the entry's table**: print that platform's topic and use its fetch.
- **A JSON API endpoint** such as `api.github.com`: `fetch` extracts readable page text, so call
  the API with `gh api` or `curl`.
- **A page that needs the user's login**: forager cannot read it; use an authenticated client
  the user has, or ask the user for the content.

Commands under `exa` call Exa directly, without capability routing or fallback; use them when the
user asks for Exa or the operation exists only there. `forager exa similar 'URL'` finds pages like
a given one. Restrict `exa search` to known domains with `--include-domains CSV` rather than
`site:` in the query. With `--include-text`, each result's text is capped by
`--text-max-characters`; prefer `--include-highlights` when snippets suffice.

## Failures

- `not_found`: the page does not exist (its domain does not resolve, or it answered 404 or 410).
  Check the URL with the user rather than retrying or searching for a copy.
- Another exit 4 or 5 means every provider failed, and `causes` says why each did. When they name
  a block, a login wall or a thin body, answer without the page and say so.

Direct retrieval is complete when it returns the requested content or page set.
