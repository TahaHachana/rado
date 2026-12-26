# rado fmt

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Write a bot or flow in canonical form.

```sh
rado fmt [OPTIONS] <FILE>
```

## Example

Lay out a bot's file in the usual way.

```sh
rado fmt books.json
```

## Arguments

| Argument | What it means |
|---|---|
| `<FILE>` | The bot's or flow's file, or `-` for standard input. |

## Options

| Option | What it means |
|---|---|
| `--json` | Print the result as JSON. |
| `--check` | Change nothing; exit with 1 if the file is not in canonical form. |
