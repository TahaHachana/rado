# download

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Save a file that the page links to, shows or offers.

## Example

Save the picture of a product under the name of the product.

```json
{
  "id": "picture",
  "do": "download",
  "at": ".product img",
  "name": "${row.title}",
  "to": "var.picture"
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](../values.md#selector), or a list to try in order; may contain `${...}` | Optional. The link, picture or other element with the file. |
| `url` | text; may contain `${...}` | Optional. The address of the file. |
| `click` | true or false | Default: `false`. Click the element, and save the file that the page then offers. For links that only work by JavaScript. |
| `name` | text; may contain `${...}` | Optional. The name for the file; the site's when left out. Without an ending such as `.jpg`, it gets that of the file. |
| `max` | whole number, 1 or more; or one `${...}` reference | Default: `100`. The most megabytes. |
| `to` | row.NAME or var.NAME | Optional. Where the path of the file goes. |

It needs exactly one of `at` and `url`.

It also has the [keys of every step](../steps.md#keys-of-every-step).
