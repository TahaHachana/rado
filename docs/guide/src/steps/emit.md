# emit

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Output the row.

## Example

Output a row for each item of a list.

```json
{
  "id": "items",
  "do": "each",
  "at": "li.item",
  "steps": [
    { "id": "read", "do": "extract", "fields": { "title": { "at": "h2" } } },
    { "id": "save", "do": "emit" }
  ]
}
```

## Keys

It has none of its own.

It also has the [keys of every step](../steps.md#keys-of-every-step).
