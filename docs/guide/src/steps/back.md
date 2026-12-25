# back

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Go back in the page's history.

## Example

Look at another page and return.

```json
{ "id": "about", "do": "click", "at": "a.about" },
{ "id": "read", "do": "extract", "fields": { "title": { "at": "h1" } } },
{ "id": "return", "do": "back" }
```

## Keys

It has none of its own.

It also has the [keys of every step](../steps.md#keys-of-every-step).
