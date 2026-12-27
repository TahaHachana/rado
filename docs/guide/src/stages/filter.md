# filter

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Let only the rows through for which a condition holds.

## Example

Keep what costs 100 at most.

```json
{ "id": "cheap", "do": "filter", "when": { "at_most": ["${row.price}", 100] } }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `when` | [Test](../values.md#test) | **Required.** The condition. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
