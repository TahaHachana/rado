# rado edit

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Build and debug a bot in an editor, beside the site in Chrome.

```sh
rado edit [OPTIONS] <FILE>
```

## Example

Open a bot in the editor, or start a new one.

```sh
rado edit books.json
```

## Arguments

| Argument | What it means |
|---|---|
| `<FILE>` | The bot's or flow's file. If there is none, the editor asks which to start. |

## Options

| Option | What it means |
|---|---|
| `--no-open` | Only print the editor's address, and do not open it. |
| `--window` | Show the site in a Chrome window of its own, rather than in the editor. |
| `--connect <URL>` | Join a running browser, such as http://127.0.0.1:9222, and share its logins. |
| `--profile <DIR>` | Use this Chrome profile directory, and keep its logins. |
| `--idle <SECONDS>` | How many seconds after its last tab was closed the editor ends. Default: `60`. |
