# rado trace

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Show what happened in a run.

```sh
rado trace [OPTIONS] [RUN]
```

## Example

Show the steps that failed in the latest run.

```sh
rado trace --failed
```

## Arguments

| Argument | What it means |
|---|---|
| `[RUN]` | The run: its id, the start of it, or its folder. The latest when left out. |

## Options

| Option | What it means |
|---|---|
| `--step <ID>` | Show the steps with this id; of a flow, the stage with it. |
| `--at <POSITION>` | Show the steps at a loop position, such as `books[4]` or `pages[1].books[4]`; of a flow, what happened to a row of a stage, such as "row 3". |
| `--failed` | Show the steps or stages that failed. |
| `--row <N>` | Show the steps that filled this row, counting from 1; of a flow, also the stages. |
| `--event <N>` | Show all about the event with this number, and where its files are. |
| `--requests` | Show what the pages loaded, by host and kind, to find what is worth a `block`. |
| `--list` | List the runs, newest first. |
| `--json` | Print the events as JSON, one per line; with `--list`, the runs, and with `--requests`, what was loaded. |
