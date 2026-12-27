# screenshot

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Save a picture of what the window shows, of the whole page, or of an element, as a PNG.

## Example

Save a picture of the whole page.

```json
{ "id": "page", "do": "screenshot", "full": true }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | Optional. Take only this element. |
| `full` | true or false | Default: `false`. Take the whole page. What loads only when it is scrolled to needs a `scroll` before. |
| `name` | text; may contain `${...}` | Optional. The name for the file; the step's id when left out. |
| `to` | row.NAME or var.NAME | Optional. Where the path of the file goes. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
