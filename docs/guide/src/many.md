# Many inputs and pages at once

A bot can do its work for a whole list: of products, cities or addresses. And it can do several at the same time. This shows both on the example
pages. If they are not running yet:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

## A bot for one

It needs an [input](by-hand.md#values-from-outside) for what is different each time, here the page of the product. Save it as `product.json`:

```json
{
  "rado": 1,
  "name": "product",
  "inputs": { "page": { "type": "string", "required": true } },
  "output": {
    "page": { "type": "string" },
    "name": { "type": "string" },
    "price": { "type": "number" }
  },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/${input.page}" },
    { "id": "which", "do": "set", "fields": { "page": "${input.page}" } },
    {
      "id": "read",
      "do": "extract",
      "fields": {
        "name": { "at": "h1" },
        "price": { "at": ".price", "clean": [{ "number": "." }] }
      }
    },
    { "id": "save", "do": "emit" }
  ]
}
```

```
rado run product.json --input page=product-1.html
```

```
{"page":"product-1.html","name":"Lamp","price":49.0}
```

[`set`](steps/set.md) puts the input in the row, so that each row says what it is about.

## A list of inputs

Write the inputs in a table, in any spreadsheet, and save it as `products.csv`. The first line has the names of the inputs:

```csv
page
product-1.html
product-2.html
product-3.html
```

```
rado run product.json --inputs products.csv
```

```
{"page":"product-1.html","name":"Lamp","price":49.0}
{"page":"product-2.html","name":"Chair","price":120.5}
{"page":"product-3.html","name":"Clock","price":18.0}
```

The bot runs once for each line. All lines are checked before the first run, so a mistake in the last one does not cost you an hour. The list can
also be JSON: `[{ "page": "product-1.html" }, { "page": "product-2.html" }]`.

## Several at a time

With `--parallel`, up to 16 run at the same time, in one Chrome:

```
rado run product.json --inputs products.csv --parallel 3 --out prices.csv
```

All rows go to one file, whichever run they are from:

```csv
page,name,price
product-1.html,Lamp,49.0
product-2.html,Chair,120.5
product-3.html,Clock,18.0
```

The order can be another one, since a row is written as soon as it is there.

Each run starts without logins or cookies of the others. If the bot has to sign in,
[keep the login in a file](problems.md#keep-the-login-in-a-file), and all of them use it.

## When one fails

The others go on. Here the second page does not exist:

```csv
page
product-1.html
product-9.html
product-3.html
```

```
rado run product.json --inputs products.csv
```

```
{"page":"product-1.html","name":"Lamp","price":49.0}
{"page":"product-3.html","name":"Clock","price":18.0}
entry 1: error: open: http://localhost:8000/product-9.html answered with status 404 (http_error)
entry 1: trace: .rado/runs/20261226-101506-bf2d
`rado trace --list` shows how each entry went
```

Entries are counted from 0, so `entry 1` is the second. [Mending a broken bot](debugging.md) says how to find out more. Then put the lines that failed
in a file of their own, and run the bot with that.

## The pages of one list

Often the site has the list, and the bot visits the page of each item. Then one run can have several of those pages open: give the loop
`"parallel"`.

```json
{
  "rado": 1,
  "name": "shop",
  "output": { "name": { "type": "string" }, "price": { "type": "number" } },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/products.html" },
    {
      "id": "products",
      "do": "each",
      "at": ".product",
      "parallel": 3,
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
              "fields": { "price": { "at": ".price", "clean": [{ "number": "." }] } }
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
{"name":"Lamp","price":49.0}
{"name":"Chair","price":120.5}
{"name":"Clock","price":18.0}
```

Here the rows keep the order of the list. It speeds up what happens in `visit`. The other steps of the loop can only read the list, and not click
in it, since they would be in each other's way.

| You have | Use |
|---|---|
| a list of your own, such as a table | `--inputs` with `--parallel` |
| a list on the site, with a page for each item | `"parallel"` in `each` |

The example [`invoices.json`](https://github.com/TahaHachana/rado/blob/main/examples/invoices.json) does both: it signs in, takes a list of years, and
saves the PDF of each invoice.

## Going easy on the site

More at a time is more work for the site. A `delay` is the time between two pages of a site in milliseconds. It counts for everything that runs at
the same time, so with this the site never gets more than one visit a second:

```json
"settings": { "delay": 1000 }
```

Start with few, and look whether it gets any quicker with more. If the site answers with 429, [it is too much](problems.md#the-site-refuses-the-bot).
