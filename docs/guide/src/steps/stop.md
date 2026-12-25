# stop

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

End the run as successful.

## Example

End the run early, but as successful, when nothing was found.

```json
{
  "id": "none",
  "do": "if",
  "when": { "exists": ".no-results" },
  "steps": [
    { "id": "end", "do": "stop", "message": "Nothing was found" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `message` | text; may contain `${...}` | Optional. Why. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
