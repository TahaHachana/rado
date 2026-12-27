# style

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Set CSS properties of elements, over what the page says.

## Example

Show all the answers that a page keeps folded.

```json
{ "id": "unfold", "do": "style", "at": ".answer", "set": { "display": "block" } }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The elements: all that match. |
| `set` | object with, by name, text; may contain `${...}` | **Required.** Values, by the name of the property, such as `display`. |
| `optional` | true or false | Default: `false`. Go on when there is no such element, without waiting for one. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
