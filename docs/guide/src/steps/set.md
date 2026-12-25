# set

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Set fields of the row, or variables.

## Example

Fill a field without reading it from the page.

```json
{ "id": "source", "do": "set", "fields": { "title": "Results for ${input.query}" } }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `fields` | object with, by name, any JSON value; its strings may contain `${...}` | Default: `{}`. Values for fields, by name. |
| `vars` | object with, by name, any JSON value; its strings may contain `${...}` | Default: `{}`. Values for variables, by name. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
