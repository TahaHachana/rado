# Steps

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

A bot is a list of steps, and `do` says of which type each one is. `rado steps` prints this list too, and `rado steps each` describes one of them.

| Step | What it does |
|---|---|
| [`goto`](steps/goto.md) | Open a URL in this page. |
| [`visit`](steps/visit.md) | Open a link or URL in a new tab, run steps there, and close it. The page stays as it is. |
| [`back`](steps/back.md) | Go back in the page's history. |
| [`forward`](steps/forward.md) | Go forward in the page's history, after `back`. |
| [`reload`](steps/reload.md) | Load the page again. |
| [`click`](steps/click.md) | Click an element. |
| [`hover`](steps/hover.md) | Move the mouse over an element, and leave it there. For menus that open under the mouse. |
| [`fill`](steps/fill.md) | Set a text field. |
| [`select`](steps/select.md) | Choose an option of a `<select>`. |
| [`check`](steps/check.md) | Tick or untick a checkbox, or choose a radio button. |
| [`press`](steps/press.md) | Press a key. |
| [`extract`](steps/extract.md) | Read values from the page into fields of the row. |
| [`set`](steps/set.md) | Set fields of the row, or variables. |
| [`js`](steps/js.md) | Run JavaScript in the page. |
| [`remove`](steps/remove.md) | Take elements out of the page, such as a banner that covers it. |
| [`style`](steps/style.md) | Set CSS properties of elements, over what the page says. |
| [`download`](steps/download.md) | Save a file that the page links to, shows or offers. |
| [`screenshot`](steps/screenshot.md) | Save a picture of what the window shows, of the whole page, or of an element, as a PNG. |
| [`pdf`](steps/pdf.md) | Save the page as a PDF. |
| [`upload`](steps/upload.md) | Put files in a file field. |
| [`session`](steps/session.md) | Keep a login from one run to the next, in the file that `rado run --session` names. |
| [`cookies`](steps/cookies.md) | Read, set, remove or clear cookies of a site. |
| [`emit`](steps/emit.md) | Output the row. |
| [`each`](steps/each.md) | Run steps for each matching element. Selectors in them are relative to the element. |
| [`paginate`](steps/paginate.md) | Run steps on each page of results: run them, click next, repeat until there is no next. |
| [`while`](steps/while.md) | Repeat steps while a condition holds. |
| [`each_option`](steps/each_option.md) | Choose each option of a `<select>` in turn, and run steps for it. `${loop.option}` is its text and `${loop.value}` its value. |
| [`load_more`](steps/load_more.md) | Click a button that loads more until it is gone. |
| [`scroll`](steps/scroll.md) | Scroll to an element, or down until nothing new loads. |
| [`within`](steps/within.md) | Make selectors in steps relative to an element. |
| [`if`](steps/if.md) | Run steps only when a condition holds. |
| [`try`](steps/try.md) | Run alternatives in order until one succeeds. |
| [`wait`](steps/wait.md) | Wait for a condition, or for a time. |
| [`fail`](steps/fail.md) | End the run as failed. |
| [`stop`](steps/stop.md) | End the run as successful. |

## Keys of every step

| Key | Takes | What it means |
|---|---|---|
| `id` | a lowercase letter, then lowercase letters, digits, _ or - | **Required.** The step's name in logs, breakpoints and errors. Unique in the bot. |
| `note` | text | Optional. A comment. It has no effect. |
| `onError` | "fail" or "continue" or "skip" | Default: `"fail"`. What happens when the step fails.<br>`"fail"`: End the run.<br>`"continue"`: Go to the next step.<br>`"skip"`: End this iteration of the loop. |
| `retry` | whole number, 0 or more | Default: `0`. Extra attempts before `onError` applies. |
| `timeout` | whole number, 0 or more | Optional. Milliseconds to wait for what the step needs; the bot's setting when left out. |
