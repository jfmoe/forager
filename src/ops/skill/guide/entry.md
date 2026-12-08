# forager

Run the local `forager` CLI for every retrieval below. `forager <command> --help` gives every
option. `forager skill show` takes several topics: name every topic a step needs in one command,
so the text all platforms share prints once.

## Choose the branch

Take the cheapest branch that can finish the task; move on only when its shape or an observed
shortfall rules it out.

1. **Direct retrieval**: the task gives a URL or PDF, or asks which pages a site has. Run
   `forager skill show direct-retrieval`. A URL or ref of a platform in the table below goes
   straight to that platform's topic instead.
2. **Ordinary search**: one live search can answer it. Run
   `forager skill show ordinary-search` before you run the search.
3. **Investigation**: the question needs decomposition or several sources. Split it into parts;
   run `forager search` for a part that needs discovery, the platform searches the table below
   matches, and `forager fetch` for the sources you verify, reading each yourself, once. Stop
   when more searches are unlikely to change the answer or access is blocked, and name each part
   that remains open.

**Verify what matters.** In a search branch, fetch and check the core claims, figures, versions
and API names, quotations, contested points and what the user will act on. Background may cite a
search's `sources` unfetched, marked unverified. Quote only fetched text, take no `answer` or
`summary` as evidence, and say which conclusions you verified.

## Platforms

- **Match a row, add its search.** When the task asks what a row of the table below answers best,
  run that platform beside your branch, named or not, after printing its topic. A
  forager failure report matches no row. When the task matches no row, run no platform command.
- **Opt-in**: off until the user enables it. When the task would gain from it, run its command for
  the refusal (`opt_in_disabled`) and tell the user its `enable_steps`, its `risk` and, from its
  topic, what it would add: for the task's main source, first, going on with the other sources; for a
  supplement, in a sentence or two of the coverage note, offering to enable it. Enabling, installing
  and logging in stay with the user.
- **Key**: the user's key or quota pays each request; spend only what the task needs.

| Platform | Answers best | Cost |
| --- | --- | --- |
| arXiv `forager skill show platforms/arxiv` | Preprints in physics, maths, CS, quantitative finance; full text | Free |
| SSRN `forager skill show platforms/ssrn` | Working papers in finance, economics, law; abstracts | Free |
| Google Scholar `forager skill show platforms/scholar` | Papers across publishers, citation counts, who cites a paper | Key: SerpApi quota |
| Hacker News `forager skill show platforms/hn` | What practitioners think of a tool, product or technical idea | Free |
| Polymarket `forager skill show platforms/polymarket` | How likely an event is: live market probabilities | Free |
| YouTube `forager skill show platforms/youtube` | Talks, lectures, tutorials; what a video says or shows | Key: YouTube and Gemini; captions opt-in |
| X `forager skill show platforms/x` | What accounts post on X now; reactions to news | Key: main search's xAI |
| Reddit `forager skill show platforms/reddit` | User experience and community discussion in English | Opt-in: user's login |
| Xiaohongshu 小红书 `forager skill show platforms/xiaohongshu` | Chinese consumer reviews, lifestyle and travel experience | Opt-in: user's login |

## Read the output

A command is done only when it exits, and a search can take over a minute: wait on its runner's
handle, without lowering `--timeout`. Every command but `skill show` prints one JSON object on stdout;
read it, not stderr.

- **Success**: `ok: true`; any `warnings` say what the result lacks.
- **Failure**: `ok: false` and `error`: `code`, `message`, a `hint` when forager knows the next
  step, and each provider's `causes`. `opt_in_disabled` goes to the opt-in rule; other
  exit 3 to diagnostics below; exit 2 means fix the input; exit 4 or 5, follow `hint`, `causes`
  and the Failures of the topic you read.
- **A `doc`** is a file forager wrote, with a `lead` and an `outline` of ranges and anchors. Open it
  at the `path` in its saved stdout (for example `jq -r .doc.path`), never by a filename pattern,
  which matched another run's file. Read it as written, not a rewritten copy: its outline points
  into it.
- **Read what the task needs**: all you read stays in context. Check `title`, `warnings` and `lead`
  fit the task, then read only the passage each claim needs, found by outline or `grep -n`.
  Read a page whole, in parts, only when the answer rests on its whole structure. Keep each
  command's output under 15,000 characters: more overflowed tool output.
- **Cite** by ref and URL; for a section, add `#` and its `anchor`.

## Configure, diagnose or report

For a forager problem the user reports, first rerun the failing command once, its syntax from
`--help`, unless it spends quota, risks an account or network address, or a topic says not to retry
it: then run `forager doctor`. Print a topic below or a platform's topic only once a result points
there.

- A configuration error, a key or quota error unless its `hint` is `forager browser login`, or a
  request to set up or check forager: `forager skill show diagnostics`.
- A result that looks wrong, a failure no topic explains, or a request to report a forager
  problem: `forager skill show feedback`.
