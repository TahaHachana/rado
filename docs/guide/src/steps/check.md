# check

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Tick or untick a checkbox, or choose a radio button.

## Example

Tick one checkbox, and untick another.

```json
{ "id": "terms", "do": "check", "at": "[name=terms]" },
{ "id": "news", "do": "check", "at": "[name=news]", "checked": false }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The checkbox or radio button. |
| `checked` | true or false; or one `${...}` reference | Default: `true`. Whether it should be ticked. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
