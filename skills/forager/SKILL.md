---
name: forager
description: "Fetch known URLs, search the live web, and read platform items (arXiv, SSRN, Google Scholar, Hacker News, Polymarket, YouTube, X, Reddit, Xiaohongshu 小红书) with the local forager CLI. Use for reading a given page or PDF, questions that need current or source-backed answers, official documentation lookup, multi-source research, and forager configuration errors or defects."
---

# forager

Run the local `forager` CLI for every retrieval below; it picks providers and falls back on its
own. If it is not installed, say so and stop; if a command or option named here is missing, report
`forager --version` and ask the user to upgrade. `forager <command> --help` gives every option.

## Choose the branch

Take the cheapest branch that can finish the task, and move on only when its shape or an observed
shortfall shows the current one cannot.

1. **Direct retrieval**: the task gives a URL or PDF, or asks which pages a site has. Read
   [`references/direct-retrieval.md`](references/direct-retrieval.md). A URL or ref of a platform
   in the table below goes straight to that platform's file instead.
2. **Ordinary search**: one live search can answer it. Read
   [`references/ordinary-search.md`](references/ordinary-search.md) before you run the search.
3. **Investigation**: the question needs decomposition or several sources. Split it into parts;
   run `forager search` for a part that needs discovery, the platform searches the table below
   matches, and `forager fetch` for the sources you verify. Read each source yourself, once, and
   only where it bears on your claim. Stop when more searches are unlikely to change the answer
   or access is blocked, and name each part that remains open.

**Verify what matters.** In a search branch, fetch and check the core claims, figures, versions
and API names, quotations, contested points and what the user will act on. Background may cite a
search's `sources` unfetched, marked unverified. Quote only fetched text, take no `answer` or
`summary` as evidence, and say which conclusions you verified.

## Platforms

A site outside the table below, such as a WeChat article, goes to direct retrieval or ordinary
search.

- **Match a row, add its search.** When the task asks what a row of the table below answers best,
  run that platform beside your branch, whether or not the user named it, after reading its
  file. A report of forager failing matches no row: follow the last section. When the task
  matches no row, run no platform command.
- **Opt-in**: off until the user enables it. When the task would gain from it and forager refuses
  it (`opt_in_disabled`), tell the user what it would add, from its file, and the error's
  `enable_steps` and `risk`: for the task's main source, first, then wait for their answer while
  you continue from the other sources; for a supplement, in one or two sentences of the answer's
  coverage note, offering to enable it. Enabling, installing and logging in stay with the user.
- **Key**: the user's key or quota pays each request; spend only what the task needs.

| Platform | Answers best | Cost |
| --- | --- | --- |
| [arXiv](references/platforms/arxiv.md) | Preprints in physics, maths, CS, quantitative finance; full text | Free |
| [SSRN](references/platforms/ssrn.md) | Working papers in finance, economics, law; abstracts | Free |
| [Google Scholar](references/platforms/scholar.md) | Papers across publishers, citation counts, who cites a paper | Key: SerpApi quota |
| [Hacker News](references/platforms/hn.md) | What practitioners think of a tool, product or technical idea | Free |
| [Polymarket](references/platforms/polymarket.md) | How likely an event is: live market probabilities | Free |
| [YouTube](references/platforms/youtube.md) | Talks, lectures, tutorials; what a video says or shows | Key: YouTube and Gemini; captions opt-in |
| [X](references/platforms/x.md) | What accounts post on X now; reactions to news | Key: main search's xAI key |
| [Reddit](references/platforms/reddit.md) | User experience and community discussion in English | Opt-in: user's login |
| [Xiaohongshu 小红书](references/platforms/xiaohongshu.md) | Chinese consumer reviews, lifestyle and travel experience | Opt-in: user's login |

## Read the output

A command is done only when it exits: wait on a runner's handle, and give a search a minute or
more without lowering `--timeout`. Every command prints one JSON object on stdout; read it, not
stderr.

- **Success**: `ok: true`; `warnings`, when present, say what the result lacks.
- **Failure**: `ok: false` and `error`: `code`, `message`, a `hint` when forager knows the next
  step, and `causes`, why each provider failed. `opt_in_disabled` goes to the opt-in rule;
  other exit 3, `auth` or `quota_exhausted` to diagnostics below; exit 2 means fix the input;
  other exit 4 or 5, follow `hint`, `causes` and the Failures of the file you read.
- **A `doc`** is a file forager wrote: `path`, `chars`, `lines`, a `lead`, and an `outline` of
  sections with `line`, `end`, `chars`, `title` and an `anchor`. Check `title`, `warnings` and
  `lead` show what you wanted. Up to about 15,000 `chars` (5,000 of Chinese), read it whole;
  past that, read only the outline ranges you need (line ranges without an outline), each within
  that size. Write no cleaner, filter or splitter.
- **Cite** by ref and URL; for a section, add `#` and its `anchor` to the URL.

## Configure, diagnose or report

For a forager problem, first rerun the failing command, its syntax taken from `--help`; read a
file below, or a platform's file, only once its result points there.

- A configuration, credential or quota error, or a request to set up or check forager:
  [`references/diagnostics.md`](references/diagnostics.md); a platform's file only for its
  opt-in step or browser login.
- A result that looks wrong, a failure no file explains, or a request to report a forager
  problem: [`references/feedback.md`](references/feedback.md).
