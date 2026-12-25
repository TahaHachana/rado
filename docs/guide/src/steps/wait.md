# wait

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Wait for a condition, or for a time.

## Example

Wait until the results are there.

```json
{ "id": "results", "do": "wait", "for": { "exists": ".results li" } }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `for` | [Condition](../values.md#condition) | Optional. The condition. |
| `ms` | whole number, 0 or more; or one `${...}` reference | Optional. Milliseconds. |

It needs exactly one of `for` and `ms`.

It also has the [keys of every step](../steps.md#keys-of-every-step).
