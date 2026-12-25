# Making a bot in the editor

This makes a bot that reads a list of products, and more about each from its own page. You need not write any JSON.

![The editor after a run. The site is at the top left and the steps of the bot are below it, with signs of how often each ran. On the right are the form of the selected step and the three rows that the bot gave.](pictures/editor-light.png)
![The editor after a run. The site is at the top left and the steps of the bot are below it, with signs of how often each ran. On the right are the form of the selected step and the three rows that the bot gave.](pictures/editor-dark.png)

Serve the example pages, and open the editor with a bot that is not there yet:

```
python3 -m http.server -d examples/pages
rado edit shop.json
```

The editor opens in your browser.

![The form for a new bot, with the name “shop” and the address of the first page.](pictures/create-light.png)
![The form for a new bot, with the name “shop” and the address of the first page.](pictures/create-dark.png)

Give the bot a name and the first page, `http://localhost:8000/products.html`, and choose
**Create**. The site shows above the steps. It is the page that the bot works in, and you can use it as in any browser: click, scroll and
type. F6 takes the keyboard back to the steps. If something does not work there, such as a login with
a passkey, choose **Window** above the site: it moves to a Chrome window of its own, and **Show the site here** brings it back. Logins stay.

Every change is saved at once, and Ctrl+Z takes it back. Steps are moved by dragging them. Everything else that can be done to a step is in its menu: click it with the right button, or choose the **⋯** on it. Select several with Ctrl or Shift and a click, to do it to all of them at once. Steps that are copied with Ctrl+C can be pasted in the editor of another bot with Ctrl+V. The form of a step shows what it needs and what is set; the rest is under **More**. Beside **Step** are the **Inputs**, **Output** and **Settings** of the bot. The
buttons above the steps run them, and are those that can be used now. The button at the top right changes between a light and a dark look.

The last button above the steps shows them as a graph instead of a list. The wheel scrolls it, and with Ctrl it zooms. A **+** on a line adds a step there, and a step is moved by dragging it to one. The editor opens with the view that you used last. Drag the borders between the parts to give the steps more room.

![The steps as a graph: boxes from left to right, joined by lines with a plus on each. The run is paused before the step “facts”.](pictures/graph-light.png)
![The steps as a graph: boxes from left to right, joined by lines with a plus on each. The run is paused before the step “facts”.](pictures/graph-dark.png)

The steps show the run: **✓ 4** ran four times, **↻ 3** went round three times, **! 1** had an error that the run went on after, **✗** failed, and **▶** or **Ⅱ** is where the run is. Point at a sign for the words, such as why a step failed. Open an earlier run under **Runs** to see that one on the steps.

## The list

1. Choose **Run**. The bot opens the page and pauses at its end, ready for more steps.
2. Choose **Pick**, and click the name of the first product in the site. While picking, clicks do nothing on the site.
   What can be done with the element shows beside it.

   ![The name “Lamp” is outlined in the site. Below it are its selectors and buttons, such as “Extract the list of 3 div” and “Extract its text”.](pictures/pick-light.png)
   ![The name “Lamp” is outlined in the site. Below it are its selectors and buttons, such as “Extract the list of 3 div” and “Extract its text”.](pictures/pick-dark.png)

3. Choose **Extract the list of 3 div**. The editor proposes a field for each text and link in the products, with the first values.
   Rename `title` to `name`, and untick `link`.

   ![A table of the proposed fields, with a tick, a name, a type and the first values of each. Only the first, “name”, is ticked: Lamp, Chair and Clock.](pictures/list-light.png)
   ![A table of the proposed fields, with a tick, a name, a type and the first values of each. Only the first, “name”, is ticked: Lamp, Chair and Clock.](pictures/list-dark.png)

4. Choose **Extract these from all 3**. The steps are added and run, and the rows appear under **Rows**.

## The page of each product

The rest is on another page, which has to be opened before the row is given out.

1. Select the step `emit` in the list of steps, and choose **Run again** and then **Run to selected**. The bot starts again, and pauses in the first product.
2. **Pick** the link "Details", and choose **Go to its page**. This adds a `visit` step, and the bot runs until it is on that page.
3. **Pick** the price, and choose **Extract its number**. **Pick** the description, and choose **Extract its text**.
4. **Pick** the first variant, and choose **Extract the list of 2 li**. Inside a loop, a list goes into a field of the row, here
   `variants`. Choose **Extract these from all 2**.

## What only some have

Choose **Continue**. The bot goes on with the other products, and pauses at the last with an error: it has no description. The page
is still there to look at.

![The run stopped at the third product. Its step has a red sign, and on the right it says that nothing matched “.description”. The two rows before it are kept.](pictures/error-light.png)
![The run stopped at the third product. Its step has a red sign, and on the right it says that nothing matched “.description”. The two rows before it are kept.](pictures/error-dark.png)

1. Tick **optional** for `description` in the form of the step, and choose **Retry**.
2. This product has no variants either. Before going on, select the step `each-2`, open **More** in its form, and set `onError` to
   `continue` and `timeout` to 1000, so that it does not wait long for them.
3. Choose **Continue**, and then **Run** to see the whole bot run from the start.

`rado run shop.json` now gives the same rows without the editor.

If the editor says that a row is output before something is put in it, drag `emit` until it is the last step of the loop.

## When it fails later

**Runs** shows the last runs of the bot, step by step. One that failed opens at the error, with a picture of the page as it was then.
