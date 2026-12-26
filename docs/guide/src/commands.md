# Commands

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

`rado help` prints this list too, and `rado run --help` describes one of them.

| Command | What it does |
|---|---|
| [`rado run`](commands/run.md) | Run a bot or flow. |
| [`rado debug`](commands/debug.md) | Run a bot step by step, look around in it and mend it. |
| [`rado edit`](commands/edit.md) | Build and debug a bot in an editor, beside the site in Chrome. |
| [`rado trace`](commands/trace.md) | Show what happened in a run. |
| [`rado mcp`](commands/mcp.md) | Let AI agents build, run and debug bots: an MCP server on standard input and output. |
| [`rado check`](commands/check.md) | Report everything wrong with a bot or flow, without running it. |
| [`rado fmt`](commands/fmt.md) | Write a bot or flow in canonical form. |
| [`rado schema`](commands/schema.md) | Print the JSON Schema of bots and flows. |
| [`rado steps`](commands/steps.md) | Describe the types of steps, or of the stages of flows. |

## Exit codes

A script can tell from these how `rado run` ended.

| Code | Meaning |
|---|---|
| 0 | The bot finished |
| 1 | It failed |
| 2 | The bot or the arguments are not valid |
| 130 | It was interrupted, as with Ctrl-C |
