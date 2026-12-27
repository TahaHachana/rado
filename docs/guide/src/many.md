# Many inputs and pages at once

A bot can do its work for a whole list: of products, cities or addresses. And it can do several at the same time. This shows both on the example
pages. If they are not running yet:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

Leave that running, and use another terminal for the rest.

## A bot for one

Start with a bot for one product:

```
rado edit product.json
```

1. Leave it at a bot, call it `product`, give it the first page `http://localhost:8000/product-1.html`, and choose **Create**. Then choose **Run**.
2. **Pick** the name “Lamp”, and choose **Extract its text**. **Pick** is still on, so click the price, and choose **Extract its number**.
3. The first field is called `lamp`, after its text. Call it `name` in the form of the step.
4. Open the menu of the step `extract` with the right mouse button, choose **Add a step after it**, and then **emit**. This gives the row out.

What is different each time is the page. Such a value is an **input**:

1. Choose **Inputs**, and then **Add to inputs**. Call it `page`, and choose the type `url`.
2. Choose **Add default**, and write `http://localhost:8000/product-1.html`. The bot takes this if you say nothing else.
3. Select the step `open`, and write `${input.page}` in `url`, in place of the address. That stands for the input.
4. Choose **Run again**, and then **Run**. It works as before.

Now the bot can get any product. In another terminal, in the same folder:

```
rado run product.json --input page=http://localhost:8000/product-2.html
```

```
{"name":"Chair","price":120.5}
```

## A list of inputs

Write the inputs in a table, in any spreadsheet, and save it as `products.csv`. The first line has the names of the inputs:

```csv
page
http://localhost:8000/product-1.html
http://localhost:8000/product-2.html
http://localhost:8000/product-3.html
```

```
rado run product.json --inputs products.csv
```

```
{"name":"Lamp","price":49.0}
{"name":"Chair","price":120.5}
{"name":"Clock","price":18.0}
```

The bot runs once for each line. All lines are checked before the first run, so a mistake in the last one does not cost you an hour.

## Several at a time

With `--parallel`, up to 16 run at the same time, in one Chrome:

```
rado run product.json --inputs products.csv --parallel 3 --out prices.csv
```

All rows go to one file, whichever run they are from:

```csv
name,price
Lamp,49.0
Chair,120.5
Clock,18.0
```

The order can be another one, since a row is written as soon as it is there.

Each run starts without logins or cookies of the others. If the bot has to sign in,
[keep the login in a file](problems.md#keep-the-login-in-a-file), and all of them use it.

## When one fails

The others go on. Here the second page does not exist:

```csv
page
http://localhost:8000/product-1.html
http://localhost:8000/product-9.html
http://localhost:8000/product-3.html
```

```
rado run product.json --inputs products.csv
```

```
{"name":"Lamp","price":49.0}
{"name":"Clock","price":18.0}
entry 1: error: open: http://localhost:8000/product-9.html answered with status 404 (http_error)
entry 1: trace: .rado/runs/20261226-101506-bf2d
`rado trace --list` shows how each entry went
```

Entries are counted from 0, so `entry 1` is the second. [Mending a broken bot](debugging.md) says how to find out more. Then put the lines that failed
in a file of their own, and run the bot with that.

## The pages of one list

Often the site has the list, and the bot visits the page of each item, as the one in [Making a bot in the editor](editor.md) does. Then one run can have several
of those pages open. Open that bot with `rado edit shop.json`, select the loop `each`, open **More** in its form, and write `3` in `parallel`.

The rows keep the order of the list. It speeds up what happens in `visit`. The other steps of the loop can only read the list, and not click
in it, since they would be in each other's way.

| You have | Use |
|---|---|
| a list of your own, such as a table | `--inputs` with `--parallel` |
| a list on the site, with a page for each item | `parallel` in the form of the loop |
| rows of another bot, or work to do on the rows | [a flow](flows.md) |

The example [`invoices.json`](https://github.com/TahaHachana/rado/blob/main/examples/invoices.json) does both of the first two: it signs in, takes a list of
years, and saves the PDF of each invoice.

## Going easy on the site

More at a time is more work for the site. A delay is the time between two pages of a site in milliseconds. It counts for everything that runs at
the same time. Choose **Settings** in the editor, and write `1000` in `delay`: then the site never gets more than one visit a second.

Start with few, and look whether it gets any quicker with more. If the site answers with 429, [it is too much](problems.md#the-site-refuses-the-bot).
