# Reddit

Reddit holds community discussion: user experience, recommendations and troubleshooting, ranked by
votes. Read [`shared.md`](shared.md) for what every platform shares, and Failures below after a
non-zero exit.

- **Opt-in**: Reddit's only route, `reddit_browser`, is off until the user enables it, as the
  entry's opt-in rule says. It reads Reddit in forager's headless browser, logged into the user's
  own Reddit account, and adds Reddit posts and their discussions with scores, which general
  search reaches only in part. Until the user enables it, use `forager search` for Reddit
  content.
- **What Reddit says about a topic**: `forager platform reddit search 'QUERY'`, in Reddit's own
  search syntax. `--subreddit`, `--sort` and `--time` only when the task implies them; `--time`
  applies to `relevance`, `top` and `comments`, not to `hot` or `new`.
- **A post and its discussion**: `forager platform reddit fetch 'REF_OR_URL'` delivers the post
  and the comments its page loaded (about the first 100, in top order) as a `doc`, one outline
  section per top-level comment.
- **Pace**: one browser command every 10 seconds. A search reads one screenful of posts,
  scrolling for more, and cannot continue later: when `has_more` is true, narrow the query,
  subreddit or time window rather than paging. Keep the number of commands small.
- **Evidence**: cite the ref (`reddit:17snc7d`) with the subreddit, and give the user the
  `permalink`. A post or comment is one user's statement: attribute it and report it as an
  opinion, never as a fact about the subject. Say how many comments you read.

The step is done when the discussions the task needs are read and each quoted opinion carries its
author and ref.

## Refs

- `reddit:<id>` or `reddit:t3_<id>`; a reddit.com post URL (`www`, `old`, `new`, `np` or `m`);
  a `redd.it/<id>` short link.
- A comment link is refused (exit 2) and the message names its post's ref; fetch that.
- A share link (`/s/…`) is refused (exit 2): ask the user for the post URL it opens.

## Result fields

- Search items: `depth` is `snippet` when Reddit showed an excerpt, else `metadata`. With
  `snippet_source: comment` the excerpt is from a comment, not the post's text.
- A fetch adds `post_type` and `text`, cut when its `doc` holds the text, so read the text there;
  at the default depth also `comments_delivered`, `has_more_comments` and `order`, the comment
  order Reddit applied (`top` unless Reddit chose another).
- `comments` is the post's whole count. It can exceed `comments_delivered` even when
  `has_more_comments` is false, because Reddit does not render every removed comment. A deleted
  comment keeps its place as `*[deleted or removed]*`.
- Scores and counts are Reddit's at the time of the request; results are Reddit's ranking, not a
  complete or stable view.

## Failures

- Exit 3 `browser_not_ready`: the browser is missing or the user never logged in. Tell the user
  the command the message names; only they can complete the login.
- Exit 4 `auth` (a verification page, HTTP 403 or 429, or a logged-out session): stop using Reddit
  for this task and do not retry. Tell the user to run `forager browser login reddit` and deal
  with what the site shows in its window, or to wait. Never try to pass a verification page.
- Exit 4 `profile_busy`: a login window or another forager command holds the browser; wait for
  it to end, then retry once.
- Exit 4 `runtime` saying the page format may have changed: report it and continue with `forager
  search`. `runtime` for an HTTP 5xx from Reddit: retry later.
- Exit 4 `upstream_rejected` saying the post was not found or is not available: it may be
  removed, private, restricted, or hidden by the account's adult-content setting. Report it.
- Exit 5 `empty_content` on `--depth full_text`: the post has no text or link, such as an image,
  gallery or crosspost. Fetch at the default depth to read its discussion.
