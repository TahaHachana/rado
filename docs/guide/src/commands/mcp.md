# rado mcp

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Let AI agents build, run and debug bots: an MCP server on standard input and output.

```sh
rado mcp [OPTIONS]
```

## Example

Let an agent work on the bots in one folder. An agent's program starts this itself: see [Connecting an agent](../agents.md).

```sh
rado mcp --dir bots
```

## Options

| Option | What it means |
|---|---|
| `--dir <DIR>` | The only folder in which agents can read and write bots. Default: `.`. |
| `--wait <SECONDS>` | How many seconds a tool waits for a bot before it answers that it still runs. Default: `25`. |
| `--idle <SECONDS>` | How many seconds a debug session can go unused before it is closed. Default: `600`. |
