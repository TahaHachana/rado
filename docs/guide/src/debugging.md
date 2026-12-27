# Mending a broken bot

Sites change, and then selectors stop matching. This takes a bot that looks for the price in the wrong place, as if the site had changed, finds out why it
fails, and mends it.

Get and serve the [example pages](editor.md#start). Then make the broken bot, and run it:

```
sed 's/"\.price"/".cost"/' examples/list-detail.json > shop.json
rado run shop.json
```

On Windows, `sed` comes with Git: use the terminal “Git Bash”. The bot fails after 10 seconds, since the price might have come late:

```
error: facts in products[0]: price: nothing matched .cost within 10000 ms (not_found)
```

That is the step `facts`, in the first round of the loop `products`. It looked for the field `price` with the selector `.cost`, and found nothing.

## What happened

Every run is kept for a while, also those without the editor. Open the bot there:

```
rado edit shop.json
```

Choose **Runs** at the bottom. The last run opens at the step that failed, with a picture of the page as it was then, and its HTML. The price is there, so the
page is the right one. Only the selector is wrong.

If the picture shows something else, such as a login, a banner or an empty page, then the reason is another one: see [Common problems](problems.md).

## Mending it

1. Choose **Run**. The bot fails at the same place, but the page stays open now.
2. Choose **Pick**, and click the price. Choose **Put the selector in the selected step**. The editor knows which field failed, and says “It is the selector
   of price in facts now”.
3. Choose **Retry**. The step runs again, on the same page, and works.
4. Choose **Continue**. The bot goes on where it was, and gives all three rows.

Everything is saved already, so `rado run shop.json` works again too.

## Without a screen

On a computer without a screen, `rado trace --failed` shows the steps that failed in the last run, and `rado trace --event 5` all about the step with that number, with the files that
have the page as it was. [`rado trace`](commands/trace.md) has more, and [`rado debug`](commands/debug.md) goes through a bot in the terminal. An agent does the
same through [`rado mcp`](agents.md).
