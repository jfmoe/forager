# Serve the product skill from the binary and install only a stub

## Decision

The guide an end user's agent reads, the entry and its topics, is embedded in the forager binary
and printed by `forager skill show [topic…]`. The topics keep the load-by-task structure: an agent
prints the entry, then only the topics its task routes it to, each named in the guide as the
command that prints it. A platform topic arrives with the text every platform shares, printed once
per command.

What an agent installs is a skill stub: the name, a trigger description that names every built-in
platform, the instruction to run `forager skill show`, and a fallback to `--help` and an upgrade
for a binary without the command. Its front matter carries a version, which also marks it as
forager's, and pre-approves `forager skill show` where an agent honours that field.
`forager skill setup`, `status` and `remove` manage the stub in Claude Code's personal skill
directory and the shared agents directory; `npx skills add` installs the same bytes for every
other agent.

## Why

- A guide printed by the binary always describes that binary. A skill installed whole from
  `main` comes from a different place than a released binary, so it can name a command the
  binary lacks or miss one it has, and it needs a workaround wherever it is read or installed:
  a version report and an upgrade request in the entry, and a reinstall by hand after each
  release. The stub names no command but `forager skill show`, so only its description can lag.
- `forager skill setup` installs the stub without Node, which nothing else in forager needs.
  An agent with the binary but no skill installed still reaches the judgement `--help` lacks,
  because the top-level help points at the guide.
- The load of each task stays within its target. Counted from the stub's body, the entry and the
  topics printed, a known-URL fetch loads 7,476 characters and an ordinary search 8,520, against
  9,000; the heaviest single-platform task, Xiaohongshu, loads 11,773 against 12,000, and 12,000
  with the skill installed whole. The entry carries no front matter, no fallback for a missing
  command and no pointer to the shared platform text: the stub and the bundling of the shared
  text carry them.
- Reading a topic is a command rather than a file read. Bundling the shared platform text and
  naming several topics in one command keep the number of steps close to what file reads took,
  and the stub's pre-approval keeps an agent that honours it from asking for approval per topic.
  In Claude Code 2.1.332 the topics then ran without a prompt, while a copy of the stub without
  the field had its first `forager skill show` refused; Claude Code asks once instead, to run a
  skill that pre-approves a tool.
- Agents route as well through the stub as through the whole skill. In the fresh-agent trial of
  2026-12-08, the ten standard tasks ran once with the whole skill of 0.24.2 and again with the
  stub and this binary, in the same harness. Every answer was right both times. With the stub,
  every task with a load target kept within it; with the whole skill, the ordinary search
  loaded 10,342 against 9,000, because it read the direct-retrieval file beside its own. Per
  task, whole skill against stub:

  | Task | Characters loaded | Turns | Tokens the task added to context |
  | --- | --- | --- | --- |
  | Quote a Rust Book page | 7,643 / 7,476 | 7 / 8 | 7,784 / 7,729 |
  | Latest Rust release | 10,342 / 8,520 | 8 / 8 | 14,590 / 12,518 |
  | Objections in an HN thread | 11,490 / 11,258 | 5 / 6 | 18,341 / 19,956 |
  | SQLite in production, HN and Reddit | 18,134 / 17,843 | 25 / 24 | 60,187 / 68,841 |
  | X100VI buyers, Xiaohongshu | 14,699 / 14,472 | 14 / 28 | 50,651 / 63,621 |
  | YouTube search fails, no key | 13,935 / 15,657 | 6 / 7 | 8,001 / 9,151 |
  | HN rank gaps reported as a bug | 12,546 / 14,259 | 4 / 6 | 7,540 / 8,447 |
  | Quote a `Vec` section | 7,643 / 7,476 | 5 / 6 | 8,991 / 6,005 |
  | Three arXiv papers | 10,836 / 10,604 | 5 / 6 | 9,362 / 9,522 |
  | PostgreSQL isolation levels | 7,643 / 7,476 | 6 / 6 | 15,653 / 15,658 |

  The stub adds a step before the entry, so four of the six single-topic tasks took one turn
  more; the context they added changed by -2,986 to +1,615 tokens, while repeated runs of one
  task with the stub differed by up to 1,876. The two investigations vary most between runs: a
  first run with the stub took 20 and 19 turns and added 50,461 and 46,543 tokens, so the pages
  an agent chose to read, not the guide, set their cost. The YouTube task printed the
  platform's topic, which a missing key does not call for, as the whole skill's run read its
  file; the shared platform text that comes with the topic makes that miss dearer.
- The entry tells an agent to name every topic a step needs in one command. In a first run of
  the stub without that line, agents printed one topic per command: the SQLite task printed the
  shared platform text twice and loaded 19,658 characters, and the rank-gap report printed the
  feedback topic in one run of four, where the whole skill's run read the feedback file beside
  the platform's. With the line, every task that needed several topics named them in one
  command, and all four rank-gap runs printed the feedback topic.
- The trade-off: the trigger description stays outside the binary, because an agent decides
  whether to use forager before it runs anything. It names every built-in platform, so a release
  that adds a platform changes the stub, and a user who has not run `forager skill setup` again
  is not triggered for that platform, although the guide already describes it.

## Rejected alternatives

- **Keep installing the whole skill from `main`.** It keeps the version drift, the Node
  dependency and the manual step after each release.
- **Install the whole guide with `forager skill setup`.** The copy would still go stale after an
  upgrade until setup ran again, as the stub's description does, but for every topic.
- **One `forager skill show` that prints the whole guide.** About 52,000 characters per task,
  several times every load target.
- **A session-start hook that injects the guide.** It is specific to each agent, loads the
  entry into sessions that never use forager, and still needs an installed piece to register it.
- **Generating the guide from the code.** The guide holds judgement across commands that no
  command definition states.

## Revisit when

- Trials show the per-topic command costs agents more turns or context than the file reads did.
- A widely used agent ignores the pre-approval, so reading topics prompts the user each time.
- The skill format lets a skill's content come from a command, which would let the description
  come from the binary too.
