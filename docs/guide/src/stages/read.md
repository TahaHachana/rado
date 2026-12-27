# read

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Give the rows of a `.csv`, `.json` or `.jsonl` file. Only as a first stage.

## Example

Start with the rows of a table that is given with `--input list=products.csv`.

```json
{
  "id": "list",
  "do": "read",
  "file": "${input.list}",
  "fields": { "title": { "type": "string" }, "price": { "type": "number" } }
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `file` | ${input.NAME} with a file | **Required.** The input of the type `file` that names the file, as `${input.NAME}`. |
| `fields` | object with, by name, [Field](../values.md#field) | **Required.** What to take from the file, by name. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
