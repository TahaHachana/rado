# while

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Repeat steps while a condition holds.

## Example

Open the next chapter until there is no link to one.

```json
{
  "id": "chapters",
  "do": "while",
  "when": { "exists": "a.next" },
  "first": true,
  "steps": [
    { "id": "read", "do": "extract", "fields": { "title": { "at": "h1" } } },
    { "id": "save", "do": "emit" },
    {
      "id": "more",
      "do": "if",
      "when": { "exists": "a.next" },
      "steps": [
        { "id": "next", "do": "click", "at": "a.next" }
      ]
    }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `when` | [Condition](../values.md#condition) | **Required.** The condition, looked at before each time. It can use variables that the steps set, but not the row, which each time starts as it was. |
| `first` | true or false | Default: `false`. Run the steps once before looking at the condition. |
| `max` | whole number, 1 or more; or one `${...}` reference | Optional. The most times. Without it, more than 1,000 are an error. |
| `into` | text | Optional. Add an object per time to this list field, instead of changing the row. |
| `steps` | list of [step](../steps.md) | **Required.** What to repeat. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
