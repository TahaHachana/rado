# fill

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Set a text field.

## Example

Write an input of the bot into a search field.

```json
{ "id": "query", "do": "fill", "at": "input[name=q]", "value": "${input.query}" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The field. |
| `value` | text; may contain `${...}` | **Required.** The new text, replacing what is there. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
