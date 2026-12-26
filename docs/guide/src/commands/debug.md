# rado debug

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run a bot step by step, look around in it and mend it.

```sh
rado debug [OPTIONS] <FILE>
```

## Example

Pause before the first step, in a browser that you can see.

```sh
rado debug books.json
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
| `--headless` | Hide the browser. |
