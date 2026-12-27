# unique

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Let only the first of the rows through that have the same values in some fields.

## Example

Drop products that are in the list twice.

```json
{ "id": "once", "do": "unique", "by": ["url"] }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `by` | list of text | **Required.** The fields to compare. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
