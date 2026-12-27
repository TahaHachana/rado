# upload

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Put files in a file field.

## Example

Send a picture that is given when the bot runs, as `--input photo=cat.jpg`.

```json
{ "id": "photo", "do": "upload", "at": "input[type=file]", "files": "${input.photo}" },
{ "id": "send", "do": "click", "at": "button[type=submit]" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | **Required.** The file field, or what opens one when it is clicked. |
| `files` | ${input.NAME}, ${row.NAME} or ${var.NAME} with a file, or a list of them | **Required.** The files: inputs of the type `file`, or fields and variables with files that this run saved. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
