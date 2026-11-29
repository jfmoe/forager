# Hacker News

Hacker News is where practitioners discuss software, startups and technical ideas; its comments are
first-hand opinions and experience. It needs no key. Read [`shared.md`](shared.md) for what every
platform shares, and Failures below after a non-zero exit.

- **What HN says about a topic**: `forager platform hn search 'QUERY'`. `"double quotes"` match a
  phrase and `-word` excludes a word. `--type`, `--author`, `--from`/`--to`, `--min-points` and
  `--min-comments` only when the task implies them; `--type story --min-points 100` keeps the
  discussions many people joined.
- **A discussion**: `forager platform hn fetch 'REF_OR_URL'` delivers the item and its discussion
  as a `doc`. Each top-level comment is an outline section titled with its author, date, ref and
  reply count, its replies inside it. To read the discussion itself, go from the first section's
  `line` to the Nth one's `end`, choosing N by the sections' `chars`: in `ranked_top_level` order
  the first sections are the best-voted threads. For a claim in a search, `grep -n` its terms.
- **Comments inside one big discussion**: search with `--story ID` rather than reading the whole
  file.
- **The HN discussion of a web page**: search its title or URL words with `--type story`, then
  fetch the story.
- **The front page**: `forager platform hn stories`, or `new`, `best`, `ask`, `show`, `job`.
- **The page a story links to**: `fetch --depth full_text` reads it through Web Fetch; a text post
  gives its own body.
- **Evidence**: cite the ref (`hn:8863`) and the `url`. A comment is one user's opinion: attribute
  it to its author and report it as an opinion, never as a fact about the subject.

The step is done when the discussions the task needs are read and each quoted opinion carries its
author and ref.

## Refs

- `hn:<id>`, or a `https://news.ycombinator.com/item?id=<id>` URL; other parameters such as `p=2`
  are ignored. Fetching a comment delivers the discussion below it, with its story.
- User, site and other HN pages are refused (exit 2).

## Result fields

- `depth` is `snippet` for an item with its own text, else `metadata`. `text` is the item's own
  body, never its comments; a fetch cuts it when its `doc` holds it, so read the body there. A
  comment has no `title`, and adds `story_ref`, `story_title` and `parent_ref`.
- Search and `stories` counts can lag the site by a few minutes; a fetch's counts are live.
- `stories` items add `rank`, the position in the list. Deleted, dead and missing items are
  skipped, so ranks can have gaps; that is expected, not a defect. `has_more: true` means a larger
  `--limit` would list more.
- A search reaches its first 1,000 results; past them no cursor is issued.
- A discussion's `order` is `ranked_top_level` when top-level comments follow HN's rank, or
  `chronological` when the rank was unavailable (`warnings` says why). Replies are always in time
  order.
- A discussion is not a full mirror of the page: deleted and dead comments are absent, and
  comments from the last few minutes may be missing. When `comments_delivered` is below
  `comments`, that is why.

## Failures

- Exit 4 `upstream_rejected` saying the item was not found, or is deleted or dead: report it.
- Exit 4 `upstream_rejected` on `--depth full_text` of a comment: fetch it at the default depth.
- Exit 4 `rate_limited`: the search service allows 10,000 requests an hour from one address; wait
  rather than retry.
- Exit 3 at `full_text`: no Web Fetch provider is configured; see
  [`diagnostics.md`](../diagnostics.md).
- Exit 5 `empty_content`: the post has neither a title nor text.
