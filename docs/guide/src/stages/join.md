# join

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Add fields of the rows of another source that match. It waits for all rows of that source.

## Example

Add the price that another shop has for the same title.

```json
{
  "id": "other",
  "do": "join",
  "by": ["title"],
  "fields": { "otherPrice": "price" },
  "stages": [
    { "id": "there", "do": "bot", "bot": "shop-b.json" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `by` | list of text; or object with, by name, text | **Required.** The fields that must be equal. An object if they have other names there: `{ "sku": "code" }` compares `sku` here with `code` there. |
| `fields` | list of text; or object with, by name, text | Optional. The fields to take; all but those of `by` when left out. An object gives them other names, as for `bot`. |
| `into` | text | Optional. Put all matching rows in one list field with this name. Without it, the first is taken. |
| `only` | "matched" or "unmatched" | Optional. Let only these rows through; all when left out.<br>`"matched"`: Those with a match.<br>`"unmatched"`: Those without one. |
| `stages` | list of [stage](../stages.md) | **Required.** The stages of the other source. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
