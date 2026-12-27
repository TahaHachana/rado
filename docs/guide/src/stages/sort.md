# sort

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Put the rows in order. It waits for all of them.

## Example

Put the dearest first, and those with the same price by their title.

```json
{ "id": "order", "do": "sort", "by": [{ "price": "desc" }, "title"] }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `by` | list of either text or object with, by name, "asc" or "desc" | **Required.** The fields to compare: the first, then the second if that is equal, and so on. Null comes last. The largest is first with `{ "price": "desc" }` in place of the name. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
