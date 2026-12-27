# js

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run JavaScript in the page.

## Example

Close a banner with JavaScript.

```json
{ "id": "banner", "do": "js", "code": "document.querySelector('#banner')?.remove()" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `code` | JavaScript | **Required.** The body of a function. It can read `input`, `row`, `vars` and, with `at`, `el`. It can return a promise, which is awaited. |
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | Optional. The element to give the code as `el`. |
| `to` | row.NAME or var.NAME | Optional. Where the returned value goes. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
