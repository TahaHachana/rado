# Mending a broken bot

Sites change, and then selectors stop matching. This breaks a bot on purpose, finds out why it fails, and mends it.

The [editor](editor.md) shows the same with buttons. Here it is in the terminal, which also works where there is no screen.

Get and serve the [example pages](editor.md#start), and make a copy of a bot that looks for the price in the wrong place:

```
python3 -m http.server -d examples/pages
sed 's/"\.price"/".cost"/' examples/list-detail.json > shop.json
rado run shop.json
```

It fails after 10 seconds, since the price might have come late:

```
error: facts in products[0]: price: nothing matched .cost within 10000 ms (not_found)
```

## What happened

Every run leaves a trace. `rado trace --failed` shows the steps that failed, in the steps around them:

```
products (each) #2
  [0]
    detail (visit) #4
      facts (extract) #5
```

`rado trace --event 5` shows all about the last one, and the files with the page as it was: a picture, the HTML, and its
requests. The HTML has the price, in another class:

```
<p class="price">Price: 49.00 EUR</p>
```

## Mending it

`rado debug shop.json` opens a browser window and pauses before the first step. `continue` runs to the error, and the page stays
as it was then. Lines with `>` are what you type:

```
> continue
failed at facts (extract) in products[0]  http://localhost:8000/product-1.html
price: nothing matched .cost within 10000 ms
> find .price
.price matched 1
  <p class="price">Price: 49.00 EUR</p>
> edit facts { "do": "extract", "fields": { "price": { "at": ".price", "clean": [{ "replace": ["[^0-9.]", ""] }] }, "description": { "at": ".description", "optional": true } } }
it applies the next time the step runs; `save` keeps it
> retry
at has-variants (if) in products[0]  http://localhost:8000/product-1.html
> row
  name = "Lamp"
  price = "49.00"
> save
saved
> continue
row 1: {"name":"Lamp","price":49.0,
row 2: {"name":"Chair","price":120.5,
row 3: {"name":"Clock","price":18.0,
```

`edit facts` without more shows the step, to copy and change. `help` lists all commands. [Common problems](problems.md) has other reasons why a
bot fails. An agent does the same through [`rado mcp`](agents.md).
