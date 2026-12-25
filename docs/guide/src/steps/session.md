# session

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Keep a login from one run to the next, in the file that `rado run --session` names.

## Example

Sign in only if the login of an earlier run is gone, and keep it for the next. Run it with `--session login.json`.

```json
{ "id": "login", "do": "session", "action": "load" },
{ "id": "open", "do": "goto", "url": "https://example.com/account" },
{
  "id": "signed-out",
  "do": "if",
  "when": { "exists": "input[type=password]" },
  "steps": [
    {
      "id": "password",
      "do": "fill",
      "at": "input[type=password]",
      "value": "${input.password}"
    },
    { "id": "enter", "do": "press", "key": "Enter" },
    { "id": "in", "do": "wait", "for": { "missing": "input[type=password]" } },
    { "id": "keep", "do": "session", "action": "save" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `action` | "load" or "save" or "clear" | **Required.** What to do with the login.<br>`"load"`: Put the cookies and local storage of the file in the browser. Nothing happens if there is no file yet.<br>`"save"`: Replace the file with those that the browser has now.<br>`"clear"`: Sign out of everything in the browser. The file stays as it is. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
