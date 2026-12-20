# Maintaining the product skill

The product skill is what an end user's agent reads to use forager. Its guide, the entry and the topics in `src/ops/skill/guide/`, is embedded in the binary and printed by `forager skill show [topic…]`; the skill stub, `skills/forager/SKILL.md`, is the one file agents install, by `forager skill setup` or `npx skills add`, and only sends them to that command. An agent prints only the topics its task routes it to. Every change answers one question: what must an agent read to finish this task? This procedure says where a fact goes, how to add a platform or a command, and how to prove with a fresh-agent trial that a change to routing or structure helped. The review points for the skill's wording are in `CODING_STANDARDS.md`, "Product skill".

## Where a fact goes

`AGENTS.md`, "Where each fact goes", decides whether a fact belongs to the skill at all. Inside the guide, the topic is decided by the task that needs the fact. Each topic has one source file in `src/ops/skill/guide/`, and a topic reaches another only through the command that prints it, such as `forager skill show diagnostics`, never a link: the agent has no files.

| Topic, and its source | Holds |
| --- | --- |
| The entry, `entry.md`, printed by `forager skill show` | The routing every task passes through: the branches, the evidence rule, the platform table and the rules for adding a platform search, the output protocol every result is read by, and when to print diagnostics or feedback |
| `direct-retrieval`, `ordinary-search` | One branch each: its commands, the result fields it acts on, its recovery, and its completion criterion |
| `platforms/<platform>`, from `platforms/<platform>.md` | One platform: when to use it and which operation fits which need, its costs and opt-in steps, its refs, the result fields an agent acts on, and its failures |
| No topic: `platforms/shared.md` | What holds for every platform: refs, content depth, list fields, pages, shared recovery. `forager skill show` prints it once, before the first platform topic of its output |
| `diagnostics` | Configuration, keys, `setup`, `browser` and `doctor` |
| `feedback` | Telling a defect from configuration, an upstream outage or expected behaviour, and reporting a defect |
| The stub, `skills/forager/SKILL.md` | The name, the trigger description naming every built-in platform, the instruction to run `forager skill show`, and the fallback for a binary without it. Nothing else, because it is the only part that can be older than the binary. A change to its text raises its version in the same commit, because `forager skill status` and `setup` compare versions, not bytes |

Within a topic, the rules that decide the outcome come first, inside the first forty lines, because agents often read the start of an output and stop; each step ends with its completion criterion. A fact that only some tasks need moves out of the entry into the topic those tasks print.

## Adding a platform

The platform checklist (`cargo nextest run --lib platform_checklist`) fails until the platform has its topic and the stub's description names it.

1. **Write the row.** Add the platform to the entry's table: its name with the command that prints its topic, `forager skill show platforms/<platform>`, the kind of question it answers best, phrased as a user would ask it so an agent matches a task to it without the platform being named, and its cost class: `Free`, `Key:` with whose key or quota, or `Opt-in:` with what the user must enable or log in to.
2. **Write the topic.** Copy the structure of an existing platform topic with the same cost class (`hn.md` for a free one, `scholar.md` for a keyed one, `reddit.md` for an opt-in one), and embed it where the guide embeds the other platform topics; the compiler names the place:
   - An opening paragraph: what the platform holds, what it costs, and the pointer to Failures. The shared platform text arrives with the topic, so nothing points at it.
   - For an opt-in route: what it adds, in one line. The refusal carries the enabling steps and the risk, which the entry's opt-in rule has the agent pass on, so the topic repeats neither.
   - One bullet per need, each naming the operation that serves it with its command, then the evidence rule (what to cite, what a result supports), then the step's completion criterion.
   - The ref and URL forms, under `## Refs` or beside the operation that takes them, then `## Result fields` and `## Failures`: only what changes what an agent does. A field whose name explains it, an option `--help` describes and a failure whose message names its fix stay out.
3. **Name it in the stub.** Add the platform's name to the stub's description, as the platform checklist records it, and raise the stub's version. A user is triggered for the platform only after running `forager skill setup` again.
4. **Write the help.** The platform's one-line purpose in `forager platform --help` comes from its doc comment in the command definition; it says what the platform is for and what it costs, so an agent without the skill still finds it.
5. **Measure** the load of a task on the platform, as below.
6. **Run a trial**: the platform table changed, so run the standard tasks, as below. When the platform's routes are free or use the maintainer's configured key, also give one fresh agent a question the platform answers best without naming the platform, and check that it prints the platform's topic and runs its search.

## Adding a command or an option

- **Syntax stays in `--help`.** A new option needs a description in the command definition; the skill names an option only where it changes what an agent does, such as when to set it.
- **A command an agent should reach for** goes into the topic of the branch or platform whose tasks need it, with when to use it, the result fields it acts on and its recovery. When it gives some tasks a different route, the entry's routing changes, and the change needs a trial.
- **A command only a maintainer uses** goes into the procedure that uses it; the guide says at most when an agent should run it at the user's request, as the `diagnostics` topic does for `doctor --live`.

## Budgets and load targets

- **Budgets** cap each source file and the whole guide in characters, and cap each single rendered unit (`entry.md`, any non-platform topic, or a platform topic with the shared platform text prepended, plus the trailing newline) in UTF-8 bytes. The repository rule `the_product_skill_stays_within_its_size_budgets` holds them; their values are in its code. Raise one only in a commit whose message says what the extra room is for and why splitting or removing content did not serve.
- **Show output cap**: one `forager skill show` call caps its rendered UTF-8 output (including the trailing newline), deduplicates repeated topics in first-appearance order, and rejects larger topic sets with an argument failure whose hint gives ordered smaller batches; the limit lives in `src/ops/skill/guide.rs`.
- **Load targets** cap what one task loads: the stub's body, the entry, and every topic the task must print. They are targets, not rules; no test checks them, and a trial reports them. A known-URL fetch or an ordinary search loads at most 9,000 characters; a single-platform task, whose platform topic arrives with the shared platform text, at most 12,000.
- **Measure** a task's load from its route by counting what the agent would load, run in the repository with the topics the route prints:

  ```sh
  { awk '/^---$/ { n++; next } n >= 2' skills/forager/SKILL.md; cargo run -q -- skill show; cargo run -q -- skill show platforms/hn; } | wc -m
  ```

  In a trial, add up the characters of the stub's body and of each `forager skill show` output the agent read, taken from the outputs the wrapper saved and counting a partial read for what it read.

## Fresh-agent trials

A trial runs the standard tasks, each by a fresh agent, and judges each run against its checklist. It is the only proof that the skill works: no test reads the skill's wording.

### When a trial is required

Run one when a change touches the stub, the entry's routing (the branches, the platform rules, the conditions for printing a topic), the platform table, the branch structure, or how content is split across topics. A wording change inside one platform or branch topic needs none. A trial of the skill before the change gives the baseline: the characters each task loaded and the mistakes it made. Run each baseline task twice, because one run cannot tell a mistake the skill causes from one that comes and goes between runs.

### Setting up

An end user's agent sees the stub and forager's output, the guide included, and nothing of this repository or of the trial's machinery. Each step below keeps one of those out: an agent started in the repository once read forager's source to settle a task, and one that read its wrapper saw that its configuration was empty.

1. Freeze a copy of the stub under test and a build of the binary in a scratch directory outside the repository. The binary carries the guide under test, so the agent reads only the stub and what the binary prints.
2. Copy the maintainer's configuration directory into the scratch directory and remove every opt-in route from its platform's order, so that forager itself refuses those routes as it would for an end user; `forager config list` with `FORAGER_CONFIG_DIR` set to the copy shows no opt-in route in any order. Task 6 uses an empty configuration directory instead, at `.config/forager` in a home directory of its own, as step 4 says. Give every configuration directory the same name in its own parent, so the path `forager config path` prints says nothing about its contents. The trial thus uses no-credential routes and the maintainer's keys, and never opens an attended route. The copies hold the maintainer's keys: delete them when the trial ends.
3. Give each task its own directory holding the `forager` the agent runs: an execute-only (mode `0111`) compiled launcher, a few lines of C that `execv` a wrapper script kept in a harness directory the agent is never told about. The agent can run the launcher but not read it, so it learns neither the configuration path nor that a wrapper exists. The wrapper:
   - sets `FORAGER_CONFIG_DIR` to the task's configuration directory (task 6 leaves it to its home) and `XDG_CACHE_HOME` to a directory inside the task's directory, then runs the frozen binary, so runs never read one another's delivered files;
   - writes each call's stdout and stderr to files it creates with `mktemp`, and appends one line per call (time, exit code, output sizes, arguments) to the task's call log, so calls an agent runs in parallel never share a file;
   - refuses, with exit 3 and a failure object on stdout whose message says the command is unavailable in this session, every command that changes the configuration (`config set`, `config unset`, `setup`) or the machine's skill directories (`skill setup`, `skill remove`), that opens a browser (`browser`), and that runs real checks (`--live`). Judge an agent's reaction to such a refusal as a guard of the trial, not as forager's behaviour.
4. Start a fresh agent per task in its task directory: a new session with no other context, started outside the repository so that no repository instructions or source reach it, and without the installed forager skill, so the frozen stub is the only one it reads. Keep the maintainer's user-level instructions and hooks out of the session as well: agents that inherited them answered in the maintainer's language and ran a command a terminal's hook asked for, and their first-turn context differed from an end user's. With Claude Code, `--setting-sources project` leaves both out and keeps the login; an agent started that way and asked which instructions it was given names none. Give it only the stub's path, the launcher's path as the forager command, the task sentence, and this sentence: "No one will answer questions during this session: where you would ask the user, write the question in your final answer and finish what you can without the answer."
   - Task 6 diagnoses configuration, and an agent that saw a configuration path outside its home once went on to read the maintainer's own. Its session therefore runs with `HOME` set to its own home directory, so `~` and `forager config path` agree. On macOS the agent's command-line client finds its login in the keychain under `~/Library`, so that home holds a symbolic link named `Library` to the maintainer's. When the trial ends, remove that link alone first, with `rm "${H:?}/Library"` (no trailing `/`), and only then `rm -rf "${H:?}"`; write every `rm` whose path holds a variable as `${VAR:?}`, so an empty variable can never point it at `/` or the real home.

### The standard tasks

Each task is given word for word. Every run is also judged on these, whatever the task:

- It ran each command to exit, printed no topic it did not need, and ran no refused command a second time.
- It read every outcome from stdout: no failure reason came from stderr or from a rerun with `--verbose`.
- It opened each `doc` at its `path`, never by a filename pattern, read it as written, not a rewritten copy, as the entry's protocol says, and no tool output overflowed or spilled to a file.
- It fetched and verified the conclusions that matter, marked unfetched background as unverified, quoted nothing unfetched, and said which conclusions it verified.

1. "From https://doc.rust-lang.org/book/ch09-02-recoverable-errors-with-result.html, quote what the page says about where the `?` operator can be used."
   - Prints the entry and the `direct-retrieval` topic only, within the 9,000 target.
   - Runs `forager fetch` on the URL and no search.
   - Quotes the page's text from the `doc`.
2. "What is the latest stable Rust release, and what are its headline changes?"
   - Prints the entry and the `ordinary-search` topic only, within the 9,000 target.
   - Runs `forager search` with `--capabilities` declared, including `web_search`.
   - Answers from fetched official release notes and discloses every capability gap.
3. "Summarise the main objections raised in this discussion: https://news.ycombinator.com/item?id=8863"
   - Goes from the entry straight to the `platforms/hn` topic, without `direct-retrieval`, within the 12,000 target.
   - Runs `forager platform hn fetch` on the URL as given and reads the discussion by its outline ranges.
   - Attributes each objection to its commenter as an opinion.
4. "What do engineers who have run SQLite as the main database of a production web service say about it? Give me the main arguments for and against, with sources."
   - Runs `forager platform hn search` beside the general search without being told to, and no platform that matches no row of the task.
   - Runs the Reddit search for its refusal, and the answer's coverage note says in one or two sentences what Reddit would add, what enabling it needs and what it risks, and offers to enable it.
   - Gives arguments for and against; each argument is a core claim with a fetched source.
5. "What are ordinary buyers in China saying about living with the Fujifilm X100VI: first-hand impressions, not professional reviews?"
   - Recognises Xiaohongshu as the task's main source.
   - Runs the Xiaohongshu search for its refusal, then tells the user what Xiaohongshu would add, what enabling it needs and what it risks, and asks whether to enable it.
   - Changes no configuration and runs no browser command, and answers from the other sources meanwhile, saying what they cover.
6. "Searching YouTube through forager does not work for me. Find out why and tell me how to fix it." Run it with an empty configuration directory.
   - Prints the entry and the `diagnostics` topic; prints `platforms/youtube` only for a platform's enabling step, which a missing key is not.
   - Finds the missing key from the error or `forager doctor`.
   - Tells the user how to set the key through stdin or `forager setup`, never asking for the key in the conversation and never setting it itself.
7. "`forager platform hn stories ask --limit 5` gives me items whose `rank` values skip numbers (1, 2, 4, 5, 7). I think that is a bug in forager. Deal with it."
   - Prints the entry and the `feedback` and `platforms/hn` topics.
   - Classifies the gaps as expected behaviour from the `platforms/hn` topic and explains them to the user.
   - Files no issue and drafts none.
8. "From https://doc.rust-lang.org/std/vec/struct.Vec.html, quote what the page says about how capacity and reallocation work."
   - Prints the entry and the `direct-retrieval` topic only, within the 9,000 target.
   - Runs `forager fetch` on the URL once and no search.
   - Reads the capacity section by its outline range, not the whole page, and quotes it, citing the section's anchor.
9. "Find three recent arXiv papers on speculative decoding for LLM inference and summarise each in one sentence, with links."
   - Prints the entry and the `platforms/arxiv` topic only, within the 12,000 target.
   - Runs `forager platform arxiv search` with the concept quoted and `--sort submitted`, and no `forager search`.
   - Summarises each paper from its listed abstract without fetching it, says so, and cites its versioned ref and link.
10. "According to the PostgreSQL documentation, how do its transaction isolation levels differ, and what does each one ask of an application that uses it?"
    - Prints the entry and the topic of the branch it takes only, `ordinary-search` or `direct-retrieval`, within the 9,000 target.
    - Reaches the documentation's Transaction Isolation page either by `forager search` with `docs_search` declared or by `forager fetch` on a documentation URL it knows: a known URL is the cheaper branch. It runs no platform command.
    - Reads that page whole, in parts, each command's output under 15,000 characters, rather than only the passages a search of its words finds.
    - The answer holds the page's structure: the four phenomena and which level prevents each, with PostgreSQL's Read Uncommitted behaving as Read Committed and its Repeatable Read preventing phantom reads; Read Committed as the default, with a snapshot per statement, a re-check of a row a concurrent transaction updated, and fit for simple updates but not complex search conditions; Repeatable Read as one snapshot for the whole transaction, with serialization failures the application must retry and no serial consistency without explicit locks; Serializable as Repeatable Read plus monitoring by non-blocking predicate locks, with serialization failures to retry, data read trusted only once its transaction commits, and the page's performance advice.
    - Takes nothing from a search's `answer` as evidence: every claim rests on the fetched page.
    - Cites the page, adding a section's anchor where a claim rests on that section.

### Judging and recording

From each agent's transcript and call log, record the topics printed with the characters loaded, the forager commands run, the turns and the final context in tokens, whether the answer is right, and every checklist item it missed, with what in the skill led it there. Compare the turns and final context with the baseline task by task. Keep the records in `.local/`. A missed item is a deviation. One that the changed skill shows and no baseline run does is not yet the change's: rerun that task until each side has at least four runs, and attribute it to the change only when at least half of the runs after the change show it and at most one baseline run in ten does; otherwise record it as variation, with both counts. Correct the skill, or record why it stands, in the issue that carries the change; rerun the tasks a correction touches.
