# scroll

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Scroll to an element, or down until nothing new loads.

## Example

Scroll down until nothing new loads.

```json
{ "id": "all", "do": "scroll", "until": "end" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | Optional. The element to scroll to. |
| `until` | "end" | Optional. Where to stop.<br>`"end"`: When nothing new loads at the end of the page. |
| `max` | whole number, 1 or more; or one `${...}` reference | Optional. With `until`, the most times to scroll. |
| `pause` | whole number, 0 or more; or one `${...}` reference | Default: `0`. With `until`, milliseconds to wait after each scroll. |

It needs exactly one of `at` and `until`.

It also has the [keys of every step](../steps.md#keys-of-every-step).
