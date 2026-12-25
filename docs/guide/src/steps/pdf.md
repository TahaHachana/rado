# pdf

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Save the page as a PDF.

## Example

Save the page as a PDF named after its title.

```json
{ "id": "read", "do": "extract", "fields": { "title": { "at": "h1" } } },
{ "id": "print", "do": "pdf", "name": "${row.title}" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `paper` | "A4" or "A3" or "A5" or "letter" or "legal" | Default: `"A4"`. The size of the paper.<br>`"A4"`: 210 by 297 mm.<br>`"A3"`: 297 by 420 mm.<br>`"A5"`: 148 by 210 mm.<br>`"letter"`: 8.5 by 11 inches.<br>`"legal"`: 8.5 by 14 inches. |
| `landscape` | true or false | Default: `false`. Turn the paper on its side. |
| `name` | text; may contain `${...}` | Optional. The name for the file; the step's id when left out. |
| `to` | row.NAME or var.NAME | Optional. Where the path of the file goes. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
