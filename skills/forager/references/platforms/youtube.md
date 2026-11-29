# YouTube

YouTube holds talks, lectures, tutorials and reviews. Read [`shared.md`](shared.md) for what every
platform shares, and Failures below after a non-zero exit. Three evidence layers never stand in for
each other:

- **What the publisher wrote** (title, description, chapters): `forager platform youtube fetch
  'REF_OR_URL' --depth abstract`. Never report it as what the video says or shows.
- **What is said** (one caption track as a transcript): `fetch` at its default `full_text`, through
  the opt-in `youtube_web` route, as a `doc` whose sections are the chapters or five-minute
  spans. Not evidence of what the video shows.
- **What a model saw and heard**: `forager platform youtube ask 'REF_OR_URL' 'QUESTION'` for what
  captions cannot say (a slide, code, a chart, who appears), asked once with everything the task
  needs; `forager platform youtube transcribe 'REF_OR_URL'` only when the video has no usable
  caption track, also as a `doc`. Both are the model's account: attribute them
  to `model`, check a moment against the video before quoting it, and never quote a model
  transcript as the speaker's exact words.

Costs and routes:

- **Data API key** (`youtube_api`): search, fetch, comments and videos. Search is scarce:
  about 100 a day, failed searches included, so search once with the filters the task implies.
- **Gemini key** (`gemini_api`): `ask` and `transcribe` spend model tokens and take seconds to
  minutes; `usage` reports the spend. When Gemini is out of quota or rate-limited, do not loop.
- **Captions are opt-in** (`youtube_web`), as the entry's opt-in rule says; meanwhile use `--depth
  abstract`. It adds what a video says. With an official key also enabled, its risk extends to
  the user's Google Cloud project. It takes about 10 seconds a video.

Other operations: `search` (`--duration long` keeps talks and lectures); `comments` for what
viewers say (opinions, never facts about the video); `videos` lists a playlist or a channel's
uploads. Refs: `youtube:<video_id>` or a video URL; `youtube:playlist/<id>`,
`youtube:channel/<UC…>` or their URLs for `videos`.

The step is done when each claim names the evidence layer it rests on.

## Result fields

- A search item's duration, counts and `has_captions` are absent when the channel hides them or
  their request failed (`warnings` says which). `videos` items have no duration or counts; fetch
  a video for them.
- A transcript's `transcript.source` is `manual` (the publisher's captions), `asr` (YouTube's
  speech recognition, unpunctuated and error-prone) or `model`; say which. `caption_tracks` lists
  the tracks.
- `chapters` stays empty unless the description marks at least three, starting at `0:00`.
- Comments name their video as `subject_ref`. `has_more` means more top-level comments exist;
  `replies_complete: false` means a comment has replies forager cannot read.

## Failures

- Exit 5 `no_captions` on `full_text`: no qualifying caption track; the message lists the
  languages that exist. Retry once with `--lang` for one the user can use; otherwise
  `transcribe`, saying the transcript is a model's.
- Exit 5 `empty_content` on `--depth abstract`: the video has no description; fetch `--depth
  metadata`.
- Exit 4 `quota_exhausted` from the Data API: today's quota is spent (it resets at midnight
  Pacific). Tell the user and continue with `forager search`.
- Exit 4 `auth` or `rate_limited` from `youtube_web`, or `runtime` saying the caption track was
  empty: YouTube is restricting the network address. Stop fetching captions, tell the user to
  wait or switch networks, and do not retry.
- Exit 5 on `ask` or `transcribe`: a live stream, an answer cut off (the video is too long), no
  valid transcript, or a safety filter. Report it; do not repeat it.

## Video files

forager downloads no media. Only when the user explicitly wants the file, run `yt-dlp
--ignore-config --no-playlist -o 'DIR/%(id)s.%(ext)s' -- 'VIDEO_URL'` (`-x` for audio only),
without cookies; it is against YouTube's terms and risks the network address.
