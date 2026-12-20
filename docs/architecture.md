# Architecture

This document covers what no single file shows: how the code is layered, which way dependencies point, how a request moves through the layers, the shape of the error model, where the system is meant to be extended, and the question each test layer answers. It stops at module groups. For anything finer, read the group that owns it.

## Priorities

When design goals conflict, they rank in this order: distribution and startup experience, then type safety, then architectural stability under long-running agent-driven change. Runtime throughput is not a goal.

## Shape

The project is one crate with a binary and a library. The library exposes exactly three facade modules, `app`, `config` and `types`; every other module is private to the crate. The binary parses arguments, renders output and maps errors to exit codes. Every command, on every path, prints one JSON object on stdout, with one shape for success and one for failure; only help, version and a successful `skill show` (printing the guide or its topic list) print text, while a rejected `skill show` prints a JSON failure object like every other command. stderr carries only the attempt log and what a command shows a person while it runs: prompts, progress and notices. Output formatting stays on the binary side, and only the CLI layer, the binary and `cli/`, writes to stdout and stderr; a repository rule enforces it.

Every command ends on the binary side once its exit code is settled, and only there does a retrieval command write its Invocation Telemetry record; an operator command writes none.

`src/` holds seven groups, each owning one kind of responsibility:

- **`cli/`**: the argument tree, command dispatch and the `app` facade. Dispatch runs the browser preflight check and writes the journal at the end of a command.
- **`core/`**: orchestration of one invocation. This covers the search fan-out, the shared chain executor, route planning for each platform operation, and attempt attribution.
- **`capabilities/`**: everything that reaches a provider. This covers the Capability Catalog and platform catalog, the HTTP boundary, credential pools, Access Policies, and the provider and route adapters, including the browser transport.
- **`delivery/`**: the delivery of bodies: it turns the body a route or Web Fetch hands over into the document a caller reads. Pages pass through as they were extracted; discussions and transcripts arrive as structured content and are rendered here.
- **`evidence/`**: what an invocation leaves behind: the Search Result Journal, the stderr attempt log and Invocation Telemetry, each a view of the one attempt chain that orchestration returns.
- **`infra/`**: shared foundations: configuration, the shared types, redaction, secure file writing and cross-process state files.
- **`ops/`**: operator commands outside a search: doctor, the Live Check runner behind `doctor --live` with the run records it keeps in the state directory, the health summary that doctor reads from Invocation Telemetry, those run records and the record of the GitHub scheduled workflows, browser install and login, and the product skill: the guide embedded at build time with its topics, the skill stub, and installing, checking and removing the stub in the agents' skill directories. `cli/` parses the skill commands' arguments and prints their output.

## Dependency direction

Dependencies point one way, from top to bottom:

```
entry (binary)
  → cli
    → orchestration: core, delivery, evidence, ops
      → capability infrastructure: capabilities, infra
        → types
```

Nothing depends on a layer above it. When two modules need the same thing, it moves to the single module that owns that responsibility and is shared as `pub(crate)`. The rules below are enforced by review only; no test checks them:

- The Capability Catalog depends neither on configuration nor on provider adapters. Access Policies do not depend on the catalog.
- Provider adapters never import each other. A Platform Route never imports a capability provider.
- The browser transport and the shared Responses transport depend on no route adapter.
- A route hands its discussion or transcript over as structured content and renders no document; the delivery group renders it, so no route depends on how a document looks. Converting an upstream's markup to Markdown is decoding and stays with the routes, because their list results carry it too.
- A route adapter builds requests, decodes responses and declares where the full text lives. It does not plan, fall back or retry across routes.
- `types` is the base. It does no IO and is the single definition point of every shape that crosses a layer. Parsing and validating refs, requests and options are pure functions there, and `types` does not depend on the argument parser.
- The HTTP boundary owns the only HTTP client. Status codes become error kinds there, once; a route may only add a reason hook.
- Configuration checks, preflight checks, doctor, the Live Check runner and the platform checklist branch on a route's Route Transport (HTTP or browser), never on its provider ID. A browser route declares its browser environment in its registration (ADR-0036).

## Providers and platforms

Each Capability Seam has one trait with its own outcome type. A provider is one struct, and the same instance can join several chains. The provider registry is the only place that records a provider's identity, credentials, transport, Access Policy, per-key account check and Live Checks.

A Platform is a dimension beside the Capability Seams, not another seam (ADR-0019). A Platform Route is a provider, and one route can serve both a seam and a platform. The platform catalog is the only source of which routes belong to which platform, and it declares the routes of every Platform Operation: search, fetch, and each operation of a platform's own. A platform can have several routes that split its evidence into layers; one layer never falls back to another (ADR-0028).

Each Platform Route is declared once, in its own adapter: how it is built from its runtime configuration, the request checks planning runs before it chooses the route, and what doctor and the browser login add for it. The built route hands out its own seam implementations, extra endpoint checks and per-key account checks. The provider factory reaches a route only through that declaration, with one lookup by route configuration and one by provider identity.

Every module that dispatches on the provider identity, on a configuration keyed by it, or on a paged operation names each case in its matches, and a lint in each such module keeps it so. The runtime configuration holds one named field per route. A provider or paged operation that a dispatch site misses is therefore a compile error.

## How a request flows

**Search.** The caller's capability declaration is authoritative, and a search without one runs main search only (ADR-0004). Main search and the supporting capabilities then fan out inside one deadline (ADR-0016). Their attempts are merged, and dispatch writes one journal record at the terminal state (ADR-0002).

**A platform operation.**

1. Dispatch runs the browser preflight check when a browser route could serve the request.
2. Planning is pure: the usable routes are the configured order, intersected with the operation's route set in the platform catalog and with the configured routes. An operation that one route serves gets that route's own configuration, or a configuration error when the order leaves the route out or it is unconfigured.
3. The shared chain executor runs them. An empty result is a legitimate outcome, not a failure. A request never falls back to another platform.
4. Platform fetch has two stages. The route returns metadata and declares where the full text lives; orchestration then reads it through the global Web Fetch chain, or uses the native body the route already read (ADR-0022).
5. A model operation reads what it needs from the platform during orchestration first. A model route never reads the platform itself.

## State

Only state that separate processes must share is written to disk: credential cursors, Access Policy reservations and the Browser Profile lock, through one shared state-file mechanism. Short-lived policy stays in the process. A browser command takes its route's access permit before it locks the profile.

## Browser transport

The browser transport knows no site; all site knowledge is in a route's Page Logic. Page Logic sends no request of its own: it reads the requests the page makes and the page state through read-only scripts, and drives the page with native input (ADR-0036).

## Error model

Every failure has one error kind, which is the code a caller branches on. Each kind belongs to one family, and the family alone chooses the exit code:

- before any request: the argument family exits 2, and the configuration family, which also covers an opt-in route that is off and a Managed Browser that is not ready, exits 3;
- after requests: the transport family, which also covers a target that does not exist and a provider's refusal, exits 4, and the content family exits 5.

A failure reports its causes as a safe projection of the attempt chain, one bounded entry per provider that ran and failed, without keys, billing URLs or account identifiers; `--verbose` adds the full attempts.

Attribution stays inside one chain. It takes each provider's final attempt and picks the highest by one total order of kinds. A provider's definitive judgement about the target (that it does not exist, that it answered with a status other than success, or that the provider refused it or could not read it) ranks above every content judgement and every generic runtime error, and content judgements rank above the other transport kinds. A target that does not exist ends its chain at once; every other failure moves the chain to the next step. The order and the stop are defined once, in `core/`.

Invariants that hold for every command:

- An invocation reaches exactly one terminal state.
- The exit code is chosen by the error family, and the failure object repeats it.
- A failure in side work (the journal, telemetry, a credential cursor) does not change the main terminal state; a journal record that could not be written is reported in the result's `warnings`.
- Success and failure payloads each have a bound.
- A caller's capability declaration is authoritative.

## Extension points

- **A provider** is registered once, in the provider registry, with its Live Checks, and needs its configuration section, leaves and runtime configuration. The compiler then names each match in the provider factory and the runtime configuration that must place it.
- **A platform or route** needs a catalog entry, its type leaf, the route adapter with its one route declaration, a provider registration, and its configuration section and runtime configuration. The compiler names the factory's two lookups and each projection of the runtime configuration, but cannot tell whether a route was placed in the right case. The platform checklist test checks what the compiler cannot, such as whether facts declared in separate places agree, and whether the platform has sample refs, an access-window test and, for each operation, a route that declares a Live Check. Run it; each failure names the rule it breaks and what to add.
- **A platform operation served by one route** is an inherent method on that route. The platform catalog lists the operation and its route; the route's module declares how the operation reaches that method; `core/` declares the operation and shapes its result, and the one orchestration entry that every such operation shares plans and runs it. When a second route appears, the operation becomes a trait.
- **A command** is placed by kind:
  - the bare verb is the smart pipeline;
  - an operation with a fallback chain is a top-level verb;
  - a command that names a provider is nested under that provider and bypasses routing;
  - a platform command is `platform <id> <op>`.

## Test layers

The test layers are ordered from the library outward to real sites. Each one faces a different part of the system, and each step outward costs more time and sees less detail, so a rule sits at the innermost layer that sees it break; the testing procedure places each test.

- **In-crate tests** face the library, every module group below the binary, in process. They see forager's own logic against stored upstream samples and a local server, and nothing that only the binary or a process adds.
- **Binary unit tests** face the binary's presentation, in process. They see how a result or a failure leaves the binary, and nothing that takes a process.
- **Command contract tests** face the binary from outside, as one test binary that runs it against local stand-ins. They see what every command shares at the process boundary and that each command's arguments and result pass through it, and not the detail beneath, which they reach through only a few samples.
- **Rule tests** face the repository's documents and layout, and see nothing of forager's behaviour.
- **Release and permission tests** face what CI, a release and the schedules rely on: the workflows, the release configuration and scripts, the scheduled jobs' scripts, and private files on each operating system. They do not see a published release.
- **Real-browser tests** face the browser transport and Page Logic inside the Managed Browser, on local pages, and stay off by default.
- **Live Checks** face real sites and keys through `forager doctor --live`, as canaries of each provider's operations. Each declares a Live Tier, which decides whether it may run without a person present: the maintainer's machine runs the tiers that need no person on a schedule, from the jobs in the repository, and a person runs every tier after a release and a changed provider's checks after a change to its adapter. A scheduled run's confirmed failures open and close one monitoring issue per provider. GitHub runs no Live Check; its scheduled workflows only build forager on the release runners and check dependency advisories. Live Checks are the only layer that reaches an upstream; every other layer trusts the samples as they were observed.

A test that spawns the binary goes through the shared test environment, which sends its HTTP through a proxy on a closed port, so a route its configuration missed fails instead of reaching a site. An in-crate test, one compiled into the crate under the test build, gets its HTTP client from the HTTP boundary, which under that build ignores proxy settings and refuses any host that is not loopback; its default state location and default journal directory resolve to a temporary directory owned by the test process. The command contract tests link the library without the test build, so these guarantees do not exist in them; they send no request through the HTTP boundary themselves, only to local fixtures.
