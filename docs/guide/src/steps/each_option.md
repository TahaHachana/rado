# each_option

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Choose each option of a `<select>` in turn, and run steps for it. `${loop.option}` is its text and `${loop.value}` its value.

## Example

Read the price of each size.

```json
{
  "id": "sizes",
  "do": "each_option",
  "at": "select.size",
  "steps": [
    { "id": "size", "do": "set", "fields": { "title": "${loop.option}" } },
    {
      "id": "price",
      "do": "extract",
      "fields": { "price": { "at": ".price", "clean": [{ "number": "." }] } }
    },
    { "id": "save", "do": "emit" }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The `<select>`. Options that are disabled or have an empty value are left out. |
| `skip` | whole number, 0 or more; or one `${...}` reference | Default: `0`. How many options to leave out at the start. |
| `max` | whole number, 1 or more; or one `${...}` reference | Optional. The most options to take. |
| `into` | text | Optional. Add an object per option to this list field, instead of changing the row. |
| `steps` | list of [step](../steps.md) | **Required.** What to do for each option. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
