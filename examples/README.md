# Examples

`books.json` runs on a site made for scraping: `rado run examples/books.json`.

The others run on the pages in `pages`. Serve those, and run a bot:

```
python3 -m http.server -d examples/pages
rado run examples/table.json
```

| Bot | Shows |
|---|---|
| `table.json` | Reading a table: numbers, lists and links |
| `list-detail.json` | Opening the page of each item, with optional fields and a list of objects |
| `pagination.json` | Going from page to page; `--input pages=2` limits it |
| `load-more.json` | Clicking a button until everything is there |
| `infinite-scroll.json` | Scrolling until nothing new loads |
| `form.json` | Filling in a form; try `--input from=Basel` |
| `invoices.json` | Signing in once, and saving a PDF from the page of each invoice, for several years at a time |
| `shops/price-watch.json` | A flow: the prices of two shops side by side, and only what changed since the last run |

`invoices.json` needs a password, a list of years and a file for the login:

```
RADO_SECRET_PASSWORD=rado rado run examples/invoices.json --inputs examples/years.csv --parallel 2 --session login.json
```

The PDFs go to the folder `files`. The next run is signed in already.

`shops/price-watch.json` runs the four bots beside it. It keeps the prices in a file, to tell what is new:

```
rado run examples/shops/price-watch.json --store prices.jsonl
```

Run it twice, and the second run gives nothing. Change a price in `pages/product-1.html`, and the third gives that product.

[Making a bot in the editor](../docs/guide/src/editor.md) builds one like `list-detail.json` without writing JSON. [Mending a broken bot](../docs/guide/src/debugging.md) shows what to do when one fails, and [connecting an agent](../docs/guide/src/agents.md) how to let an AI
agent do all this.

`cargo test` checks that all of them are valid, and with `--all-features` that they give the right rows.
