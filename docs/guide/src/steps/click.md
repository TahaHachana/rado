# click

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Click an element.

## Example

Press the button of a form.

```json
{ "id": "search", "do": "click", "at": "button[type=submit]" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The element. |
| `button` | "left" or "middle" or "right" | Default: `"left"`. The mouse button.<br>`"left"`: The left button.<br>`"middle"`: The middle button.<br>`"right"`: The right button. |
| `js` | true or false | Default: `false`. Click with JavaScript instead of the mouse, even if the element is hidden or covered. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
