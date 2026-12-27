# store

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Keep rows from one run to the next, and say what is new. The editor has a file for them, and `rado run` takes one with `--store`.

## Example

Give only what is new or has changed since the last run. The rows are kept in the file that `--store` names.

```json
{ "id": "changes", "do": "store", "by": ["url"], "only": ["new", "changed"], "to": "change" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `by` | list of text | **Required.** The fields that tell which row it is. |
| `only` | list of "new" or "changed" or "same" | Default: `[]`. Let only these rows through; all when left out. |
| `to` | text | Optional. The field that gets `new`, `changed` or `same`. |
| `ignore` | list of text | Default: `[]`. Fields that may differ without the row being `changed`, such as the path of a saved file, which is another in every run. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
