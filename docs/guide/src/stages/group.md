# group

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Make one row of all that have the same values in some fields. It waits for all of them.

## Example

Count the products of each shop, and find its lowest price.

```json
{
  "id": "shops",
  "do": "group",
  "by": ["shop"],
  "fields": { "products": "count", "lowest": { "min": "price" } }
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `by` | list of text | Default: `[]`. The fields to compare, which the new row keeps. All rows make one group when left out. |
| `fields` | object with, by name, [Summary](../values.md#summary) | **Required.** What to work out from the rows of a group, by the name of the new field. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
