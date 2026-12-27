# load_more

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Click a button that loads more until it is gone.

## Example

Click “Show more” until it is gone.

```json
{ "id": "more", "do": "load_more", "at": "button.show-more" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The button. |
| `max` | whole number, 1 or more; or one `${...}` reference | Optional. The most clicks. |
| `pause` | whole number, 0 or more; or one `${...}` reference | Default: `0`. Milliseconds to wait after each click. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
