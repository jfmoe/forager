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

- The installed skill and the binary came from different places: `npx skills add` copied the
  skill from `main`, while the binary came from a release. The skill could name a command the
  binary lacked or miss one it had, and the entry, the README and the release procedure each
  carried a workaround: report the version and ask for an upgrade, and reinstall the skill by
  hand after each release. A guide printed by the binary always describes that binary.
- Installing the skill needed Node, which nothing else in forager needs, and an agent with the
  binary but without the skill had only `--help`, which gives syntax but none of the judgement.
  The top-level help points at the guide, so that agent reaches it too.
- The load of each task stays within its target. Counted from the stub's body, the entry and the
  topics printed, a known-URL fetch loads 7,342 characters and an ordinary search 8,386, against
  9,000; the heaviest single-platform task, Xiaohongshu, loads 11,639 against 12,000, where it
  loaded 12,000 with the skill installed whole. The entry carries no front matter, no fallback for
  a missing command and no pointer to the shared platform text: the stub and the bundling of the
  shared text carry them.
- Reading a topic is a command rather than a file read. Bundling the shared platform text and
  naming several topics in one command keep the number of steps close to what file reads took,
  and the stub's pre-approval keeps an agent that honours it from asking for approval per topic.
  In Claude Code 2.1.332 the topics then ran without a prompt, while a copy of the stub without
  the field had its first `forager skill show` refused; Claude Code asks once instead, to run a
  skill that pre-approves a tool.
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
