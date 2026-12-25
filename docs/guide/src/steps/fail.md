# fail

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

End the run as failed.

## Example

End the run as failed when the site asks for a login.

```json
{
  "id": "login",
  "do": "if",
  "when": { "exists": "form.login" },
  "steps": [
    { "id": "end", "do": "fail", "message": "The site asks for a login" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `message` | text; may contain `${...}` | Optional. Why. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
