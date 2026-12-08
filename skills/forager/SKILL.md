---
name: forager
description: "Fetch known URLs, search the live web, and read platform items (arXiv, SSRN, Google Scholar, Hacker News, Polymarket, YouTube, X, Reddit, Xiaohongshu 小红书) with the local forager CLI. Use for reading a given page or PDF, questions that need current or source-backed answers, official documentation lookup, multi-source research, and forager configuration errors or defects."
allowed-tools: Bash(forager skill show:*)
metadata:
  forager-stub-version: "1"
---

# forager

Run `forager skill show` and follow the guide it prints; it names the topic each task needs next.

If `forager` is not installed, say so and stop. If it has no `skill` command, it is older than this
skill: use `forager --help` and `forager <command> --help`, and ask the user to upgrade forager.
