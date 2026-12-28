# Comparing two shops with a flow

A bot gets rows from one site. A **flow** connects bots: the rows of one go to the next, and on the way they can be compared, sorted, summed up and
kept. This one gets the products of a shop and their prices, looks up what a second shop asks for them, and tells you only what is new or has changed.

You make all of it in the editor. If you have not made a bot there yet, start with [Making a bot in the editor](editor.md).

![The finished flow in the editor. Its stages are at the top left, with signs of how many rows each had. On the right is the form of the selected stage, and below are the three products with the prices of both shops.](pictures/flow-light.png)
![The finished flow in the editor. Its stages are at the top left, with signs of how many rows each had. On the right is the form of the selected stage, and below are the three products with the prices of both shops.](pictures/flow-dark.png)

## Start

Both shops are among the example pages. If they are not running yet:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

Leave that running. In another terminal, make a folder for the flow, since its bots will be beside it, and open the editor there:

```
mkdir watch
cd watch
rado edit price-watch.json
```

Choose **A flow, which connects bots and works on their rows**, leave the name `price-watch`, and choose **Create**. A flow is a list of **stages**. Each stage gets the
rows of the one before it.

## The products of the first shop

1. Choose **Add a stage**, and then **Run a bot**.
2. There is no bot yet, so choose **New bot**. Call it `Products`, give it the address `http://localhost:8000/products.html`, and choose **Create**. The editor
   shows the new bot now. The button **← price-watch** at the top leads back to the flow at any time.
3. Make the bot as usual. Choose **Run**, then **Pick**, and click the name “Lamp”. Choose **Extract the list of 3 items**. Only `title` and `link` are
   ticked, which is right: the third one, `name`, is “Details” for every product. Choose **Extract these from all 3**.
4. Choose **← price-watch**.

## The page of each product

The price is on a page of its own for each product. A bot that is not the first stage runs once for each row:

1. Choose **Add a stage**, and then **Run a bot**. Choose **New bot**, and call it `Product`. Its first page is **The address in link of each row** already. Choose **Create**.
2. The bot opens with the lamp. At the top you can choose another row to try it with. Choose **Run**, then **Pick**, and click the price. Choose
   **Extract its number**.
3. The bot has read the price, but does not give it out yet. The editor warns that no “emit” outputs the row. Choose **Add emit** beside the warning.
4. Choose **← price-watch**, and then **Run**.

The three products have a price now. The sign **✓ 3 → 3** at the second stage says that three rows came in and three went out. Select a stage to see the rows after it,
under **After** and its name. What the stage added is marked there.

## One way to write the names

The second shop writes “LAMP” where the first one writes “Lamp”. To compare them, each row gets a name in small letters beside the real one:

1. Select the last stage. Choose **Add a stage**, and then **Set or change fields**.
2. Choose **Add to fields**, and call the new field `key`.
3. In the list below its name, choose `title`. The value beside it is from the last run, so you see what you get.
4. Choose **Add to clean**, and then `lower` in the new list.

## The second shop

1. Choose **Add a stage**, and then **Add what another source knows about each row**. This stage, `join`, has stages of its own, which get the rows of
   the other shop. The editor says what is still missing. That is fine until you are done here.
2. Select **No stages** below `join`, and add a bot as before: call it `Market`, with the address `http://localhost:8000/market.html`. **Run** it, **Pick** the name “CHAIR”,
   and choose **Extract the list of 3 rows** and **Extract these from all 3**. Go back to the flow.
3. Add a bot for each of these rows: call it `Offer`. **Run** it, **Pick** the price “112,00 €”, and choose **Extract its number**. rado sees that this shop writes
   a comma where the other has a point. Choose **Add emit** again, and go back.
4. Add the stage **Set or change fields**. Under **Change a field**, choose `name`. Then choose **Add to clean**, and `lower`.

Now say what belongs together. Select `join`:

1. Under `by`, choose `key`. In the list after “is equal to”, choose `name`, the field of the other shop.
2. Under `fields`, choose `td`. That is the price, called after the cell of the table that it was in. In the box after “as”, write `marketPrice`.

![The form of the stage “join”. Under “by”, the field key is compared with name there. Under “fields”, marketPrice is taken from td there.](pictures/flow-join-light.png)
![The form of the stage “join”. Under “by”, the field key is compared with name there. Under “fields”, marketPrice is taken from td there.](pictures/flow-join-dark.png)

Choose **Run**. The lamp and the chair have the price of both shops. The market has no clock, so its `marketPrice` is `null`, which means nothing.

## Only what changed

1. Select `join`, choose **Add a stage**, and then **Find what is new since the last run**.
2. Under `by`, choose `link`. It tells which product a row is about, in this run and the next. No two rows
   may share it: choose a second field too if they do.
3. Leave `only` as it is. It has `new` and `changed`, so all other rows stop here.
4. In `to`, write `change`. This field says which of the two it is.
5. The names in small letters were only for comparing. Open **Output**, and remove `key` with the ✕ beside it.

Choose **Run**. All three products are new. rado keeps them in a file beside the flow, `price-watch.store.jsonl`. Choose **Run** again: there are no rows, since nothing has changed.

Now let the shop lower a price. Open `examples/pages/product-1.html` in a text editor, change `49.00` to `45.00`, and save it. Choose **Run** once more, and only the lamp
is there:

| title | link | price | marketPrice | change |
|---|---|---|---|---|
| Lamp | http://localhost:8000/product-1.html | 45 | 54.9 | changed |

**Try** runs the flow with a few rows, and changes nothing in that file.

## See how it hangs together

The last button above the stages shows them as a graph. The second shop is a line of its own, which meets the first one at `join`. The numbers on the lines
say how many rows went through. Click one to see those rows.

![The end of the flow as a graph. The line of the first shop runs along the top, and that of the second shop comes from below to the stage “join”. After it is “store”. Each line has the number of its rows, 3.](pictures/flow-graph-light.png)
![The end of the flow as a graph. The line of the first shop runs along the top, and that of the second shop comes from below to the stage “join”. After it is “store”. Each line has the number of its rows, 3.](pictures/flow-graph-dark.png)

## Use the flow

It is saved already. This runs it without the editor, such as every morning, and writes what changed to a table:

```
rado run price-watch.json --store price-watch.store.jsonl --out changes.csv
```

## When something goes wrong

- **A value looks wrong:** select it in the table. Below, it says which step of which bot read it, with a button that opens that step.
- **A stage has a red ✗:** a bot failed there. Its form shows the error with the row, and **Open the bot there** opens the bot where it failed, with the same row.
  Mend it, go back, and run the flow again.
- **One bad row should not end the flow:** open **More** in the form of the stage, and set `onError` to `skip`. Then the row is left out, and the rest go on.
- **It takes long:** set `parallel` to `3` in the form of a bot that runs for each row, and three pages are open at a time. Think of
  [the site](many.md#going-easy-on-the-site) too.

There are more stages, such as for sorting, for leaving out rows, and for reading a table of your own. [Stages of flows](stages.md) has all of them.
