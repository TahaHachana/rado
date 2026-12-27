# each

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run steps for each matching element. Selectors in them are relative to the element.

## Example

Read the rows of a table, without its first.

```json
{
  "id": "rows",
  "do": "each",
  "at": "table tr",
  "skip": 1,
  "steps": [
    {
      "id": "read",
      "do": "extract",
      "fields": {
        "title": { "at": "td:nth-child(1)" },
        "price": { "at": "td:nth-child(2)", "clean": [{ "number": "." }] }
      }
    },
    { "id": "save", "do": "emit" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The elements. |
| `skip` | whole number, 0 or more; or one `${...}` reference | Default: `0`. How many to leave out at the start. |
| `skipLast` | whole number, 0 or more; or one `${...}` reference | Default: `0`. How many to leave out at the end. |
| `every` | whole number, 1 or more; or one `${...}` reference | Default: `1`. Take every nth element. |
| `max` | whole number, 1 or more; or one `${...}` reference | Optional. The most to take. |
| `into` | text | Optional. Add an object per element to this list field, instead of changing the row. |
| `restore` | "back" or "none" | Default: `"back"`. What to do when steps leave the page.<br>`"back"`: Go back and find the elements again.<br>`"none"`: Nothing: the steps return to the page themselves. |
| `parallel` | whole number from 1 to 16; or one `${...}` reference | Optional. Run the steps for this many elements at the same time, for loops that `visit` pages. Rows keep the order of the list. The steps can only be `extract`, `set`, `emit`, `visit`, `if` and `try`; in `visit`, all can be used. Changes to variables end with each element. |
| `steps` | list of [step](../steps.md) | **Required.** What to do for each element. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
