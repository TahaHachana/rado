# split

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Make a row for each item of a list field, which is gone afterwards. An empty list gives none. The fields of items that are objects are added to the row.

## Example

Make a row for each tag of a product.

```json
{ "id": "tags", "do": "split", "field": "tags", "to": "tag" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `field` | text | **Required.** The list field. |
| `to` | text | Optional. The field to put the item in; the list's own name when left out, or with objects, their fields. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
