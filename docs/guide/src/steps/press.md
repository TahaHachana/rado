# press

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Press a key.

## Example

Send a search with the Enter key.

```json
{ "id": "send", "do": "press", "key": "Enter", "at": "input[name=q]" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `key` | text; may contain `${...}` | **Required.** The key, such as `Enter` or `Control+A`. |
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | Optional. The element to focus first. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
