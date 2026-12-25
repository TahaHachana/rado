# if

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run steps only when a condition holds.

## Example

Close a cookie banner when there is one.

```json
{
  "id": "cookies",
  "do": "if",
  "when": { "exists": "#cookies" },
  "steps": [
    { "id": "accept", "do": "click", "at": "#cookies button" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `when` | [Condition](../values.md#condition) | **Required.** The condition. |
| `steps` | list of [step](../steps.md) | **Required.** What to do when it holds. |
| `else` | list of [step](../steps.md) | Default: `[]`. What to do when it does not. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
