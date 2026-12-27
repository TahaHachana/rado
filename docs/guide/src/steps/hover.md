# hover

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Move the mouse over an element, and leave it there. For menus that open under the mouse.

## Example

Open a menu that shows only under the mouse, and click in it.

```json
{ "id": "menu", "do": "hover", "at": "nav .products" },
{ "id": "lamps", "do": "click", "at": "nav .products a.lamps" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The element. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
