# rado steps

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Describe the types of steps, or of the stages of flows.

```sh
rado steps [OPTIONS] [NAME]
```

## Example

Describe one step type.

```sh
rado steps each
```

## Arguments

| Argument | What it means |
|---|---|
| `[NAME]` | A step type to describe in full, such as `each`. All are listed when left out. |

## Options

| Option | What it means |
|---|---|
| `--flow` | Describe the stages of flows instead of the steps of bots. |
| `--json` | Print the documentation as JSON. |
