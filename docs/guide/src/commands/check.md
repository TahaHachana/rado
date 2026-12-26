# rado check

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Report everything wrong with a bot or flow, without running it.

```sh
rado check [OPTIONS] <FILE>
```

## Example

Find mistakes in a bot, without opening a browser.

```sh
rado check books.json
```

## Arguments

| Argument | What it means |
|---|---|
| `<FILE>` | The bot's or flow's file, or `-` for standard input. |

## Options

| Option | What it means |
|---|---|
| `--json` | Print the result as JSON. |
