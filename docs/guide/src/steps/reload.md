# reload

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Load the page again.

## Example

Load the page again, now that a cookie is set.

```json
{ "id": "currency", "do": "js", "code": "document.cookie = 'currency=EUR'" },
{ "id": "again", "do": "reload" }
```

## Keys

It has none of its own.

It also has the [keys of every step](../steps.md#keys-of-every-step).
