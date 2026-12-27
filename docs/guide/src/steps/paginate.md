# paginate

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run steps on each page of results: run them, click next, repeat until there is no next.

## Example

Read the list on each page of results, but on no more than ten.

```json
{
  "id": "pages",
  "do": "paginate",
  "next": "li.next a",
  "max": 10,
  "steps": [
    {
      "id": "items",
      "do": "each",
      "at": "li.item",
      "steps": [
        { "id": "read", "do": "extract", "fields": { "title": { "at": "h2" } } },
        { "id": "save", "do": "emit" }
      ]
    }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `next` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The link or button to the next page. |
| `max` | whole number, 1 or more; or one `${...}` reference | Optional. The most pages to take. |
| `steps` | list of [step](../steps.md) | **Required.** What to do on each page. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
