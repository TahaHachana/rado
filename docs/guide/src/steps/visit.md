# visit

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Open a link or URL in a new tab, run steps there, and close it. The page stays as it is.

## Example

Read a detail page for each book, four at a time. The list stays open in its own tab.

```json
{
  "id": "books",
  "do": "each",
  "at": "article.product_pod",
  "parallel": 4,
  "steps": [
    {
      "id": "detail",
      "do": "visit",
      "at": "h3 a",
      "steps": [
        {
          "id": "read",
          "do": "extract",
          "fields": { "description": { "at": "#product_description:next", "optional": true } }
        }
      ]
    },
    { "id": "save", "do": "emit" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `url` | text; may contain `${...}` | Optional. The URL to open. |
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | Optional. The link to open. |
| `steps` | list of [step](../steps.md) | **Required.** What to do in the new tab. |

It needs exactly one of `url` and `at`.

It also has the [keys of every step](../steps.md#keys-of-every-step).
