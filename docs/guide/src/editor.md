# Making a bot in the editor

This bot reads a list of products, and more about each from its own page. You need not write any JSON. If you have not used rado yet, start
with [First rows](first.md).

![The editor after a run. The site is at the top left and the steps of the bot are below it, with signs of how often each ran. On the right are the form of the selected step and the three rows that the bot gave.](pictures/editor-light.png)
![The editor after a run. The site is at the top left and the steps of the bot are below it, with signs of how often each ran. On the right are the form of the selected step and the three rows that the bot gave.](pictures/editor-dark.png)

The site is at the top left, and the **steps** of the bot are below it. At the top right is the form of the selected step, and below it
what the run gave.

## Start

The products are on small example pages that come with rado's source code. Get it, and serve the pages on your computer. This needs
[Git](https://git-scm.com) and [Python](https://www.python.org). On Windows, write `python` rather than `python3`:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

Leave that running. In another terminal, open the editor with a bot that is not there yet:

```
rado edit shop.json
```

![The form for a new file. “A bot” is chosen rather than “A flow”, with the name “shop” and the address of the first page.](pictures/create-light.png)
![The form for a new file. “A bot” is chosen rather than “A flow”, with the name “shop” and the address of the first page.](pictures/create-dark.png)

Leave it at a bot with the name `shop`, give it the first page `http://localhost:8000/products.html`, and choose **Create**.

## The list

1. Choose **Run**. The bot opens the page and pauses at its end, ready for more steps.
2. Choose **Pick**, and click the name of the first product, “Lamp”. While you pick, clicks do nothing on the site itself. The editor shows
   what can be done with the element:

   ![The name “Lamp” is outlined in the site. Below it are buttons for what can be done with it. The main one is “Extract the list of 3 items”, and another “Extract its text”.](pictures/pick-light.png)
   ![The name “Lamp” is outlined in the site. Below it are buttons for what can be done with it. The main one is “Extract the list of 3 items”, and another “Extract its text”.](pictures/pick-dark.png)

3. Choose **Extract the list of 3 items**. The editor proposes a field for each text and link in the products, with their first values.
   Rename `title` to `name`, and untick `link`:

   ![A table of the proposed fields, with a tick, a name, a type and the first values of each. Only the first, “name”, is ticked: Lamp, Chair and Clock.](pictures/list-light.png)
   ![A table of the proposed fields, with a tick, a name, a type and the first values of each. Only the first, “name”, is ticked: Lamp, Chair and Clock.](pictures/list-dark.png)

4. Choose **Extract these from all 3**. Three steps are added and run, and three rows appear under **Rows**. `each` goes through the
   products, `extract` reads the name of one, and `emit` gives out its row.

Under **More**, the editor offers several ways to find what you picked again, the best first. Choose another if the first does not fit all
products. `div.product > a` is any link in a product. One with a text of this product in it, such as `text_is('Lamp')`, finds only this one, and one
with `nth-of-type(3)` counts, so it finds something else where a line is missing.

## The page of each product

The price is on the page of the product. The bot has to open that page before it gives out the row, so go back to that moment:

1. Click the step `emit`. Choose the **▾** beside **Run again**, and then **Run to selected**. The bot starts again, and pauses in the first product.
2. **Pick** the link “Details” of the lamp, and choose **Go to its page**. This adds a `visit` step, and the bot is on the page of the lamp now.
3. **Pick** the price, and choose **Extract its number**.
4. **Pick** is still on, and stays on until the bot goes on. So only click the description, and choose **Extract its text**. Choosing **Pick**
   again would turn it off, and a click would then go to the site.
5. Click the first variant, “White”, and choose **Extract the list of 2 items**. A list inside a product goes into one field of its row, here
   `variants`. Choose **Extract these from all 2**.

The bold names in the form of `extract` are those of the fields, and of the columns later. Write another there if one says little. The run under way still has the
old name, so choose **Run again** afterwards.

## What only some have

Choose **Continue**. The bot goes on with the chair and the clock, waits ten seconds, and stops with an error:

![The run stopped at the third product. Its step has a red sign, and on the right it says that nothing matched “p.description”. The two rows before it are kept.](pictures/error-light.png)
![The run stopped at the third product. Its step has a red sign, and on the right it says that nothing matched “p.description”. The two rows before it are kept.](pictures/error-dark.png)

The clock has no description. The page is still there to look at, and the run can go on once the step is mended:

1. In the form of the step, tick **optional** for `description`. Choose **Retry**.
2. The clock has no variants either. Select the step `each-2` and open **More** in its form. Set `onError` to `continue`, so that the bot goes
   on without them, and `timeout` to `1000`, so that it waits for them only a second.
3. Choose **Continue**.

## Use the bot

**Save as CSV** above the rows downloads them as a table, and beside it they can be had as JSON. That takes all rows of the run, also where the
table shows only the last 1,000.

The bot is saved already. `rado run shop.json` gives the same rows without the editor, and says that it went on without the
variants of the clock:

```json
{"name":"Lamp","price":49.0,"description":"A lamp for the desk.","variants":[{"text":"White"},{"text":"Black"}]}
{"name":"Chair","price":120.5,"description":"Sits four hours without a creak.","variants":[{"text":"Oak"}]}
{"name":"Clock","price":18.0,"description":null,"variants":null}
```

`rado run shop.json --out shop.csv` writes them as a table.

To get the terminal of the editor back, close the editor's tab. The editor ends a minute later.

## A list over many pages

Many lists go on behind a link such as “Next”. The quotes of the example pages are on three pages. Start another bot:

```
rado edit quotes.json
```

1. Call it `quotes`, give it the first page `http://localhost:8000/quotes-1.html`, and choose **Create**. Then choose **Run**.
2. **Pick** the text of the first quote, and choose **Extract the list of 2 items**. Then choose **Extract these from all 2**. These are the rows of the
   first page.
3. **Pick** is still on, so click the link “Next”, and choose **Go through the pages with it**. This adds the step `paginate`, and puts
   the loop into it: what is in there is done on every page.
4. Choose **Run again**.

Now there are five rows, from all three pages. Where a list has thousands of pages, set `max` of `paginate` to how many you want at most.

This works for a bot that opens the page of each item too, like `shop` above. Make that first. Then click its loop `each`, choose the **▾** beside **Run again** and
**Run to selected**, and **Pick** the link “Next” there.

On a site of somebody else, set `delay` under **Settings** to `1000` before the first long run. The bot then waits a second between pages.

A list that grows as you scroll, or has a button for more, needs another step:
[Common problems](problems.md#rows-are-missing) has both.

## Finding your way

**The steps**

- Drag a step to move it. All else is in its menu: click it with the right button, or choose the **⋯** on it.
- Select several with Ctrl or Shift and a click, and do something to all of them at once.
- Ctrl+C copies steps, and Ctrl+V pastes them, also in the editor of another bot. Ctrl+Z takes back any change.
- The form shows what a step needs and what is set. The rest is under **More**. The **Inputs**, **Output** and **Settings** of the bot are beside
  **Step**.

**The signs on them**

| Sign | Meaning |
|---|---|
| **✓ 4** | It ran four times |
| **↻ 3** | The loop went round three times |
| **! 1** | It had an error, and the run went on |
| **✗** | It failed |
| **⚠** | There is a warning |
| **▶** or **Ⅱ** | The run is here |

Point at a sign to read more, such as why a step failed.

**List or graph**

The last button above the steps shows them as a graph. The wheel scrolls it, and with Ctrl it zooms. A **+** on a line adds a step there. The
editor remembers which view you used last.

![The steps as a graph: boxes from left to right, joined by lines with a plus on each. The run is paused in the step “visit”, and “each-2” is selected.](pictures/graph-light.png)
![The steps as a graph: boxes from left to right, joined by lines with a plus on each. The run is paused in the step “visit”, and “each-2” is selected.](pictures/graph-dark.png)

**The site**

- It is the page that the bot works in. Use it as in any browser: click, scroll, type and log in. F6 takes the keyboard back to the steps.
- If something does not work there, such as a login with a passkey, choose **Open in a window** above it. The site moves to a Chrome window of its own, and
  **Show the site here** brings it back. Both end the run, but logins stay.

**The look**

Drag the borders between the parts to give one of them more room. The button at the top right changes between a light and a dark look.

## When something goes wrong

- **Rows are missing:** the list may go on [on other pages](#a-list-over-many-pages), or [as you scroll](problems.md#the-list-grows-as-you-scroll).
- **A row comes out empty or too early:** `emit` has to be the last step of the loop. Drag it there.
- **The bot fails some days later:** open **Runs**. It has the last runs, step by step, and one that failed opens at the error, with a picture of the
  page as it was then. [Mending a broken bot](debugging.md) goes through that.
