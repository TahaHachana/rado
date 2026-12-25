# extract

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Read values from the page into fields of the row.

## Example

Read a title, a price as a number, and the address of a link.

```json
{
  "id": "read",
  "do": "extract",
  "fields": {
    "title": { "at": "h3 a", "get": "attr:title" },
    "price": { "at": ".price", "clean": [{ "number": "." }] },
    "url": { "at": "h3 a", "get": "attr:href" }
  }
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `fields` | object with, by name, [Read](../values.md#read) | **Required.** What to read, by field name. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
