# cookies

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Read, set, remove or clear cookies of a site.

## Example

Say yes to the cookie banner before the first page opens.

```json
{ "id": "consent", "do": "cookies", "set": { "consent": "yes" }, "url": "https://example.com" },
{ "id": "open", "do": "goto", "url": "https://example.com" }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `read` | text; may contain `${...}` | Optional. The name of a cookie to read. Needs `to`, which gets null if there is none. |
| `set` | object with, by name, text; may contain `${...}` | Optional. Values of cookies to set, by name. They last until the run ends. |
| `remove` | text; may contain `${...}` | Optional. The name of a cookie to remove. |
| `clear` | true or false | Default: `false`. Remove all cookies of the site. |
| `url` | text; may contain `${...}` | Optional. An address of the site; that of the page when left out. Needed before the first `goto`. |
| `to` | row.NAME or var.NAME | Optional. Where the value that was read goes. |

It needs exactly one of `read` and `set` and `remove` and `clear`.

It also has the [keys of every step](../steps.md#keys-of-every-step).
