# remove

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Take elements out of the page, such as a banner that covers it.

## Example

Take a newsletter window away, if there is one.

```json
{ "id": "no-window", "do": "remove", "at": [".newsletter", ".overlay"], "optional": true }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The elements: all that match. |
| `optional` | true or false | Default: `false`. Go on when there is no such element, without waiting for one. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
