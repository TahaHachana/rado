# Writing a bot by hand

The editor writes a file. You can write it yourself too, in any text editor. This starts with a small bot, adds to it, and explains each
part. It helps to have made one in [the editor](editor.md) before, and you can open this one there at any time.

The products are on the example pages. If they are not running yet:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

## The smallest bot

A bot is a [JSON](https://www.json.org) file. Save this one as `shop.json`:

```json
{
  "rado": 1,
  "name": "shop",
  "output": { "name": { "type": "string" } },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/products.html" },
    {
      "id": "products",
      "do": "each",
      "at": ".product",
      "steps": [
        { "id": "card", "do": "extract", "fields": { "name": { "at": "h2" } } },
        { "id": "save", "do": "emit" }
      ]
    }
  ]
}
```

- `rado` is the version of the format, always `1`.
- `output` declares the fields of a row, and the type of each.
- `steps` run in this order. Each has an `id` that you choose, and says what to `do`.
- `goto` opens a page. `each` goes through all products, and runs its own `steps` for each. `extract` puts what it reads into the row, and
  `emit` gives the row out.

Run it:

```
rado run shop.json
```

```
{"name":"Lamp"}
{"name":"Chair"}
{"name":"Clock"}
```

## Saying where

`at` says which element a step is about, with a **selector**. `.product` and `h2` are CSS selectors, as in style sheets. Inside `each` they
look only within the current product, so `h2` is the name of that one.

| Selector | Matches |
|---|---|
| `h2` | Every `<h2>` |
| `.price` | What has the class `price` |
| `#top` | What has the id `top` |
| `ul li` | Every `<li>` in a `<ul>` |
| `a[rel=next]` | Links with that attribute |
| `li:first`, `li:eq(2)`, `li:last` | The first, the third and the last `<li>` |
| `td:text(Price):next` | The element after the cell with the text “Price” |
| `button:text_is(More)` | The button with just that text |
| `:page h1` | An `<h1>` anywhere in the page, also from inside a loop |

Many find a selector by looking at the page in Chrome: click the element with the right button and choose **Inspect**. `rado debug shop.json`
tries one out: `find .product h2` shows what it matches.

## More about each product

The price is on the page of the product. `visit` opens the link in a new tab, runs its steps there, and closes it:

```json
{
  "rado": 1,
  "name": "shop",
  "output": {
    "name": { "type": "string" },
    "price": { "type": "number" },
    "description": { "type": "string" }
  },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/products.html" },
    {
      "id": "products",
      "do": "each",
      "at": ".product",
      "steps": [
        { "id": "card", "do": "extract", "fields": { "name": { "at": "h2" } } },
        {
          "id": "detail",
          "do": "visit",
          "at": "a",
          "steps": [
            {
              "id": "facts",
              "do": "extract",
              "fields": {
                "price": { "at": ".price", "clean": [{ "number": "." }] },
                "description": { "at": ".description", "optional": true }
              }
            }
          ]
        },
        { "id": "save", "do": "emit" }
      ]
    }
  ]
}
```

```
rado run shop.json
```

```
{"name":"Lamp","price":49.0,"description":"A lamp for the desk."}
{"name":"Chair","price":120.5,"description":"Sits four hours without a creak."}
{"name":"Clock","price":18.0,"description":null}
```

Three things are new:

- **`clean`** changes a value before it goes into the row. The page says “Price: 49.00 EUR”; `{ "number": "." }` takes the number out of it, in
  which `.` stands before the decimals. [There are more](values.md#clean), such as `replace` and `date`.
- **`optional`** gives `null` when there is no such element. Without it, the bot would fail at the clock, which has no description. That is on
  purpose: a selector that no longer matches is something you want to know.
- **`type`** in `output` is what the row has in the end. `number` gives `49.0` and not `"49.00"`.

`extract` reads the text of an element unless `get` says otherwise: `"get": "attr:href"` reads where a link leads. For pages in which a
text has no element of its own, there are `text_nodes` and `range`: [all ways to read](values.md#read).

## Values from outside

An **input** is a value that can be another one in each run. This bot reads as many products as `max` says:

```json
{
  "rado": 1,
  "name": "shop",
  "inputs": { "max": { "type": "integer", "default": 10 } },
  "output": {
    "name": { "type": "string" },
    "price": { "type": "number" },
    "description": { "type": "string" }
  },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/products.html" },
    {
      "id": "products",
      "do": "each",
      "at": ".product",
      "max": "${input.max}",
      "steps": [
        { "id": "card", "do": "extract", "fields": { "name": { "at": "h2" } } },
        {
          "id": "detail",
          "do": "visit",
          "at": "a",
          "steps": [
            {
              "id": "facts",
              "do": "extract",
              "fields": {
                "price": { "at": ".price", "clean": [{ "number": "." }] },
                "description": { "at": ".description", "optional": true }
              }
            }
          ]
        },
        { "id": "save", "do": "emit" }
      ]
    }
  ]
}
```

```
rado run shop.json --input max=2
```

```
{"name":"Lamp","price":49.0,"description":"A lamp for the desk."}
{"name":"Chair","price":120.5,"description":"Sits four hours without a creak."}
```

`${input.max}` stands for the value. `${row.name}` stands for a field of the row in the same way, for example in the address of a `goto`.

## When you mistype

`rado check` finds mistakes without running the bot. With `feilds` in place of `fields`, it says where, and what you may have meant:

```
rado check shop.json
```

```
shop.json:12:9: steps[1].steps[0]: missing key "fields"
shop.json:12:42: steps[1].steps[0].feilds: unknown key "feilds"; did you mean "fields"?
2 problems
```

`rado fmt shop.json` lays the file out as it is here.

## What else there is

| You want to | Step |
|---|---|
| go from page to page | [`paginate`](steps/paginate.md) |
| get all of a list that grows | [`load_more`](steps/load_more.md), [`scroll`](steps/scroll.md) |
| read each choice of a menu, such as sizes | [`each_option`](steps/each_option.md) |
| repeat until something changes | [`while`](steps/while.md) |
| search, or fill in a form | [`fill`](steps/fill.md), [`select`](steps/select.md), [`check`](steps/check.md), [`click`](steps/click.md) |
| do something only sometimes | [`if`](steps/if.md), [`try`](steps/try.md) |
| save pictures and other files | [Saving files](files.md) |
| run it for a whole list, or faster | [Many inputs and pages at once](many.md) |
| work something out | [`js`](steps/js.md) |

[Steps](steps.md) has all of them, each with an example. When a bot does not do what you want, [Common problems](problems.md) may have the reason.
