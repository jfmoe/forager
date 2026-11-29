# Deliver selectively read bodies by file with an outline

## Decision

Each command's output is shaped for what its caller decides next, and there is still no generic
context budget: no size option, no default limit, and nothing that moves a result to a file
because it is large.

What a result carries inline and what it writes to a file is fixed by the operation and its
Content Depth, never by size. A body that a caller reads selectively, such as a page, a full text,
a discussion or a transcript, is always written to a local file, and the result describes it: its
length, a short lead, and an outline of its sections with their line ranges, plain-text titles
and anchors. Everything the next decision needs is inline: list items, the search answer and its
sources, prices and diagnostics.

- **The file is the body as delivered.** A page is the Normalized Fetch Content exactly as the
  provider extracted it, images, links and anchors included. Only the outline's titles are reduced
  to plain text. Discussions and transcripts are rendered by forager from the structured content
  their routes read, so that each top-level comment, chapter or time span is a section.
- **Where files go.** By default, a private directory that forager cleans of old files; the caller
  can name a directory of its own instead, which forager never cleans.
- **Search** keeps the answer and its primary sources apart from every other candidate, and each
  candidate carries the summary its provider returned, so an agent can choose which candidates are
  worth a fetch. `--verbose` is the explicit way to see provider attempts inline.

The byte caps of ADR-0006 are memory safety rails, not a context budget, and the deadline limits
time, not size.

## Why

- Inline bodies broke callers in the fresh-agent trials of 0.23.2. An ordinary Rust Book chapter
  came within 927 characters of Claude Code's tool-output limit, and the `Vec` API page is 576 KB.
  An agent had to guess a page's length before fetching; a wrong guess cut the JSON, which then
  could not be parsed and was fetched again at the provider's cost.
- Bodies, not forager's stdout, were the cost. forager's own output was under 2% of an agent's
  final context, while reading, cleaning and cutting the files it wrote took 54–69% of it in the
  two investigation tasks.
- Without a map, agents read whole files or improvised one. Listing headings with `grep -n '^#'`
  found the wanted section in one of nine tasks, matching code comments and site navigation
  instead. A Hacker News discussion had no headings at all; one agent wrote its own splitter, got
  46 KB back and spent 18.8k tokens on that one step. An outline that skips code and lists line
  ranges, and discussions rendered with one section per top-level comment, make a ranged read
  possible.
- This is not the size-triggered spill that the previous decision rejected. That spill made every
  caller handle two shapes of one command and guess which it would get; here each operation has
  one shape whatever the length. Nor is it summary-then-full retrieval: the body is retrieved and
  written once, in the same call, and the outline only says where to read.
- Pages are not rewritten. An evaluation of rewriting them (stripping heading anchors, keeping only
  image alt text, moving links to the end) found it saved 0–12% of an agent's final context, while
  it dropped all 3,545 image URLs and 91% of section deep links, and needed a large Markdown
  rewriter whose samples upstream format changes would outdate.
- A generic budget still cannot know which part of a result matters, and modelling each command
  keeps the inline part small without hiding what the next step needs.

## Rejected alternatives

- **A budget option or default limit with spillover to a file.** Every caller would have to learn
  a two-stage protocol, and a command's shape would depend on the length of what it found.
- **Inline bodies with guidance to persist long output.** The trials showed agents guessing
  lengths and redirecting output, and failing when they guessed wrong.
- **Rewriting or denoising pages before delivery.** Small savings for lost images and deep links,
  as measured above; the lead and the outline route around site navigation instead.
- **Truncating provider summaries to one uniform length.** Provider-native summaries already serve
  as discovery snippets; a second cut removes the signal used to choose a fetch.

## Revisit when

- Trials show agents still read whole files where the outline would have served, or the outline
  misleads them on a common page shape.
- Reading Chinese community page bodies remains a main cost in trials, which would call for a
  separate reading copy without URLs.

## Supersedes

- ADR-0015, which shaped each command's output for the next decision and delivered every body
  inline except platform full texts. Its rejection of a generic budget stands here.
