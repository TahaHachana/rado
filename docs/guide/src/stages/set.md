# set

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Set or change fields. All values are worked out from the row as it came in.

## Example

Write titles in one way, so that they can be compared with those of another site.

```json
{
  "id": "key",
  "do": "set",
  "fields": { "key": { "value": "${row.title}", "clean": ["trim", "lower"] } }
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `fields` | object with, by name, SetField; or any JSON value; its strings may contain `${...}` | **Required.** The values, by the name of the field. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
