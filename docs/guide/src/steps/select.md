# select

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Choose an option of a `<select>`.

## Example

Choose the option that is most like a text.

```json
{ "id": "size", "do": "select", "at": "select[name=size]", "option": "large", "closest": true }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The `<select>`. |
| `option` | text; may contain `${...}` | **Required.** The option's value or label. |
| `closest` | true or false | Default: `false`. Choose the most similar option when none is equal. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
