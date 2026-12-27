# within

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Make selectors in steps relative to an element.

## Example

Read from one part of the page only.

```json
{
  "id": "main",
  "do": "within",
  "at": "main",
  "steps": [
    { "id": "read", "do": "extract", "fields": { "title": { "at": "h1" } } }
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The element. |
| `steps` | list of [step](../steps.md) | **Required.** What to do inside it. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
