# rado run

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run a bot or flow.

```sh
rado run [OPTIONS] <FILE>
```

## Example

Run a bot for three rows, and write them to a table.

```sh
rado run books.json --max-rows 3 --out books.csv
```

## Arguments

| Argument | What it means |
|---|---|
| `<FILE>` | The bot's or flow's file, or `-` for standard input. |

## Options

| Option | What it means |
|---|---|
| `--json` | Print the result as JSON. |
| `--input <NAME=VALUE>` | An input of the bot. Lists and objects are given as JSON. |
| `--inputs <FILE>` | A JSON file with an object of inputs. With a list of such objects, or a .csv file whose first line names the inputs, `rado run` runs the bot once for each. Inputs given with `--input` win. |
| `--connect <URL>` | Join a running browser, such as http://127.0.0.1:9222, and share its logins. |
| `--profile <DIR>` | Use this Chrome profile directory, and keep its logins. |
| `--session <FILE>` | Keep the logins of the bot's `session` steps in this file. Whoever has it is signed in too. |
| `--trace <LEVEL>` | What to keep of the run in .rado/runs: off; basic, for all events, and the page at errors; or full, for the page after every step. Default: `basic`. One of: `off`, `basic`, `full`. |
| `--keep <N>` | How many runs of this bot to keep in .rado/runs. Default: `20`. |
| `--files <DIR>` | Where files that the bot saves go, each run in a folder of its own. Default: `files`. |
| `--allow-file` | Let the bot open file: URLs. |
| `--parallel <N>` | How many runs go at the same time, for `--inputs` with a list. Each has logins of its own. Default: `1`. |
| `--out <FILE>` | Write rows to a .jsonl, .json or .csv file, replacing it, and not to standard output. |
| `--headed` | Show the browser. |
| `--max-rows <N>` | Stop after this many rows. |
| `--store <FILE>` | Keep the rows of the stages `store` of a flow in this file, to tell in the next run what is new. The first run makes it. |
| `--strict` | Fail if any step failed, even if its onError let the run go on. |
