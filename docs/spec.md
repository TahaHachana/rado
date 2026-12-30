# rado specification

Status: **draft 2**, 2026-12-24. Nothing here is built yet.
Background: [dexi.io study notes](research/dexi.md).

rado is a web scraping tool in Rust. A **bot** is a JSON file describing what to do in a browser. A **runner**
executes it in Chrome and produces rows. An **editor** helps people build and debug bots. AI agents get the
same abilities through a command line and MCP.

Goals, in order when they conflict:

1. **Debuggable:** any failure can be explained from what the run recorded, without running it again.
2. **Usable by people and agents alike:** same file, same operations, same errors.
3. **Fast:** time goes to the website, not to rado.

Not goals for now: hosted service, scheduling, user accounts, browsers other than Chromium, solving CAPTCHAs,
evading bot detection.

## 0. How we work

1. **Spec:** read it, and change it first when behaviour changes.
2. **Board:** create or update cards in `kanban.json`. Each card names the requirement IDs it covers.
3. **Code:** build the card. Each requirement gets at least one test that names its ID.

- IDs (`BOT-3`) are permanent. A dropped requirement is marked *removed*, and its number is not reused.
- The spec says what is true when done. Progress lives only on the board.
- If code and spec disagree, that is a bug in one of them. Decide which, and fix it in the same change.
- `(M1)` is the milestone a requirement belongs to; see section 10.

## 1. Architecture

| Crate | Holds | Milestone |
|---|---|---|
| `rado-cdp` | Chrome driver: launch, connect, pages, frames, input, network | M1 |
| `rado-bot` | Bot format: types, step definitions, validation, JSON Schema, formatting | M1 |
| `rado-run` | Runner: executes a bot, emits rows and events, debug control | M1 |
| `rado` | The `rado` command | M1 |
| `rado-mcp` | MCP server for agents | M3 |
| `rado-editor` | Local web server and UI | M4 |

- **ARC-1 (M1)** `rado-bot` does no I/O and does not depend on the browser, so bots can be validated anywhere.
- **ARC-2 (M1)** Each step type is defined once, in `rado-bot`: name, fields, types, defaults, help. The
  validator, JSON Schema, CLI help, MCP and editor forms are all derived from that definition.
- **ARC-10 (M1)** The crates are on crates.io, all with the same version, and `cargo install rado` installs the command.
  They are under MIT or Apache-2.0, at the user's choice; `rado-cdp` also carries the notices of agito (MIT) and of
  Chrome's protocol (BSD), whose descriptions are in the generated types. Tests and protocol files are not in the packages.
- **ARC-3 (M2)** CLI, MCP and editor control runs through one debug interface (section 6). None has private abilities.

### What we take from agito

agito will no longer be maintained, so `rado-cdp` is where this code lives from now on.

- **ARC-4 (M1)** `rado-cdp` is a trimmed copy of agito, not a dependency. It records the source commit and keeps
  agito's MIT notice.
- **ARC-6 (M1)** The driver can be maintained from this repository alone: the CDP type generator, its protocol files, and
  agito's tests for the modules we take are copied too.

| Take | Leave |
|---|---|
| `transport`, `launch`, `browser`, `context`, `page`, `frame`, `handles`, `locator`, `selectors`, `input`, `network`, `files`, `storage`, `bindings`, `error`, the fake socket in `testing` | `harness`, `expect`, macros, `plugin`, `coverage`, `accessibility`, `performance`, `video`, `tracing_recorder`, `permissions`, `config`, recorder and codegen |

The modules we take are about 13,500 of the engine's 21,200 lines, before trimming. `page`, `context` and `locator`
use some of the modules we leave, so those links must be cut. From `agito-protocol` we keep only the CDP
domains in use.

Later milestones can copy from agito's other crates: page snapshots from `agito-mcp` (AGT-4), and element capture and
selector inference from `agito-recorder` (EDT-4, EDT-6).

- **ARC-5 (M1)** Connecting to an `http://` debugging address works with current Chrome. agito's version waits for
  the connection to close and times out; it must stop after `Content-Length`.
- **ARC-7 (M1)** The navigation timeout covers the whole navigation. agito's version starts it once the server has
  answered, so a server that never does could hold a run for a minute.
- **ARC-8 (M1)** A click or key press that makes its page close itself succeeds. In agito's version it sometimes failed,
  when the page was gone before Chrome confirmed it.
- **ARC-9 (M1)** The mouse acts on an element only where it reaches the element, something inside it, or its label or
  control. agito's version also accepted anything beside the element, so a click could go to an overlay.

## 2. Bot format

```json
{
  "rado": 1,
  "name": "books",
  "inputs": {
    "maxPages": { "type": "integer", "default": 2 }
  },
  "output": {
    "title": { "type": "string", "required": true },
    "price": { "type": "number" },
    "url": { "type": "url" },
    "description": { "type": "string" }
  },
  "steps": [
    { "id": "open", "do": "goto", "url": "https://books.toscrape.com/" },
    { "id": "pages", "do": "paginate", "next": "li.next a", "max": "${input.maxPages}", "steps": [
      { "id": "books", "do": "each", "at": "article.product_pod", "steps": [
        { "id": "card", "do": "extract", "fields": {
          "title": { "at": "h3 a", "get": "attr:title" },
          "price": { "at": ".price_color", "clean": [{ "replace": ["[^0-9.]", ""] }] },
          "url": { "at": "h3 a", "get": "attr:href" }
        } },
        { "id": "detail", "do": "visit", "url": "${row.url}", "onError": "continue", "steps": [
          { "id": "desc", "do": "extract", "fields": {
            "description": { "at": "#product_description:next", "optional": true }
          } }
        ] },
        { "id": "save", "do": "emit" }
      ] }
    ] }
  ]
}
```

- **BOT-1 (M1)** One bot is one UTF-8 JSON file. `rado` is the format version, and a runner refuses versions it
  does not know.
- **BOT-2 (M1)** Steps run in the order written. Loops and conditions contain their steps in `steps`; there are no
  `next` pointers.
- **BOT-3 (M1)** Every step has an `id` that is unique in the bot and matches `[a-z][a-z0-9_-]*`. Logs, breakpoints
  and errors refer to it.
- **BOT-4 (M1)** Unknown keys, wrong types and unknown step types are errors. All problems are reported at once, each
  with its JSON path, line, and a suggestion when one is close. A key given twice is an error too. `rado check bot.json`
  prints them (`-` reads standard input); with `--json` it prints `{ "ok": false, "errors": [...] }`.
  An empty selector or `url` is an error too, since no run could use it.
- **BOT-5 (M1)** Settings left at their default are omitted. `rado fmt` writes one canonical form, and formatting twice
  changes nothing. Each step starts on its own line, and other values stay on one line when they fit in 100 columns. It
  rewrites the file, or with `-` goes from standard input to standard output; `--check` only says whether it would change
  anything (exit 1). A bot with problems is left as it is.
- **BOT-6 (M1)** `rado schema` prints a JSON Schema for the format.
- **BOT-7 (M1)** `inputs` and `output` declare fields by type: `string`, `integer`, `number`, `boolean`, `datetime`, `url`,
  `file`, `list` (with `items`) and `object` (with `fields`). Inputs can have `default`, `required` and `secret`.
- **BOT-8 (M1)** Optional `settings`: `viewport`, `userAgent`, `locale`, `headers`, `timeout`, `navigationTimeout`, `delay`
  between navigations, `block` (`urls`: patterns; `types`: `image`, `media`, `font`, `stylesheet`, `script`), `initScript`, `proxy`, and from M5 `robots` (RUN-10).
  - Only requests that `block` may be about wait for rado: those of its `types`, and those whose address may fit its `urls`. All others go on without it (PERF-7). Frames whose address fits `urls` are blocked too, and so are pages. In frames it holds from their first request on, also in those of other sites.
- **BOT-9 (M1)** Any step may have `note`, a comment that has no effect.

### Values

- **VAL-1 (M1)** Strings may contain `${...}`: `input.x`, `row.x`, `var.x`, `loop.index` (from 0), `run.id`, `run.time`, and in `each_option` `loop.option` and `loop.value` (STP-18).
  `$${` is a literal `${`. A string that is only one reference keeps the value's type, so numbers and true/false can also
  be given as one reference: `"max": "${input.maxPages}"`. JavaScript, regular expressions, date formats and `note` are
  taken as written, since `${` has its own meaning there: scripts read `input`, `row` and `vars` instead. Lists and objects become JSON inside text. A value that is missing or
  null is an error there, `invalid_value`, instead of an empty text. In a selector, a value inside quotes is always taken as text.
- **VAL-2 (M1)** References to undeclared inputs or fields are validation errors, not run-time surprises. So is filling a field
  that `output` does not declare, reading a variable that no step sets, `loop.index` outside a loop, `loop.option` and `loop.value` outside `each_option`, and anything but
  `input` and `run` in `settings`. Values a bot needs but does not output go in variables.
- **VAL-3 (M1)** There is no expression language. Anything beyond substitution uses a `js` step.
- **VAL-4 (M4)** A valid bot can still do something for nothing: put a value in the row when no `emit` outputs the row after that, and nothing reads
  the value. So do a field of the output that no step fills, unless it has a default or no step fills any, `parallel` (RUN-7) on a loop without `visit`, and a variable set in such a loop and read after it. That is a warning, not an error. The bot runs as it is; `rado check` prints warnings (as `warnings` with `--json`), and so do the
  MCP server's `check` and the editor, at the step that is to be moved.

### Rows

- **ROW-1 (M1)** `extract`, `set` and similar steps put fields in the current row. `emit` outputs a copy of the row.
- **ROW-2 (M1)** Each loop iteration starts with a copy of the row as it was before the loop, and its changes are
  dropped when it ends. Fields set before a loop therefore appear in every row; nothing leaks between items.
- **ROW-3 (M1)** Only loops do this. `visit`, `within`, `if` and `try` write to the surrounding row.
- **ROW-4 (M1)** `each`, `while` and `each_option` with `"into": "variants"` add one object per iteration to that list field instead. In such a loop
  the row is that new object: it starts empty, and its fields are those declared for the list's items.
- **ROW-5 (M1)** `emit` converts values to their declared types. A missing required field or a failed conversion is an
  error on the `emit` step that names the field and value. A row has every declared field, in the declared order, with null
  for those not set. Texts that hold a number or `true`/`false` convert to one; numbers become text. A `datetime` is written
  in ISO 8601, and a `url` is absolute. `emit` inside a loop with `into` is a validation error. Inputs convert the same way.
- **ROW-6 (M1)** Relative URLs extracted into a `url` field become absolute, after `clean`.

## 3. Selectors

- **SEL-1 (M1)** A selector is a CSS string, `xpath=...`, or a list of these tried in order. The trace records which one
  matched.
- **SEL-2 (M1)** dexi's CSS extensions work and can be chained:
  - move: `:self`, `:parent`, `:next`, `:prev`, `:closest(css)`
  - pick: `:first`, `:last`, `:eq(n)`, `:visible`
  - text, ignoring case: `:text(x)`, `:text_is(x)`, `:text_contains(x)`, `:text_start(x)`, `:text_end(x)`, `:text_matches(regex)`

  They work on everything matched so far: `li:first` is the first of all matching `li`, and `:eq(0)` equals `:first`. After
  one, a selector goes on from what it gave: `h2:next > a`. In `a, b` each side is separate. They cannot be inside
  another pseudo-class, such as `:not(:visible)`. `:text` is short for `:text_contains`. Text is that of the element and
  everything in it, with runs of whitespace as one space; it can be quoted, and `text_matches` takes a JavaScript regex.
- **SEL-3 (M1)** Inside `each` and `within`, selectors are relative to the current element. A leading `:page` searches
  the whole page: `:page h1`. A selector can start from the element itself: `> a`, `:self`, `:parent`. Inside `visit`, they are relative to the new page.
- **SEL-4 (M1)** `>>` enters an iframe or shadow root: `iframe#pay >> input`. Crossing is always explicit.
  It enters every match that has a document or an open shadow root. XPath does not work in shadow roots.
- **SEL-5 (M1)** Steps act on the first match. When a step's selector matches several elements, the trace records how many.

## 4. Steps

**STP-1 (M1)** Every step accepts:

| Key | Meaning | Default |
|---|---|---|
| `onError` | `fail` ends the run; `continue` goes to the next step; `skip` ends this loop iteration | `fail` |
| `retry` | Extra attempts before `onError` applies | 0 |
| `timeout` | Milliseconds to wait for what the step needs | 10000; navigation 30000 |

`skip` outside a loop is a validation error.

An error in a nested step that nothing absorbs fails the step that holds it, whose own `retry` and `onError` then apply. The
error still names the innermost step. Each attempt starts with the row and variables as they were before the first. A
`fail` step and a lost browser always end the run.

**STP-2 (M1)** Steps wait for what they need: the element exists and, for actions, is visible, enabled, still and
uncovered. What is folded away, such as in a closed `<details>`, is not visible, here and for `:visible`. There is no general "wait until the page is idle": `goto` is done when the document is parsed, and fails with
`http_error` on a status of 400 or more. An `each` that finds no elements in time fails with `not_found`.
When an action such as `click` or `press` makes the page open another, the step waits for it in the same way, with
`navigationTimeout`. A page that only navigates later, after a request of its own, needs a `wait`. One that a script leaves
while it still loads, as when a login is asked for, is followed to the page that it goes to.

### Milestone 1

| Step | Does | Keys |
|---|---|---|
| `goto` | Open a URL in this page | `url` |
| `visit` | Open a link or URL in a new tab, run `steps` there, close it | `url` or `at`, `steps` |
| `back` `reload` | History back; reload | |
| `click` | Click | `at`, `button`, `js` |
| `fill` | Set a text field | `at`, `value` |
| `select` | Choose a `<select>` option | `at`, `option`, `closest` |
| `check` | Tick or untick | `at`, `checked` |
| `press` | Press a key | `key`, `at` |
| `extract` | Read values into fields | `fields` |
| `set` | Set fields or variables | `fields`, `vars` |
| `js` | Run JavaScript in the page | `code`, `at`, `to` |
| `emit` | Output the row | |
| `each` | Repeat for each element | `at`, `steps`, `skip`, `skipLast`, `every`, `max`, `into`, `restore`, `parallel` |
| `paginate` | Run `steps`, click next, repeat until there is no next | `next`, `max`, `steps` |
| `load_more` | Click a button until it is gone | `at`, `max`, `pause` |
| `scroll` | To an element, or down until nothing new loads | `at` or `until: "end"`, `max`, `pause` |
| `within` | Make an element the scope for `steps` | `at`, `steps` |
| `if` | Choose by condition | `when`, `steps`, `else` |
| `try` | Run alternatives in order until one succeeds | `any`: list of step lists |
| `wait` | Wait for a condition or a time | `for` or `ms` |
| `fail` `stop` | End the run as failed / as successful | `message` |

- **STP-3 (M1)** `extract` fields take `at` (default: current element), `get`, `all`, `clean` and `optional`.
  `get` is `text` (default), `html`, `value`, `attr:NAME`, `css:NAME`, `count` or `exists`. `all` returns a list. A missing element is
  an error unless `optional`, which gives null, or an empty list with `all`. So is an attribute, value or style that the
  element does not have. The step waits until everything that is not optional is there, then reads all fields at the same
  moment. It does not wait for optional fields, `count` or `exists`; put a `wait` before it if they load late.
  - The text is that which the page shows, together with what is folded away in it, such as in a closed `<details>`, as a person would open that to read it, and with what `content-visibility: auto` leaves out until it is scrolled to. What picking proposes has it too (EDT-5).
- **STP-4 (M1)** `clean` is a list applied in order: `trim`, `strip_html`, `replace`, `match`, `prefix`, `suffix`, `lower`, `upper`,
  `cut_before`, `cut_after`, `round`, `floor`, `ceil`, `date`. Text from `get: "text"` is already trimmed.
  Operations without arguments are written as a string, `"trim"`; the others as an object with one key: `{ "replace": [regex,
  replacement] }`, `{ "match": regex }` (keeps the first group, or the whole match), `{ "prefix": text }`, `{ "suffix": text }`,
  `{ "cut_before": text }` and `{ "cut_after": text }` (the text itself goes too), `{ "round": decimals }`, `{ "date": format }`.
  Lists are cleaned item by item, and null stays null. `round`, `floor` and `ceil` give a number, and `date` gives ISO 8601. A
  `match` that finds nothing is an error, or null if the field is `optional`. `cut_before` and `cut_after` change nothing when
  the text is not there. `strip_html` also decodes entities such as `&amp;`.
- **STP-10 (M4)** `clean` also has `{ "number": mark }`, where the mark is what stands before the decimals: `{ "number": "," }` reads
  `1.136,75 €` as 1136.75, and `{ "number": "." }` reads `$1,136.75` as the same. It takes the first number in the text, with its
  minus sign. Points, commas, spaces and apostrophes that are not the mark only group digits, and the last group must have three: `51.77` is
  an error with the mark `,`, not 5177. A text without a number is an error, or null if the field is `optional`.
- **STP-5 (M1)** Conditions, for `if` and `wait`: `exists`, `missing`, `equals`, `matches`, `js`, combined with `all`, `any`, `not`.
  A condition is an object with one key: `{ "exists": selector }`, `{ "missing": selector }`, `{ "equals": [a, b] }`,
  `{ "matches": [text, regex] }`, `{ "js": code }`, `{ "all": [conditions] }`, `{ "any": [conditions] }`, `{ "not": condition }`.
  `exists` does not need the element to be visible: use `:visible`. `equals` compares a text with a number or `true`/`false` by how
  they are written, so `"5"` equals `5`. `js` is as in STP-6, with the current element
  as `el`. `if` looks once and does not wait; put a `wait` before it if the page is still loading.
- **STP-6 (M1)** `js` sees `input`, `row` and `vars` as read-only copies, and `el` when `at` is given. Its return value goes to the
  field or variable named in `to`, written `row.NAME` or `var.NAME`. The code is an expression, or a function body with
  `return`; promises are awaited, for `timeout` at most. Errors give the line in the code. A step whose code opens another
  page waits for it, as STP-2 says of actions. Code with a syntax error fails with `invalid_value`, before any of it runs.
- **STP-9 (M1)** `try` runs its alternatives in order until one ends without an error. Each starts with the row, the variables
  and the current element as they were before `try`, but with the page as the one before left it; rows output by then
  stay. If all fail, the error is `all_failed`, with their errors in `errors`. `skip`, `stop` and `fail` work through it.
- **STP-7 (M1)** `paginate` stops when `next` is missing, hidden or disabled, at `max`, or when the click changes neither URL nor
  content. The trace records which. The rules in full:
  - `next` is disabled if it is in the way of HTML or ARIA, or if it or its parent has the class `disabled`.
  - After a click that opens a page, its steps start from the whole page. After one that changes the page in place, they
    start once the content is new, its requests have ended and it stays the same for a moment.
  - A button that is missing and a page that does not change are given until nothing has loaded for a second, or until
    `timeout`. Requests from before the click or scroll count for 5 seconds, since some stay open. Content is all text, links and images in the document of `next`, so a page with a clock needs `max`.
  - If steps leave a page, the runner returns to it before it clicks, as in NAV-2.
  - `load_more` ends for the same reasons. `scroll` with `until: "end"` ends when the page grows no more; it scrolls the
    page, or its largest scrollable element if the page itself does not scroll. For both, `max` counts clicks or scrolls. The second in which nothing loads starts once Chrome has drawn the page after the
    scroll, for which it is given up to 5 seconds, since many pages load more only then. Before `scroll` believes that the page has ended, it scrolls back a little and to
    the end once more, as some pages miss it the first time.
- **STP-8 (M1)** `select` waits for the option too. With `closest` it takes the most similar one, ignoring case. `click` with
  `js` works on hidden and covered elements. `back` without a page to go back to is an error.

### Milestone 5

| Step | Does | Keys |
|---|---|---|
| `download` | Save a file that the page links to, shows or offers | `at` or `url`, `click`, `name`, `max`, `to` |
| `screenshot` | Save a picture of the window, the whole page or an element | `at` or `full`, `name`, `to` |
| `pdf` | Save the page as a PDF | `paper`, `landscape`, `name`, `to` |
| `upload` | Put files in a file field | `at`, `files` |
| `session` | Load, save or clear a login | `action` |
| `cookies` | Read, set, remove or clear cookies | one of `read`, `set`, `remove`, `clear`; `url`, `to` |
| `hover` | Move the mouse over an element | `at` |
| `forward` | History forward | |
| `remove` | Take elements out of the page | `at`, `optional` |
| `style` | Set CSS properties of elements | `at`, `set`, `optional` |
| `while` | Repeat while a condition holds | `when`, `steps`, `max`, `first`, `into` |
| `each_option` | Repeat for each option of a `<select>` | `at`, `steps`, `skip`, `max`, `into` |

- **STP-11 (M5)** `download` saves one file in the run's files folder (RUN-8).
  - With `at`, it saves what the element's `href` or `src` leads to; with `url`, that address. With `"click": true` it clicks the element instead,
    and saves the file that the page then offers, for links that work only by JavaScript. That, and `data:` and `blob:` addresses, do not work in a browser joined with `--connect`, whose own
    downloads are left alone.
  - The site gets the same cookies and referrer as when a person follows the link. SAF-3 applies. A status of 400 or more is an `http_error`.
  - `timeout` counts until the file starts to arrive, and again whenever nothing arrives. `max` is the most megabytes, 100 by default; a
    larger file is `too_large`, and nothing of it is kept. Nor is a part of a file that broke off, which is `download_failed`.
- **STP-12 (M5)** `screenshot` writes a PNG: what the window shows, the whole page with `full`, or the element `at`. `pdf` prints the page on `paper` (`A4` by default,
  or `A3`, `A5`, `letter`, `legal`) with its backgrounds. Neither is taken while a filled secret is on the page (SAF-1): that is an error,
  `secret_visible`, since the bot asked for a file that it does not get. Both first wait for the pictures and fonts of the page, for which `goto` does not; after `timeout` they go on without
  them, and the trace says so. An element is taken whole, even if it is larger than the window. The file is named after the step unless `name` says otherwise, and always ends in `.png` or `.pdf`.
- **STP-13 (M5)** `upload` puts files in a file field, or in the one that opens when the element `at` is clicked. `files` is one or a list, and each is `${input.NAME}`, an input of
  the type `file`, or `${row.NAME}` or `${var.NAME}` with a file that this run saved. Everything else is an error, so a bot cannot name a file on the
  computer itself (SAF-7).
  - A path given as an input is relative to the current directory, or to the server's folder over MCP. The file must exist when the step runs.
  - A file field may be hidden, as styled ones are, but not disabled. For anything else, the step clicks it, and `timeout` counts until a field opens. Several files need a field that takes several.
  - If the page then goes on to another, the step waits for that, as after a click.
- **STP-14 (M5)** `session` keeps a login from one run to the next, in the file that the person names with `--session file`. It holds the cookies, and the local storage of the sites that
  the run opened. `"action": "load"` puts them in the browser, `save` replaces the file with what the browser has now, and `clear` empties the
  browser and leaves the file. If there is no such file yet, `load` does nothing. The file is replaced at once, so runs in parallel can share it. So a bot loads, opens the page, signs in only `if` it has to, and saves.
  Without `--session`, `load` and `save` do nothing, and the run says so.
  Sites that the browser has left count too. `clear` is an error with `--connect` and `--profile`, since it would sign the person out of every site. A file that `session` did not save is an
  error before the run starts, so a name given by mistake replaces nothing.
- **STP-15 (M5)** `cookies` works on the site of the current page, or that of `url`, which a bot needs to set a cookie before its first `goto`. `"read": name` gives the value to
  `to`, or null; `"set": { name: value }` sets them until the run ends; `"remove": name` removes one, and `"clear": true` all of that site. It never touches
  other sites.
  - The cookies of a site are those that a browser sends to its host, whatever their path, also those that scripts cannot see. So on `www.shop.test` that is a cookie of `.shop.test` too, but not one of
    `api.shop.test`. As in any browser, ports do not count.
  - Of several cookies with one name, `read` gives the one that is sent to the address, or else any. `remove` removes them all, and is no error without any.
  - A cookie that is set is for the whole host, is seen by scripts, and takes the place of those with its name. With `--connect` it stays until that browser is closed.
  - Without `url` before the first page, the step fails.
- **STP-16 (M5)** `hover` waits as `click` does, and leaves the mouse there, so that a menu stays open for the next step. `forward` without a page to go to is an
  error, like `back`. `remove` and `style` change every match, not only the first, and only until the page is loaded again. They wait for one and fail
  without it, unless `optional`. `style` wins over the style sheets of the page.
  - With `optional` they do not wait, as `extract` does not (STP-3): what is not there yet is left alone.
  - `set` has the names of CSS, such as `background-color`. A property or value that Chrome does not know is an error, and then nothing is changed.
- **STP-17 (M5)** `while` looks at `when` (STP-5) before each time, or with `"first": true` runs once before it looks. With `max`, it ends there like the other
  loops. Without, it fails with `loop_limit` after 1,000 times, since a loop that long is more likely a mistake, and ending quietly would hide
  that rows are missing.
  - `when` belongs to the steps around the loop: it sees variables that the steps set, but not what they put in the row, since that is dropped (ROW-2).
  - It goes on in the page that the steps leave it in, as there is no list to return to. The trace records why it ended: `condition` or `max`.
- **STP-18 (M5)** `each_option` chooses each option in turn and runs its steps. `${loop.option}` is the text of the option, and `${loop.value}` its value. Options that are
  disabled or have an empty value, such as "Please choose", are left out. After choosing, it waits as `paginate` does after its click (STP-7), whether the page
  opens another or changes in place. If the page was left, NAV-2 applies. The options are those at the start; one that is gone is `loop_changed`.
  - It waits for a first option, as `each` does for an element, and is `not_found` without one. `skip` and `max` count only those not left out.
  - Loops in it, and their steps, can use `${loop.option}` and `${loop.value}` too: they are of the nearest `each_option` around.
  - An option may change nothing, such as one that was chosen already. Its steps run all the same, after the second that STP-7 gives such a page.
  - A choice that changes the page in place has not left it, even if the URL is another. The next one is made there.
- **STP-19 (M5)** `get` has two more ways to read. `text_nodes` gives a list of the texts that stand directly in the element, not those in elements inside it, for pages such as
  `<b>Size</b> 40 <b>Colour</b> red`; empty ones are left out. `range` gives the text from the element `at` up to the one that the key `until` names, for pages in which a section has no
  element of its own. The first is included and the last is not. Without a match for `until` after it, it is an error, or null if the field is `optional`.
  - Both give text as a person sees it: spaces that the page does not show are gone, and so are elements that are not displayed. In a `range`, blocks are on lines of their own.
  - In `text_nodes`, a comment does not end a text. An element without any gives an empty list. With `all`, the texts of all the elements are in one list.
  - `until` starts where `at` does, so in a loop over headings it is `:page h2`. It takes the first match that comes after the whole of `at`. Of several selectors, it takes the first
    with such a match: `[":page h2", ":page footer"]` reads the last section too. With `all`, each element has a range of its own.

### Returning to a list

dexi restores the page after each iteration. Chrome cannot snapshot a live page, so rado does this instead:

- **NAV-1 (M1)** `visit` is the normal way to open a detail page. The list stays untouched in its own tab. With
  `at` it opens the address of the link, without clicking it; for links that only work by JavaScript, use `click` in
  `each`. Settings such as `block` and `initScript` apply in the new tab too.
- **NAV-2 (M1)** If an iteration of `each` leaves its page anyway, the runner goes back in history and finds the elements
  again by position before the next one. It also goes back after the last, so the steps after the loop see the list. A
  page whose URL and document stay the same was not left.
- **NAV-3 (M1)** If the number of elements then differs, the loop fails with `loop_changed` instead of guessing. It
  also does when `paginate`, `load_more` or `scroll` had changed the page in place, and it shows other content after
  going back: Chrome could not keep it, and the loop would go on in the first page of the list. Use `visit` there.
- **NAV-4 (M1)** `"restore": "none"` on `each` turns this off, for pages the bot restores itself. The
  elements are still found again if they are in a new document.

### Later

| Milestone | Steps |
|---|---|
| Undecided | OCR, WARC, address lookup, CAPTCHA |

Appendix A maps every dexi step to its rado equivalent.

## 5. Running

- **RUN-1 (M1)** `rado run bot.json` runs headless, writes rows to standard output as JSON Lines, and progress to standard error.
  With `--json`, standard error has one JSON object per line instead: `{ "event": "error", "error": {...} }` for each absorbed
  error, `{ "event": "loop_end", "step", "position", "reason", "times" }` when `paginate`, `load_more` or `scroll` ends (`missing`,
  `hidden`, `disabled`, `max` or `unchanged`), and at the end `{ "event": "summary", "ok", "run", "rows", "absorbed", "error" }`. An invalid bot or argument gives
  `{ "ok": false, "errors": [...] }`, there too.
- **RUN-2 (M1)** Options: `--input name=value`, `--inputs file.json`, `--out file` (`.jsonl`, `.json`, `.csv`), `--headed`,
  `--connect url`, `--profile dir`, `--max-rows n`, `--strict`, `--allow-file`, and from M2 `--trace level` and `--keep n`. With `--out`, rows go to the file, which is
  replaced, and not to standard output. CSV columns are the declared fields; lists and objects in them are JSON. `--input` takes
  lists and objects as JSON, and wins over `--inputs`.
- **RUN-3 (M1)** Rows are written as they are emitted. An interrupted run keeps every row so far, and a `.json` file is valid
  after every row.
- **RUN-4 (M1)** Exit codes: 0 finished, 1 failed, 2 invalid bot or arguments, 130 interrupted. Errors absorbed by `continue` or `skip` are counted
  in the summary; `--strict` makes them exit 1.
- **RUN-5 (M1)** Ctrl-C ends the run cleanly, closing any Chrome that rado started. A browser joined with `--connect` stays open.
  The bot gets a new tab in it, closed at the end with any others the run opened, and shares its logins. `viewport`, `userAgent`, `locale`, `headers` and
  `proxy` do not apply there, since they would change the person's own tabs; the run says so.
- **RUN-6 (M5)** An inputs file with a list of objects runs the bot once per entry, `--parallel n` at a time (1 by default, 16 at most), sharing one Chrome
  with isolated contexts. In full:
  - The file can also be CSV, whose first line names the inputs. An empty cell is an input that is not given, and lists and objects are JSON. All entries are checked before the first runs.
  - Each entry is a run of its own, with its own trace; its summary has the `entry`, from 0, and the `batch` that they share. `rado trace --list` shows both.
  - Rows go to one output as they are emitted, so with `--parallel` those of several entries mix. `--max-rows` counts for all together.
  - An entry that fails does not end the others. The summary counts them, and the exit code is then 1. Ctrl-C ends all.
  - With `--json`, each line about one entry has its `entry`, and `{ "event": "entry", ... }` says how it went, with the keys of a summary. The last line is the summary of all, with
    `"entries": { "total", "failed", "left" }`: those left did not run.
  - With `--profile` or `--connect` all entries share the logins, so there `--parallel` is an error.
- **RUN-7 (M5)** `each` can run its `visit` steps in parallel with `"parallel": n`, 16 at most. Rows keep list order. In full:
  - The steps of such a loop are those that only read or work in a tab of their own: `extract`, `set`, `visit` and `emit`, and `if` and `try` with those in them. Others
    would act on the one list at the same time, and are a validation error. In `visit`, all are allowed.
  - Every iteration starts with the variables as they were before the loop, and its changes to them are dropped.
  - Rows, results, errors and the trace are the same as one by one, apart from times. If an iteration ends the run, the rows before it are output, and those after it are not.
  - A debug session runs such a loop one by one. So does such a loop in another, so a run has 16 such tabs at most.
  - Rows are output once their iteration and those before it are done. Files with the same name are numbered in the order they arrive, which can differ from that of the list; those of
    iterations after the end of the run are deleted.
  - A file that a page offers after a click belongs to the tab with that page, or to the one that opened that tab.
- **RUN-8 (M5)** Files that a bot saves go to the folder of `--files dir`, or else to `files` in the current directory, in a folder with the id of the run. They are the person's, so
  `--keep` does not remove them. The end of the run says how many there are and where, and the summary has it as `files`.
  - `name` is the file's name, and can have `${...}`; otherwise it is the one that Chrome would give it. A name without an ending gets that of the file: `Lamp` becomes `Lamp.jpg`. What cannot be in a file name on
    some system becomes `_`, and a name cannot lead to another folder or be that of a hidden file. A second file with the same name gets a number: `photo-2.jpg`. No file is ever replaced.
  - `to` puts the path into a field of the type `file` or a variable, relative to the folder of `--files`, with `/`. So rows and files can be moved together.
  - Traces have the path and size as facts. Agents get the paths, not what is in the files.
- **RUN-9 (M5)** `delay` (BOT-8) counts between all navigations and downloads of the command to one site, however many run in parallel. So going parallel does not make a bot less polite
  than it was told to be. A click on a link counts too; where other clicks lead is known only afterwards, so they do not wait, but what comes next does.
- **RUN-10 (M5)** The setting `robots` says what a site's `robots.txt` means to the bot: `warn` (default), `obey` or `ignore`. In full:
  - It is read once per site and command, for `rado` or else for `*`, as RFC 9309 says. A site without one allows everything.
  - Looked at are the addresses that the bot opens or downloads, and pages that a click opens, not what a page loads by itself.
  - With `warn`, the run says once per site which address is disallowed first, and goes on. Reading the file holds nothing up, but the end of the run waits up to a second for one that is on its way. One that cannot be read is no warning.
  - With `obey`, such a step fails with `robots_disallowed` before anything is asked of the site; for a page that a click or a redirect leads to, once it is known. A file that cannot be read, because of a status of 500 or more or no answer, disallows
    everything, as the RFC says.
  - `file:` addresses and this computer have none.

### Speed

Targets are proposals until measured. Benchmarks use local pages, so the network does not count:
`cargo bench -p rado-run --features integration`. On a Linux desktop in December 2026, PERF-1 took 0.14 s, with one
`extract` step or five, PERF-3 took 0.2 s, and the trace of PERF-4 added up to 5%, about as much as runs differ.

- **PERF-1 (M1)** Extracting 1,000 rows of 5 fields from a loaded page takes under 1 second.
- **PERF-2 (M1)** To reach that, an `each` whose steps only read the page (`extract`, `set` and `emit`) reads 100 elements
  in one call into it. Results, errors and the trace are the same as running the steps one by one: what is missing is
  looked for again, and waited for, when its step runs.
- **PERF-3 (M1)** From command to first navigation takes under 1 second.
- **PERF-4 (M2)** The default trace adds under 10% to run time, measured with the 1,000 rows of PERF-1.
- **PERF-5 (M5)** With detail pages that answer after 200 ms, a list of 40 with `"parallel": 8` (RUN-7) takes at most a quarter of the time that it takes one by one.
- **PERF-6 (M6)** 100,000 rows from a file go through `set`, `filter`, `unique` and `group` without a script in at most 2 s, and a stage with `js` handles 10,000 rows a second.
- **PERF-7 (M6)** `block` adds at most 0.25 ms for each request that it is not about, measured with a page of 200 small files.
  - It was 0.15 ms in December 2026: 145 ms rather than 113 ms for the page. Nearly all of that is Chrome's, which hands each request on once any of them may be paused.
  - Chrome's own list of blocked URLs costs nothing, but it lets frames and pages through and cannot say all patterns, so rado does not use it.

## 6. Debugging

### Trace

- **TRC-1 (M2)** Every run writes `.rado/runs/<run id>/` in the current directory:

  | File | Holds |
  |---|---|
  | `bot.json` | The bot as it ran, byte for byte |
  | `events.jsonl` | One line per event |
  | `rows.jsonl` | The rows, whatever `--out` says |
  | `summary.json` | The bot's path and name, the inputs, when it started, and once it ends what RUN-1's summary has |
  | `requests.json` | What the pages loaded, by host and kind (TRC-6) |
  | `files/` | Screenshots, HTML and page logs, named after the event: `17.png`, `17.html`, `17.json` |

  `.rado` ignores itself in git. Events are on disk within a second, so a killed run can still be read. If the trace
  cannot be written, the run goes on and a warning says so. After a run with errors, `rado run` prints where the trace is.
- **TRC-2 (M2)** Each step that runs is one event, written when it ends:
  - `n`, its number in the order steps started, `parent`, the number of the step it is in, `step`, `do` and `position`
    (`pages[1].books[4]`)
  - `at`, in milliseconds from the start of the run, `ms`, and `attempts` if there were several
  - `outcome`: `ok`; `failed`; `absorbed`, if its `onError` let the run go on; `skipped`, if a step in it ended the
    iteration; `stopped`, if the run ended there without failing
  - `facts`, what it did: `selector`, the one that matched, and how many elements it `matched`, for `extract` in `fields`; the `url`
    of a page that the step opened; the values read, written or set; `times` and the `end` reason of a loop; whether an
    `if` `holds`; which `alternative` of `try` worked, from 0; the `number` of a row
  - `error`, in the ERR-1 form

  A step that holds others also has a line when it starts (`"event": "start"`), so that an unfinished run shows where it was.
  A row has a line with its number and, for each field, the events that set it. Values in events are cut: texts at 200
  characters, and lists at 20 items.
- **TRC-3 (M2)** Levels, with `--trace`: `off`, `basic` (default: all events, and files at errors) and `full` (files after
  every step). The files are a screenshot, the page's HTML, and its last 50 requests and console messages. They are taken
  when a step has no attempts left, before anything else changes the page. A step that keeps failing gets files for its first 10
  errors; the error that ends the run always does. Only the step that failed has them, not those around it. The screenshot
  is of what the window shows; the HTML has no iframes or shadow roots. A page that does not answer is given up after 3
  seconds for each file, and keeping a page does not count in the step's `ms`.
- **TRC-4 (M2)** `rado trace [run]` shows a run as a tree. The run is an id, the start of one, or a folder, and by default the
  latest. Of a long loop it shows the first 3 iterations and the first 10 more with errors, and says how many it left out.
  - `--step id`, `--at position`, `--failed` and `--row n` show only the steps they name, all of them, inside the steps
    around them. `--at` can leave out outer loops: `books[4]`. `--row` shows the steps that filled that row, and for each field the
    step and selector it came from. Together, they show the steps that fit all.
  - `--event n` shows all about one event, and where its files are. `--list` lists the runs.
  - `--json` prints the events, one per line; with the options above, only those of the steps they name.

  Control characters in texts from pages are never printed, here or by `rado run`, since they could change what a
  terminal shows.
- **TRC-5 (M2)** When a run ends, older runs of the same bot file are deleted, but for the last 20 (`--keep n`). The runs of one batch
  (RUN-6) count as one. Only folders that rado made are deleted, and never one of a run that may still be going: one without an end
  in its summary, that wrote something in the last day. Bots from standard input go by their name.
- **TRC-6 (M6)** A run says what its pages loaded, so that a person can see what is worth a `block` (BOT-8). When it ends, `requests.json` in its folder has one entry
  for each host and kind of resource: how many requests, how many of them were blocked or failed otherwise, the `bytes` that came over the network, and `ms`, the time during which at least one was open.
  - Kinds have the words of `block`, and `document`, `fetch` and `other` for what `block` has no word for.
  - All tabs and frames of the run count, those of `parallel` and those that a click opens too, but not what a worker loads. What came from a cache counts as a request with 0 bytes. A request that is still open at the end counts until then. Only `http:` and `https:` addresses count.
  - One that the page gave up, or whose tab closed, did not fail. An answer such as 404 is no failure here either, since it was loaded.
  - A run that is interrupted has it too, since a slow run is often ended so. One that was killed has none.
  - It has hosts and no whole addresses, since those can hold secrets. With `--trace off` there is none.
  - `rado trace [run] --requests` shows it as a table, the most bytes first, with a total. `--json` prints the entries. It names no entry as safe to block: that a page works without its scripts or styles cannot be told from here.
  - `ms` says how long something loaded, not how much sooner the run would end without it, and the text above the table says so.

### Errors

- **ERR-1 (M1)** Errors have a stable `code`, step `id`, loop position, message, and facts. Codes: `not_found`, `not_actionable`,
  `timeout`, `navigation_failed`, `http_error`, `invalid_value`, `loop_changed`, `all_failed`, `script_error`, `browser_lost`, `browser_error`, `bot_failed`, `output_failed` (rows cannot be written), from M5 `download_failed`, `too_large`, `secret_visible`, `loop_limit` and `robots_disallowed`, and for exit code 2 `invalid_bot`, `invalid_arguments`.
- **ERR-2 (M2)** `not_found` says how far each selector got: for `div.list > a.item`, that `div.list` matched 1 and
  `> a.item` matched 0. Selectors come apart at combinators, at the extensions of SEL-2, at `>>`, at the steps of an XPath, and at
  commas, which make several of one. If a selector relative to an element matches elsewhere on the page, it says how many
  times. The facts have it as `tried`: `[{ "selector", "parts": [{ "selector", "matched" }], "elsewhere" }]`, up to the first part that
  matched nothing. This looks at the page once, after the time is up, for 2 seconds at most, and never makes a step
  succeed. A selector that holds a secret is not taken apart.

### Debug sessions

- **DBG-1 (M2)** `rado debug bot.json` opens a visible Chrome (`--headless` hides it) and pauses before the first step. It takes the
  options of `rado run` for inputs and the browser, and these commands. Any start of a command that fits no other works too, and `s`, `o` and `c` are
  `step`, `over` and `continue`:

  | Command | Does |
  |---|---|
  | `continue` | Runs to the next breakpoint, error or the end |
  | `step` | Runs to the next step, going into loops and conditions |
  | `over` | Runs this step with everything in it |
  | `out` | Runs to the end of the steps this one is in |
  | `to <step>` | Runs until that step is next |
  | `pause` | Pauses a running bot before its next step; Ctrl-C does the same, and ends the run if the bot is paused or was asked to |
  | `stop` | Ends the run |

  `stop` cuts a waiting step short; one that holds others first gets done with its own waiting. A run nobody can control any more
  ends too. Time spent paused does not count towards any timeout, nor as time that a step took. The run is traced like any other, and never reads ahead (PERF-2).
- **DBG-2 (M2)** Breakpoints are set on a step with `break <step>`, optionally at a loop position (`break title books[4]`, counting as
  positions do). `break errors` also pauses at errors that `onError` or `try` would absorb; one that would end the run always pauses it. They are
  never saved in the bot. `clear` with the same words removes one, and `break` alone lists them.
- **DBG-3 (M2)** While paused: `row`, `vars` and `where` show the row, the variables and inputs (secrets masked), and the step, position, URL and
  current element. `find <selector>` tests a selector from the current element: which one matched, how many, and the
  first 5 elements, which it also outlines in the page for 3 seconds, without changing the document. When nothing matches, it says what
  ERR-2 does. `run <json>` runs a step that is not in the bot, here, as if it stood before the current one. It pauses at nothing, and
  its changes to the page, row and variables stay. If the bot declares no `output`, the step can use any field.
- **DBG-4 (M2)** Paused at an error, the page is as the step left it. `edit <step> <json>` replaces a step with one of the same id, once
  it is valid, and without the JSON shows the step; `retry` runs the failed step again, with the row and variables as they were before it, and `skip` goes on after it. Both pause before the next step. `continue` lets its `onError` decide.
  An edited loop applies from its next start; the steps in it from their next run. `save` writes the edited bot to its
  file in `rado fmt` form, and refuses if the file has changed since it was read. If the run ends with edits that were not saved, `rado debug` still waits for `save` or `stop`.
- **DBG-5 (M2)** There is no "step back" in a live page. Looking back means browsing the trace.
- **DBG-6 (M2)** With `--json`, `rado debug` speaks JSON-RPC 2.0 on standard input and output, one message per line and without batches.
  Every command above is a method. Its parameters are named: `id` for the id of a step, `at` for a position, `errors: true` for
  `break errors`, `selector` for `find`, and `step` for the JSON of `run` and `edit`. `paused`, `resumed`, `row`, `error` (one that was
  absorbed) and `ended` are notifications. An error of the bot or the run has the code 1, and the ERR-1 form as its `data`. The editor and MCP
  server use the same interface, as a library.
- **DBG-7 (M2)** When standard input closes, the run and its browser end. Commands that are piped in without `--json` are
  taken one after the other, each once the bot is paused, and the run ends when it pauses after the last.

- **DBG-8 (M4)** A paused run can be given a whole new version of its bot, in which steps were added, moved or removed. It stays paused at
  the step with the same id, and goes on with what follows that in the new version. Loops around it keep their
  elements and position. If the step is gone or is in other steps now, an output field that the row has was renamed or removed, or the bot's inputs or settings changed, the run goes on
  unchanged and says that it must start again. Starting again keeps the browser window, with its cookies. A run can also be told
  to pause after its last step, so that more can be added there; one that was tried there with `run` need not run again. It then pauses inside a step
  without steps too, such as a new `visit`, when it is stepped into. The trace keeps the bot that the run started with.

## 7. Agents

- **AGT-1 (M1)** Every command that prints for people also accepts `--json`, with errors in the ERR-1 form.
- **AGT-2 (M1)** `rado steps` and `rado steps <name>` document the step types, so an agent can write a bot without other sources.
- **AGT-3 (M3)** `rado mcp` is an MCP server on standard input and output. It has few tools, since each one costs an agent
  attention:

  | Tool | Does |
  |---|---|
  | `steps` | Documents the step types, as AGT-2 |
  | `check` | Reports everything wrong with a bot, given as a file or as JSON. Given both, it writes the valid bot to the file, and replaces one that exists only with `replace` |
  | `run` | Runs a bot file, and returns how it went, the first rows and the run's id |
  | `results` | Pages through the rows of a run, or its events with the filters of `rado trace` (TRC-4) |
  | `open` | Starts a debug session with a bot file, or with only a URL to explore a site. Returns where it is paused |
  | `debug` | Gives a session one command of section 6, with the same names and parameters, and returns where it pauses next |
  | `look` | Shows the page of a paused session (AGT-4) |
  | `close` | Ends a session, or a bot that still runs, and its browser |

- **AGT-4 (M3)** `look` returns a compact tree, not raw HTML: headings, text, links, buttons, fields, and lists.
  - Each element has a selector that matches only it, and is likely to last: by id, name, role or class, rather than by position.
  - Elements that repeat are shown as one group, with a selector for all, how many there are, which classes only some of them have, and the first in full. That is what `each` needs.
    Selectors below a group start from its first item, as those of steps inside `each` do.
  - It shows the current element inside a loop or `within`, and else the page. All selectors work in a step at that place.
  - `selector` shows one part of the page in more depth, and `:page body` the whole page from inside a loop. Shadow roots are
    entered; an iframe is shown with `iframe >> body`. Hidden elements are left out, and counted.
- **AGT-5 (M3)** Tool results are small by default and say how to get more. Rows, events and `look` stop at about 8,000 characters, with
  what to ask for next.
- **AGT-6 (M3)** Text from web pages is marked as untrusted content in tool results. It is kept apart from what rado says itself, also in errors: in a text of its own, between marks
  that are other ones each time, so no page can end them. Whatever is not known to be from rado, the bot or the agent counts as page text.
- **AGT-7 (M3)** The server reads and writes bot files only in the folder it was started in, or the one of `--dir`. `file:` URLs are never
  opened. Secret inputs come from the environment only (SAF-1): a tool that is given one refuses, and names the variable.
- **AGT-8 (M3)** A tool answers within 30 seconds. If a bot still runs then, the answer says so, and `results` with `wait`, or `debug` without a command, goes on waiting. `--wait` sets another time than 25 seconds. Cancelling a call to
  `run` ends the run.
- **AGT-10 (M6)** `steps`, `check`, `run` and `results` take flows as they take bots. `results` can give the rows after any stage. A store is named with `store_file`, only in the server's folder.
  - `steps` with `flow` documents flows, since some stages have the names of steps. `check` of a flow without a file looks for its bots in the server's folder.
  - The rows after a stage are named with `stage`. They are kept only for the runs of `run` and of the editor: the first 1,000 after each stage with their ways, in `stages.jsonl` of the run. In the trace, `step` names a stage.
  - A session takes no flow, but a bot of one, with the inputs that its run had. A file with logins is no input, since a flow would show what it reads.
- **AGT-9 (M3)** At most 4 bots run or are debugged at a time. A session that is paused and not used for 10 minutes (`--idle`) is closed, and all are when the client goes away. Edits that
  were not saved are given in the answer to `close`, and `debug` with `save` can still write them.

## 8. Editor

The editor is two windows: a web page with the bot, in the person's own browser, and the Chrome window that the bot runs in. From M4b the page shows the site too.

- **EDT-1 (M4)** `rado edit bot.json` serves the editor on this computer, opens it in the default browser, and opens a visible Chrome window
  for the site being scraped. It prints the editor's address too; `--no-open` does only that, and `--headless`, `--profile` and `--connect` are as for `rado debug`. A file that does not exist is started as a new bot, after
  asking for its name and first URL. The command ends with Ctrl-C, or a minute (`--idle`) after the editor's last tab is closed. If the window needs values that the bot has no defaults for, or was closed, the editor says so. While all is well, it says nothing of Chrome.
  - The name for a new file is filled in from that of the file, and can be changed.
  - An address that is typed without `http://` or `https://`, here, for a new bot of a flow (EDT-20) or for the site (EDT-11), gets `http://` if it is on this computer (`localhost`, `127.0.0.1` or `[::1]`), as in browsers, and `https://` otherwise.
- **EDT-2 (M4)** The JSON file is the only source of truth, so a person and an agent can work on one bot.
  - Each change that leaves the bot valid is saved at once, in `rado fmt` form. One that does not is kept in the form and marked, and
    nothing is written until it is mended. Changes can be undone and redone.
  - In a text field with something typed, the keys for undoing are the browser's, and never touch the bot. The buttons for undoing and redoing are off when there is nothing to undo or redo.
  - What was typed and cannot be read, such as invalid JSON, is kept in its field, which says what is wrong. It counts as a problem that is not saved until it is mended.
  - The browser asks before a tab with something that is not saved is closed or loaded again.
  - Whoever reads the file while rado writes it, here or in another command, gets the old bot or the new one, never a part.
  - What another program writes just as rado saves is not lost: rado puts it back, and its own change counts as one made to an old version. This holds for `rado fmt` and `save` of `rado debug` too, which
    then write nothing and say so. A program that opened the file before that, and begins to write more than 20 ms later, is too late. On Windows, and in folders where two files cannot change places, rado only looks right before it writes.
  - A change made elsewhere shows in the editor within a second. If the file and an unfinished change in the
    editor touch the same step, both are shown and the person chooses. An outside change is never overwritten silently.
    Undoing takes back the person's own change only.
  - If the file is gone, or is no valid bot any more, the editor says so and writes nothing until it is mended or the person has it replaced.
- **EDT-3 (M4)** Steps appear as a nested list beside a form for the selected step. Forms are generated from ARC-2 definitions, with their help
  and defaults, so a new step type needs no work in the editor. Steps can be added, moved into and out of others, also by dragging them, cut, copied, pasted, renamed and deleted, each with all steps in it. Renaming
  an input or an output field also changes the references to it. A step can be edited as JSON instead, which is applied like other fields: when it is left, or with "Apply".
  - A value that can be any JSON is typed as text or as JSON. Choosing the other loses nothing: `10` typed as text becomes the number, and what is no JSON yet waits to be mended.
  - What is copied can be pasted in the editor of another bot. It is the step as JSON, so it can also be pasted from a text. Ids that are there already are made anew.
  - Fields in steps and in the output are the same thing. A new one in a step is declared in the output, with a type that fits how it is read, until
    the person chooses another. Those of the output can be chosen in a step. A field renamed in the only step that fills it is renamed everywhere.
    The output says which steps fill each field.
- **EDT-4 (M4)** While the run is paused, picking can be turned on: moving over the page in Chrome outlines elements, and clicking one does nothing on the site. The editor
  shows it, and offers fitting actions: extract, click, fill, loop over similar elements, paginate. The new step goes where the run is: before the
  step it is paused at, or after the last one at the end. It runs at once if the person wants, a loop only for its first 3 elements or 2 pages.
  "Go through the pages with it" takes a loop with `emit` that is right before into the new `paginate`, with one undo for both, and says to run the bot again. An empty one says that it has no steps yet.
  "Go to its page" adds a `visit` for a link, and runs the bot again until it is in there, so that what is on that page can be picked. A number in a text can be extracted as one (STP-10).
  Iframes and open shadow roots work too, and an icon that `::before` draws stands for its element. If the step that was added fails, the editor says so, also when the person looks elsewhere by then. Outlines never change the document. Picking ends when the run goes on.
  - The likely action comes first, and is the only main button: the selector for a step that lacks one or just failed, going through the pages for a link to the next one, using a field or button, or else the list that the element is in. A number comes before its text where the text is little else.
  - What is seldom wanted, and the other selectors, are folded away under "More". Lists are said to have items or rows, and not `li` or `div`.
- **EDT-5 (M4)** "Extract table or list" builds the loop, `extract` and `emit` from one example element. It proposes a field for each text, link and image
  in the element, with a name, type and the first values, to keep, rename or drop. What only some of the elements have becomes optional, what can be
  there several times a list, and prices and counts numbers (STP-10). What is the same in all, such as "Read more", is proposed as dropped. Header rows of tables name the fields, and are no rows.
  Inside another loop, a list goes into a field of its row instead (`into`). All fields can be kept or dropped at once.
  - While its fields are chosen, the actions for the single element are hidden, and "Back" leads to them. A loop that gives no rows is only offered where no list can be extracted.
  - When a field is read but no `emit` gives out its row, the warning has a button that adds one: at the end of the loop that each row is of, or else of the bot.
- **EDT-6 (M4)** Suggested selectors favour stable attributes and text over position, and are those of `look` (AGT-4). Several are offered, best first, for a new step
  or in place of that of the selected one. While the run is paused, a selector shows live, as it is typed, how many elements it matches from the current one, and outlines the first.
  - In a loop, those that can fit every item come first. What only the picked one has, such as the title that a link shows, comes after them.
  - A value with a label in front of it, such as `Web: ...`, is found by that label rather than by its place, since a line before it may be missing elsewhere. The label names the field too.
    It may stand beside the element or in it, and needs no colon where several such lines follow each other. In a loop, the editor says when a selector only counts places.
- **EDT-7 (M4)** Everything in DBG-1 to DBG-4 has a control, and breakpoints are set in the list of steps. A finished run can be browsed as a timeline:
  each step with what it did, its error, and the page as it was (TRC-3): at errors, or after every step if that was asked for before the run. A run that
  failed opens at the error. The page's HTML is shown as text only.
  - What is for debugging is in one tab: where the run is paused, with the row, the variables and the inputs as lists of names and values, a selector or step to try, and the breakpoints. The tab for files is only there if the run saved some.
  - The list of runs has when each started, in the time zone of the person's computer, and how it went. The one that still runs or is paused is under way. Only errors are in red.
- **EDT-8 (M4)** Inputs, output fields and settings have forms too. Values for a run are typed in the editor; a secret one is kept in
  memory only, and is never shown again nor written anywhere (SAF-1).
- **EDT-9 (M4)** The rows show as a table while the bot runs, up to the last 1,000. Selecting a value shows the step and selector that it came from (TRC-4).
  - All rows of the run, also more than those, are saved as CSV, JSON or JSON Lines, as a download of the browser. The file is as `rado run --out` writes it (RUN-2), and named after the bot, such as `shop-rows.csv`. The site is not opened again.
  - Without rows, it says why: the bot did not run yet, it has no step that gives out a row, or the run gave none.
  - This holds for the rows of an older run that are shown, and for those of a flow. Of a run that is not over, it is the rows so far, and the editor says so.
- **EDT-10 (M4)** The editor is part of the `rado` command: plain HTML, CSS and JavaScript, with no build step, no outside
  requests and no framework. All of it can be used with the keyboard. It is quick with a bot of 300 steps: a change shows within 100 ms.

Editor 2, from what the first person who used the editor said:

- **EDT-11 (M4b)** The editor shows the site itself: the live page above, the steps below it, and the form of the selected step at the side. Chrome runs hidden, sends
  pictures of the page as it changes, and gets the person's mouse and keyboard. `--window` shows Chrome in a window of its own beside the editor instead, as before, for
  logins and whatever else does not work in the picture.
  - A change of the page shows within 100 ms, and scrolling gives at least 30 pictures a second, for a page of 1280 by 800 on this computer.
  - Clicking, scrolling, dragging, typing in any language, and copying and pasting work. So does going back, forward, to an address, and between the tabs that a bot opened.
  - The page that was opened last shows, and that of the bot whenever it pauses. The person can choose another.
  - While the site has the keyboard, it gets every key but F8 to F11, which are those of the run (EDT-7), and F6, which leaves it. Going back and forward, and loading again, have their usual keys.
  - The site gets what is in the person's clipboard only when they paste it there, and changes it only when they copy or cut there.
  - An address that is typed is opened as `goto` does it (SAF-3).
  - With `--connect`, the site stays in the window of the browser that was joined. `--headless` is the default now, and still accepted.
  - What Chrome draws outside of the page is not in the pictures. The editor has its own list for `<select>`, and its own dialogs for `alert`, `confirm`, `prompt` and files.
    What it cannot show, such as passkeys, it names, with an offer to change to the window.
    - The person answers dialogs while the run is paused, or none is under way. While steps run, dialogs are dismissed as in `rado run`, and one that is still open when the run goes on is too.
    - The pickers of colours and dates are the editor's own too. Files are given to the site as copies, which are deleted with its page; at most 100 MB at once.
    - The site can be moved to a window at any time, and back. That starts another Chrome, and ends the run. It takes along the address, the cookies, the local storage of the pages that are open, and the session storage of the one that shows, so logins last. If no window can be opened, the site stays in the editor.
  - Pictures go only through the editor's WebSocket (SAF-4), and are never written to disk. The protocol log leaves them out. Secrets that are on the page can be seen in them, as in any browser. In addresses and titles they are masked (SAF-1).
- **EDT-12 (M4b)** Picking (EDT-4) happens in the live page: elements are outlined under the mouse there, and the actions for what was picked appear beside it.
  - The table of the fields of a list has all the height of the site, if it needs it.
  - What was picked stays outlined until the page is scrolled. Once a step was added, only what came of it is said, below the site, so that the next element can be picked.
  - Turning on picking shows the tab that the run is in.
- **EDT-13 (M4b)** The steps show as a list (EDT-3) or as a graph, and the person switches between them. The one that was used last shows next time. The graph is drawn from the nested steps (Q1), so the bot's file has no positions in it, and nobody has to lay anything out.
  - Steps follow each other from left to right, joined by lines, and what does not fit is scrolled to. `each`, `visit`, `within` and `paginate` are boxes around their steps. The branches of `if` and `try` are one below the other. A step type that holds one list of steps is a box, and one with several has branches.
  - A step is added on the line where it is to go, and moved by dragging it to another line, all with one undo. With the keyboard, both work as in the list. Boxes can be folded. The graph can be moved and zoomed, and shows the selected step.
  - All of it works with the keyboard, whose arrows follow the direction of the graph, and is read out as a tree by screen readers. A change shows within 100 ms with 300 steps (EDT-10).
- **EDT-14 (M4b)** The graph shows the run: the step it is at, those that are done, how often a loop has gone round, errors, warnings and breakpoints. The same holds for a finished run (EDT-7).
  - Each step has a sign for this, with the words for it as its tooltip and for screen readers. The list has them too. An error that the run went on after looks different from one that ended it.
  - The run under way or the last one shows. Opening another one under "Runs" shows that on the steps, says so, and can be cleared. The steps go back to the live run when one starts.
  - The signs change about ten times a second, however fast and long the run is.
- **EDT-16 (M4b)** The borders between the steps, the form and the parts around them can be dragged, and moved with the arrow keys. A double click puts them back. The sizes are kept for next time, apart for when the site is shown.
- **EDT-17 (M4b)** The bar over the steps plays them, and has what is for all of them: adding one after the selected step, undoing, zooming, and list or graph. What can be done to one step is in its menu.
  - The menu opens with a right click, the ⋯ on the step, or the menu key, and says the keys for each action. It can also run the bot to that step, and set a breakpoint.
  - Several steps can be selected: with Ctrl and a click one more or less, with Shift and a click or the arrows all in between, and with Ctrl+A all. They are cut, copied, duplicated, moved, dragged, deleted and given breakpoints together, with one undo. The form is that of the last one, and says so.
  - Inputs, output and settings are tabs beside the form of the step (EDT-8), and no steps. The step stays selected meanwhile.
- **EDT-18 (M5)** Picking also offers the steps of M5 where they fit: a picture or a link to a file offers to save it, a `<select>` to go through its options, a file field to upload, and anything to be
  removed. The run bar says how many files were saved and shows them, and a session file can be chosen for the run.
  - A picture in a list can be saved from each item, with a row for each. In what is proposed for a list (EDT-5), the type `file` saves the picture or what a link leads to.
  - A step that uploads gets an input for the file, so that the person names it and not the bot (SAF-7). It works from the next run on, for which the file is given under "Values".
  - Of the files, the last 1,000 of the run are listed. Pictures are shown, and of others only where they are.
  - The session file is asked for only if the bot has a `session` step, is kept until the editor ends, and is not for a joined browser or one with a profile.
- **EDT-15 (M4b)** A form shows first what the step needs and what is set, and the rest folded away under "More". The run bar shows only what can be done now. Step types have icons and
  colours, which are never the only sign of something. There is a light and a dark look, and both have enough contrast (WCAG AA).
  - The keyboard stays on the button of the run bar that was used. If a slow step hides that button, the keyboard is back on it once the run pauses, unless the person went elsewhere meanwhile.
  - The id of a step is in the title of its form, to be renamed there, and F2 leads to it. How an id is written is said when one is wrong. So the first key of a step is seen without scrolling, also on a screen of 1366 by 768 with the site shown.
  - What has only one line, such as an id or a number, is typed in a field of one line. Selectors and other texts wrap, and their fields grow with them.
  - A few keys that people often want show too, though they are not set. "More" names what is in it, and opens by itself for a problem or for what is being typed.
  - While there is a run, "Run again" starts it anew at once, and the other ways to start one are in a menu beside it. The bar does not flicker while a person steps.
  - Once all steps ran, the editor says so, with how many rows there are and that picking can add more. There is nothing to continue then, so "Run again" is the main button, and "Stop" ends the run. If a step was added after the last one and did not run yet, the run is paused before it, and can be continued.
  - F8 does what the main button of the run does: run, continue, or run again.
  - The look is that of the computer until the person chooses one, which is kept for next time.

### Flows in the editor

People make flows here, and agents over MCP (AGT-10). Nobody has to write or read the JSON of either, name a file that rado could offer, or know an option of the command line.

- **EDT-19 (M6b)** `rado edit flow.json` opens a flow in the same editor. For a file that does not exist, the editor asks which it is to be: a bot, for one site, or a flow, which connects bots. A new flow is written with the first change that makes it valid, since one without stages is not.
  - The stages take the place of the steps, with the same list, menu, keys, undo, dragging, copying, and JSON for one stage (EDT-3, EDT-17). What EDT-2, EDT-10, EDT-15 and EDT-16 say holds here too: each valid change is saved at once, and one made elsewhere shows within a second, also one in a bot of the flow. If the flow no longer fits a bot that was changed, its stages say so.
  - The stages show as a list or as a graph (EDT-13), made from the order of the file, which holds no positions. In the graph the sources of `merge` and the other source of `join` are lines of their own that come together there.
    - The sources of `merge` are one below the other, left of it. The other source of `join` is below the line of the rows that come in. Folded, only the stage itself shows.
    - Each line says how many rows went through it in the run, and a click on that selects the stage that they came out of (EDT-23).
    - The arrows follow the lines: to the right from the end of a source is the stage where it comes together with the others, and up and down go from one source to the next.
  - A stage is added from a list that says what each does in plain words, "Put the rows of several bots together" and not `merge`. At the start of a line only those are offered that make rows.
- **EDT-20 (M6b)** The bots of a flow are made and opened from it, in the same window.
  - A stage `bot` offers the bots in the flow's folder, with their fields, and "New bot": that asks for a name and a first address, writes the file beside the flow, and opens it. After the first stage, the address can come from a field of each row; the bot then has an input `url`, which the stage fills.
  - Opening a bot shows it as `rado edit` does, with its site, picking and runs. A way back to the flow is always there. The stage then has the bot's fields and inputs as they are now, and what no longer fits is marked.
  - A bot that runs for each row opens with the inputs of a row of the flow's last run, and the person can choose another row. So it is made on a real page. If it did not run then, its inputs are worked out from the rows that came to its stage, or from the last run of the bot before.
  - Opening a bot, and going back, ends the run under way. What is not saved yet, and what can be undone, is there again after it.
- **EDT-21 (M6b)** Forms know what a row has at each stage (FLW-3), so fields are chosen and not typed.
  - Wherever a value can come from a field or an input, there is a list of those that fit, with a value from the last run beside each. Text can be mixed with them. A field or input that is gone stays chosen and is marked, so that nothing changes by looking at it.
  - The inputs of a stage's bot are listed with their types. One with the name and type of a field gets it by itself, or else that of an input of the flow. The two sides of `join` are chosen from the fields of both.
  - Conditions, sorting and what `group` works out are put together from choices. A script is there for what is left, behind "More".
  - The output starts as all fields of the last stage, and follows them until the person changes it. It can be set back to them.
  - A new `store` lets only what is `new` or `changed` through.
- **EDT-22 (M6b)** The flow runs in the editor. Each stage says how many rows came in, went out and were dropped, and whether it works, waits, is done or failed. They change as it runs (EDT-14), and those of the last run stay.
  - "Try" runs it with the first few rows of each source, 5 unless the person says otherwise. "Run" runs all of it.
  - With a stage `store`, the editor offers a file beside the flow, named after it, and shows which one is used. "Try" compares with it but changes nothing in it, or what was tried would not be new any more. The person can empty it, after a question. A trial needs no such file, and one that another run uses can be compared with too.
  - A file for an input is chosen from those in the flow's folder, or named by its path. Bots, flows, stores and logins are not offered.
  - The run is ended by the person, by starting another, or by opening a bot. After going back from a bot, the counts and rows are there again.
  - A flow is not paused. What a debugger is for is done in its bots.
  - If no row came to the end, the editor says at which stage they ended, and after `store` that nothing is new.
- **EDT-23 (M6b)** The rows after any stage show as a table: select the stage, or its line in the graph. They are the first 1,000 (AGT-10), and can be compared with those that came in: which were dropped, and what was changed or added. Those that were dropped are shown where they would have been, and what was changed has the old value beside it. A row of a group is compared with the first row of the group. While the flow runs, or if it ended early, only what is sure counts as dropped.
  - Selecting a value shows where it came from, back through the stages to the step and selector in a bot, and opens that (FLW-18). The bot is then tried with the row that the value is of. This holds for the rows that came to the end too.
  - A change to a stage that needs no site shows on the rows of the last run at once, without opening a page. The same holds for the stages after it, up to the next bot. It says so when these rows are of an older version of what comes before.
    - "A change" is also another value of an input that the stage uses, a changed bot, and a stage before it that was moved or removed. The rows of a bot stay those of the last run until the flow runs again.
    - What is worked out anew comes from the rows that the run kept, the first 1,000 after each stage, and it says if there were more. Scripts run as in FLW-10.
    - `store` compares with its file as it was before the last run, of which that run keeps a copy. The file itself is not changed.
  - Where a trial gives no rows since those of a `join` did not meet, the editor says that the first rows of the two sources may not be about the same things.
- **EDT-24 (M6b)** An error shows at its stage, with its row. "Open the bot there" opens the bot with the inputs of that run, and runs it to where it failed, so that it can be mended and the flow run again.
  - The form of a stage has the errors of the last run above it: the first 20, and the one that ended the run. When a run ends with an error, its stage is selected. Rows are counted from 1 in the editor, as in its tables.
  - The bot pauses at the step that failed, in the same round of its loops, also if the bot itself would go on after the error. If it does not fail this time, the run pauses after the step and says so.
  - What is picked there can take the place of the selector that failed, also of the one of a field.
  - A secret input is not taken from the run, as runs do not keep it (SAF-1). It is given under Values or by the environment, as for any run of the bot.

## 9. Safety

- **SAF-1 (M1)** `secret` inputs can come from environment variables or a file. They are masked in output and errors, and
  from M2 in events and saved HTML. In full:
  - A secret that is not given with `--inputs` or `--input` is read from `RADO_SECRET_NAME`, or from the file that
    `RADO_SECRET_NAME_FILE` names, less a final line break. NAME is the input's name in upper snake case: `API_KEY` for
    `apiKey`. `--input` works, with a warning, since other programs can see command lines.
  - A secret cannot have a `default`, since the bot's file is not secret.
  - The value becomes `***` wherever it appears in rows, messages and facts: as it is, and as written in URLs, JSON and HTML.
    A list or object is masked value by value. `true` and `false` are not masked. Text that a bot makes out of a secret,
    such as a part of it, is not recognized.
  - The protocol log (`RADO_PROTOCOL_LOG`) is for work on rado itself, and may hold secrets.

  Screenshots cannot be masked reliably, so they are not taken while a filled secret is on the page: in a field, or in
  its text. rado reads the page and looks for the secret itself, since asking the page would tell it.
  The trace says that one was left out (`noScreenshot`). The copy of the bot needs no masking, since it cannot hold a secret.
- **SAF-2 (M1)** Bot JavaScript runs only in the page. Bots cannot run programs, or read or write files outside the run's folder.
  From M5 they can also save new files in the files folder, and use files that the person names when starting the run (SAF-7).
- **SAF-3 (M1)** `goto` and `visit` open only `http` and `https`, unless `--allow-file` is given.
- **SAF-4 (M4)** The editor listens on the local machine only, and requires a per-session token. In full:
  - It listens on 127.0.0.1 at a free port. The token is random, and is in the address that is opened, after the `#`, which browsers send to nobody.
  - Everything about the bot goes through one WebSocket, which opens only with the token. Without it, there are only the files of the editor's page, which
    are the same for every bot. A request with another `Host` or `Origin` than the editor's is refused. So neither the site being
    scraped nor another one can use the editor.
  - Text from web pages is only ever shown as text. A content security policy forbids scripts that are not the editor's own.
  - It reads and writes only the bot it was started with, and the runs of that folder.
- **SAF-5 (M1)** Each run uses a fresh, temporary browser profile unless `--profile` or `--connect` is given.
- **SAF-6 (M1)** Chrome runs with its sandbox on, since bots open arbitrary websites. `RADO_CHROMIUM_SANDBOX=0` turns it
  off for machines that cannot start it, such as some containers and CI. (agito has it off by default.)
- **SAF-8 (M6)** SAF-1 to SAF-7 hold for flows. A flow reads only its own bots (FLW-4), files that the person names, and the file of `--store`, which it replaces only if that is one that `store` wrote.
  An input of a bot with the type `file` gets a file only from an input of the flow, or from a bot that saved it: `read` and `set` cannot give the type `file`, and a path that a bot found in a page is refused.
- **SAF-7 (M5)** A bot from a stranger can be run without reading it first for what it does to the computer. In full:
  - It writes only new files, in the files folder (RUN-8), and never opens or runs them.
  - It reads only files that the person gives as inputs of the type `file`. Such an input cannot have a `default` if `upload` uses it, since the bot would then choose the file.
    A file with logins that `session` saved is never uploaded.
  - The session file (STP-14) is named only by the person: on the command line or in the editor. It holds logins, so only its owner can read it, and it is never in a trace. `--session` together with `--connect` is an error,
    since it would copy the logins of the person's own browser; with `--profile` too, which keeps them already.
  - An agent (AGT-7) can give files and a session (`session_file` of `run` and `open`) only from the server's folder, and the server never shows what is in a session.

## 10. Milestones

| | Delivers | Done when |
|---|---|---|
| **M1 Runner** | Driver, format, validation, M1 steps, `run` `check` `fmt` `schema` `steps` | The section 2 bot runs, and dexi's demo robots for table, list/detail, pagination, load more, infinite scroll and form are rebuilt and pass against local copies |
| **M2 Debugging** | Traces, `trace`, `debug` | A bot with a broken selector is diagnosed from the trace alone and fixed in a debug session without a restart |
| **M3 Agents** | MCP server | An agent builds a working list/detail bot for an unfamiliar site using only rado's tools |
| **M4 Editor** | Editor, reading numbers in one step | A person builds the list/detail bot of M3 without writing JSON |
| **M4b Editor 2** | The site in the editor, steps as a graph, a new look | A person builds a list/detail bot for a site they choose in one window, without help or the guide |
| **M4c Documentation** | Section 13 | A person who has not used rado installs it and gets rows from a site they choose, with the documentation alone |
| **M5 Breadth** | Remaining steps, files, logins, parallel runs, `robots.txt` | Every "M5" row in appendix A works, and a bot saves a file from each detail page of a list, signed in, for a list of inputs in parallel |
| **M6 Flows** | Section 11, but for the editor | A flow gets the products of two shops, opens the page of each in parallel, joins them, and gives only what changed since the last run; and a failure in it is explained from the trace alone |
| **M6b Flows in the editor** | Making and running flows in the editor (EDT-19 to EDT-24), and the guide to them | A person makes a flow over two sites they choose, with a bot for each, and gets only what changed in a second run, in one window, without JSON, help or the guide |

`rado check bot.json` validates without running **(BOT-4)**.

## 11. Flows

A **flow** connects bots and works on their rows: run a bot, feed its rows to another, change, filter, combine and keep them. It is a file of its own, run by the
same commands. A **stage** takes rows and gives rows, as a step of a bot takes a page. dexi calls this a pipe, and draws it as a graph of nodes; appendix B maps its actions.

```json
{
  "rado": 1,
  "name": "price-watch",
  "inputs": { "maxPrice": { "type": "number", "default": 100 } },
  "output": {
    "name": { "type": "string", "required": true },
    "price": { "type": "number" },
    "url": { "type": "url" },
    "change": { "type": "string" }
  },
  "stages": [
    { "id": "list", "do": "bot", "bot": "product-list.json" },
    { "id": "once", "do": "unique", "by": ["url"] },
    { "id": "detail", "do": "bot", "bot": "product.json", "with": { "url": "${row.url}" }, "parallel": 4, "onError": "skip" },
    { "id": "cheap", "do": "filter", "when": { "at_most": ["${row.price}", "${input.maxPrice}"] } },
    { "id": "changes", "do": "store", "by": ["url"], "only": ["new", "changed"], "to": "change" }
  ]
}
```

### Format

- **FLW-1 (M6)** A flow is one JSON file, with `stages` where a bot has `steps`. BOT-1, BOT-3 to BOT-7 and BOT-9 hold for it too, and so do VAL-1 to VAL-3, with `input`, `row` and `run`. `rado check`,
  `fmt`, `schema` and `run` take either file, and `rado steps --flow` describes the stages. Errors in a flow have the code `invalid_bot` too. Stages are defined once, in `rado-bot`, as steps are (ARC-1, ARC-2).
- **FLW-2 (M6)** Rows go through the stages in the order written. There are no pointers and no variables; `merge` and `join` hold the stages of their other sources, as loops hold steps.
  The first stage of each list makes rows: `bot`, `read` or `merge`.
- **FLW-3 (M6)** What a row has is known before the run, since bots declare their output and stages say what they add. These are therefore validation errors, in the flow's file:
  - a reference to a field that no stage before gives
  - a bot that is missing or not valid, an input that it does not have, or a required one without a value
  - two stages that give the same field, unless the second is `set`, which is there to change it
  - a `secret` input put in anything but a secret input of a bot
  - a field of `output` that no stage gives
- **FLW-4 (M6)** A flow names a bot by its path from the flow's own file, with `/`. It cannot leave that folder, so a flow and its bots move together, and one from a stranger reaches no other file. A link out of it is refused too.
- **FLW-5 (M6)** At the end each row is converted to the flow's `output` as by `emit` (ROW-5). Fields that `output` does not declare are left out, in lists and objects too, so there is no stage for that.

### Stages

| Stage | Does | Keys |
|---|---|---|
| `bot` | Run a bot for each row, or once if it is first | `bot`, `with`, `fields`, `into`, `parallel` |
| `read` | Give the rows of a file | `file`, `fields` |
| `set` | Set or change fields | `fields` |
| `filter` | Let only some rows through | `when` |
| `unique` | Let only the first of equal rows through | `by` |
| `split` | Make a row for each item of a list | `field`, `to` |
| `sort` | Put rows in order | `by` |
| `group` | Make one row of all that have the same values | `by`, `fields` |
| `limit` | Let the first rows through, and end what comes before | `max` |
| `merge` | Give the rows of several sources, one after the other | `sources` |
| `join` | Add the fields of matching rows of another source | `stages`, `by`, `fields`, `into`, `only` |
| `store` | Keep rows from one run to the next, and say what is new | `by`, `only`, `to`, `ignore` |

- **FLW-6 (M6)** `bot` gives, for each row that comes in, one row for each that the bot outputs: the row that came in, with the bot's fields added.
  - `with` gives the bot's inputs. They convert as inputs do (ROW-5).
  - `fields` names those of the bot's fields to take, by default all; `{ "detailUrl": "url" }` takes one under another name.
  - The rows of a run go on as they come, in the order of the rows that they are for. If the bot may fail without ending the flow, or is run again, they wait until it is over, so that a failed run leaves none behind.
  - `into` puts the bot's rows into one list field instead, so there is one row for each that came in. Without `into`, a row for which the bot outputs nothing ends there.
- **FLW-7 (M6)** `read` gives the rows of a `.csv`, `.json` or `.jsonl` file. `file` is an input of the type `file`, so the person names it (SAF-7), and `fields` declares what is in it, by type. A column that is
  missing is an error before the flow starts; one that is not declared is ignored. Values convert as inputs do: an empty cell of CSV is null, and lists and objects in cells are JSON. JSON holds a list of objects.
- **FLW-8 (M6)** A field of `set` is a value, `"${row.name} (${row.size})"`, or an object: `{ "value": ..., "clean": [...] }` with `clean` as in STP-4 and STP-10, or `{ "js": code, "type": type }`.
  All fields are worked out from the row as it came in. An object can also say the `type` to convert to; a list, an object or null needs it, since what a row has must be known (FLW-3).
  Without `type`, what `clean` makes of a value is a text, unless it reads a number or a date. If the field was a number before, `rado check` warns of that (VAL-4), since `store` would find it changed in every row.
- **FLW-9 (M6)** `when` takes the conditions of STP-5 that need no page: `equals`, `matches`, `js`, `all`, `any` and `not`. Two are for flows: `{ "at_most": [a, b] }` and `{ "at_least": [a, b] }` compare
  numbers, dates or, if neither is one, texts. Both are false for null.
- **FLW-10 (M6)** `js` sees `row` and `input` as in STP-6, but for secret inputs, since those only go to bots (SAF-8). It runs in an empty page of its own, without network, so it reaches no site by itself. Chrome starts for it only if there is such a script.
  - Many rows go to Chrome at once, 100 at most, so a script can run for rows that no later stage takes, and must not count on what one before it left in the page. A test in `all` or `any` that is not reached cannot fail.
  - A script has 10 seconds for a row. An error names the stage, the row and the line in the code. One in the syntax is an error of the flow, not of a row, so `onError` does not pass over it.
  - Its requests all fail, those to this computer too, and `RTCPeerConnection`, `WebTransport` and `open` are missing, since they could go around that.
  - With `--headed` or `--profile`, scripts have a Chrome of their own, without a window or the profile.
- **FLW-11 (M6)** `sort` takes names, or `{ "price": "desc" }`; rows that are equal keep their order, and null comes last. `group` works out `count`, `sum`, `min`, `max`, `average`, `first`, or a `list` of a field:
  `{ "lowest": { "min": "price" }, "offers": "count" }`. Nulls are not counted, but in `count`. The new rows have these and the fields of `by`, and no others.
  `split` drops its list. An item that is an object adds its fields to the row, unless `to` names a field for all of it; others go in `to`, or in the field that the list had. A list that is empty or null gives no row.
- **FLW-12 (M6)** `merge` gives the rows of its `sources`, each a list of stages, in the order written. A source starts once those before it are done, so with a `limit` after it, one that is not needed does not run. A field that only some of them give is null in the rows of the others, with a warning from `rado check` (VAL-4); one that has different types in them is an error.
  `join` keeps every row that came in, and adds the fields of the first match in its own `stages`, or null. `by` names the fields that must be equal, `{ "sku": "code" }` if they have different names. With `into`
  all matches go in one list field. Without `fields`, all of the other source are taken but those of `by`. With `"only": "matched"` or `"only": "unmatched"` just those rows go on. Texts are compared exactly: put a `set` with `clean` before it.
  Null matches nothing, not even null. A row without a match has an empty list in `into`. The other source runs first, and all of it, before the rows that come in.
- **FLW-13 (M6)** `store` compares each row with the last one that has the same `by`, from this run or one before, and keeps it. `to` gets `new`, `changed` or `same`, and with `only` just those go on. A row is `changed` if any field that it has is
  another, but for those named in `ignore`.
  - The file is named by the person, with `--store file`, as for logins (STP-14). It has JSON lines, readable without rado. Without `--store`, all rows are `new`, and the run says so.
  - Its first line says that `store` wrote it. Each other line has the `stage`, when the row was `seen` last, and the `row`, in which secrets are masked.
  - It is replaced at once when the flow ends, also after a failure or Ctrl-C, with the rows that went through until then: all of the flow, not only `store`. A row that a later stage failed at, or did not get to, comes again in the next run. One that a later stage dropped is through. Two runs with one file at the same time are an error for the second.
  - Several `store` stages share the file, each with rows of its own, by its `id`.
  - If rows of one run have the same `by` but are not the same, the run warns that `by` does not tell them apart: they would count as `changed` in each run.
  - Rows that did not come this time stay in it. A flow that failed half-way must not make the other half look gone.

### Running a flow

- **FLW-14 (M6)** Rows stream: a row goes on as soon as it is there, so the first result does not wait for the last page. Only `sort`, `group` and the other source of `join` wait for all rows. Rows keep their order, also with `parallel`.
  A stage that is slow holds up those before it: no more than 100 rows wait before a stage.
- **FLW-15 (M6)** `parallel` is how many runs of a bot go at a time, 16 at most, and 16 in the whole flow: stages that want more together get less each, but one at least. All share one Chrome, with isolated contexts, and `delay` and `robots` count for all together (RUN-9, RUN-10).
  A bot that a flow runs has the options of the command: `--session`, `--files`, `--headed`, `--allow-file`. With `--profile` or `--connect`, `parallel` counts as 1, and the run says so. The files of all bots of a flow go in one folder, with the id of the flow's run (RUN-8).
- **FLW-16 (M6)** `retry` and `onError` work as for steps (STP-1). `fail`, the default, ends the flow; `skip` drops the row; `continue` lets it go on with null in the fields that the stage could not give: for `read` and `set` those that are wrong, for `bot` all. If the first stage is a bot that fails, the flow goes on with the rows that it gave until then. `retry` runs the whole bot again. An error names the row by its number in that stage, from 0. The run says how many rows were dropped by which stage.
- **FLW-17 (M6)** `rado run flow.json` has the options, output and exit codes of RUN-1 to RUN-5. `--max-rows` counts the flow's rows. A list of `--inputs` is an error that points to `read`, which does the same inside the flow.
  While it runs, and in the summary, each stage has how many rows went in and out: with `--json`, the summary has `"stages": [{ "stage", "in", "out", "dropped", "ms" }]`, where `dropped` counts those that an error cost.
- **FLW-18 (M6)** A flow's run is in `.rado/runs` like a bot's, with `flow.json` in place of `bot.json`. Its events are the rows that came to the end, each with its `way`: its place in every stage; each `run` of a bot; and each `error` that was passed over.
  A row that only passes through leaves none, so that the trace of a large file stays small; the summary has how many there were.
  - The runs of its bots are there too, each a run of its own, with the `flow`, `stage` and `row` that it is for. They count as one with the flow (TRC-5), and `--list` leaves them out.
  - `rado trace` shows the stages, with rows in, out and dropped, time, and the first 10 errors of each. The time of a bot is that in which at least one ran. `--row n` follows a row back through the stages to the steps and selectors of the bots that filled it; of a group, it follows the first 3 rows.
    `--step` names a stage, and `--at "row 3"` a row in it; with them, all errors and runs are shown.
  - An error in a bot names the stage, the row and the bot's run, and the command that debugs that bot with the same inputs, from `inputs.json` in its run. So a bot is mended on its own, with the tools that there are. Secrets are not in that file; `rado debug` takes them from the environment (SAF-1).

### Later

- HTTP requests, databases and spreadsheets as sources and targets: a bot can open an address with JSON, and `--out` writes CSV. Other programs can read rows from standard output.
- Going on with a flow that broke off, without running again what is done.

## 12. Decisions and open questions

Decided 2026-12-24:

| | Decision |
|---|---|
| Q1 | Bots are nested steps, not a flat list with pointers. An editor may still draw a graph from them |
| Q2 | Copy agito's code. agito will no longer be maintained, so there are no fixes to port between the two |
| Q6 | Agents (M3) come before the editor (M4) |
| Q3 | The site is shown in a real Chrome window beside the editor, not streamed into it. Logging in works normally (EDT-1). Changed for M4b: it is streamed into the editor (EDT-11), and the window stays as an option. Measured with a prototype: a change shows after 20 to 40 ms, and scrolling gives 52 to 60 pictures a second |
| Q4 | The editor is plain HTML, CSS and JavaScript (EDT-10), served with `axum`. `cargo install rado` stays all there is to install |
| Q9 | The documentation is a site made with mdBook on GitHub Pages (section 13), decided 2026-12-25. It is Markdown in this repository, has search, and is what people who write Rust know |
| Q7 | rado warns by default when `robots.txt` disallows a page, and a setting makes it obey (RUN-10), decided 2026-12-25 |
| Q8 | The editor saves at once, with undo (EDT-2), so an agent always sees the same bot as the person |

Open:

| | Question | Proposed answer |
|---|---|---|
| Q10 | Is the file of a flow a list or a graph? | A list of stages in reading order, as Q1 decided for bots; the editor draws a graph from it too. `merge` and `join` hold their other sources |
| Q11 | Where are rows kept between runs? | In a file of JSON lines that the person names (FLW-13), not in a database, so that `cargo install rado` stays all there is |
| Q12 | Where do scripts in flows run? | In Chrome (FLW-10), so rado needs no second JavaScript engine that behaves differently |
| Q13 | Can a stage give its rows to several places? | Not in M6: a flow has one output. If it is needed, a stage that holds a branch of its own can be added without changing other flows |
| Q14 | Who writes the JSON of bots and flows? | Agents and the editor, not people. The format stays readable, for looking at changes and for agents, but no guide or feature relies on somebody writing it |
| Q5 | Import dexi robots? | Not planned. A one-way converter is possible, since the steps map closely |

## 13. Documentation

This specification is for building rado. The documentation is for people who use it, and assumes no knowledge of rado, Rust or JSON until a page needs it.

- **DOC-1 (M4c)** The documentation is a site on GitHub Pages, made with mdBook from Markdown in `docs/guide`. In full:
  - It describes the last release, since that is what `cargo install rado` gives, so it is published with each release. CI builds it for every change.
  - It works on a phone, and has search and a light and a dark look, all of which mdBook brings.
  - `cargo test` finds links and pictures that lead nowhere. It needs no mdBook for that.
- **DOC-2 (M4c)** It teaches in this order: first rows in five minutes, making a bot in the editor, finding out what went wrong, common problems, and connecting an agent.
  The pages that need a site use the example pages or `books.toscrape.com`, so that readers get the same rows. The guides that are in `examples` move there.
  - "Common problems" starts from what people see: missing rows, a selector that matches nothing, slow pages, logins, blocked requests and cookie banners.
- **DOC-3 (M4c)** Each step type and command has a reference page, generated from what `rado steps` and `--help` print (ARC-2). `cargo xtask docs` writes them, with an example for each from `docs/guide/examples.json`. A test fails when they are not up to date.
- **DOC-4 (M4c)** Every bot in the documentation is valid, and those for the example pages give the rows that the text shows. Tests run them, and follow the guides to the editor button by button.
- **DOC-5 (M4c)** The pictures of the editor are taken by a command, `cargo xtask pictures`, from the example pages, in both looks. So they are renewed when the editor changes, and show nothing private. Each has a text for people who cannot see it. The site shows the one that fits the reader's look.
- **DOC-6 (M4c)** The readme stays short: what rado is ("A web scraping tool for humans and AI agents", which the site, crates.io, GitHub and `rado --help` say too), one picture, how to install it, and where the documentation is.
- **DOC-7 (M5)** Two more guides: saving files, and running a bot for many inputs and pages at once. "Common problems" tells how to keep a login with `session`, and what a warning about `robots.txt` means. The two come after making a bot in the editor (DOC-2). Tests follow them, and get the rows and files that they show.
- **DOC-8 (M6b)** A guide to flows, after the one to many inputs, builds the flow of milestone 6 in the editor, stage by stage. Each stage has a reference page with an example, as steps have (DOC-3).
- **DOC-9 (M6b)** The guides are for people who use the editor or an agent. None asks the reader to write JSON, since nobody writes bots by hand: people have the editor, and agents have `steps`. "Common problems" shows steps as they are in the file, with the same keys as the forms. The reference has all that a bot can hold, and what selectors can do.

## Appendix A. dexi steps in rado

| dexi | rado | When |
|---|---|---|
| `VISIT` | `goto` | M1 |
| `HISTORY_BACK` `RELOAD` | `back`, `reload` | M1 |
| `PAGING` | `paginate` | M1 |
| `SCROLL_INFINITE` `SCROLL_TO` | `scroll` | M1 |
| `CLICK_FOREVER` | `load_more` | M1 |
| `INPUT` | `fill`, `select`, `check` | M1 |
| `KEYPRESS` | `press` | M1 |
| `CLICK` | `click` | M1 |
| `CLICK_IF` `CLICK_IFNOT` | `if` with `click` | M1 |
| `EXTRACT` `EXTRACT_LIST` `EXTRACTATTRIBUTE` `EXTRACT_STYLE` `HTML_GRAB` | `extract` with `get`, `all`, `clean` | M1 |
| `EXTRACT_JS` `EXECJS` | `js` | M1 |
| `EXTRACT_LOCATION` `EXTRACT_REQUEST` | `js` reading `location`; form-body parameters are not covered | M1 |
| `FLUSH` | `emit` | M1 |
| `FLUSH_ARRAY` | `each` with `into` | M1 |
| `ASSIGN` `ASSIGN_EXECUTIONID` `RECORD_TIMESTAMP` `IN2OUT` `OUT2IN` | `set` with `${...}` | M1 |
| `COUNTER` | `${loop.index}`, or `set` with `vars` and `js` | M1 |
| `EACH` | `each` | M1 |
| `IF` `IFNOT` `HTML_CONTAINS` `INPUT_EQUALS` `OUTPUT_EQUALS` | `if` | M1 |
| `WAITFOR` | `wait` | M1 |
| `STOP_ALL` `THROW` | `stop`, `fail` | M1 |
| `SCOPE` `SCOPE_POP` `SCOPE_CLEAR` | `within`, `:page` | M1 |
| `JOIN` `NEXT` | Not needed: steps are nested, and `try` replaces "first branch that works" | M1 |
| `NONE` | Not needed: `note` | M1 |
| `HISTORY_FORWARD` | `forward` | M5 |
| `MOUSE_OVER` `MOUSE_OUT` | `hover` | M5 |
| `ITERATE_OPTIONS` | `each_option` | M5 |
| `WHILE` `DOWHILE` | `while` | M5 |
| `EXTRACT_IMAGE` `EXTRACT_FILE` `CLICK_DOWNLOAD` | `download` | M5 |
| `EXTRACT_SCREENSHOT` `SCREEN` | `screenshot` | M5 |
| `EXTRACT_PDF` | `pdf` | M5 |
| `EXTRACT_CLICK_DESTINATION` | `extract` of `href`, or `visit` and read its URL | M1 |
| `EXTRACT_RANGE` | `get: "range"` | M5 |
| `HTMLIFY` | `get: "text_nodes"` | M5 |
| `DETACH` `FORCE_STYLE` | `remove`, `style` | M5 |
| `EXTRACT_COOKIE` `INSERT_COOKIE` `REMOVE_COOKIE` `CLEAR_COOKIES` | `cookies` | M5 |
| `SESSION_SAVE` `SESSION_LOAD` | `session` | M5 |
| `EXTRACT_OCR` `EXTRACT_WARC` `EXTRACT_ADDRESS` `CAPTCHA_RESOLVE` | Undecided | |
| `ANGULAR_EXTRACT_NGMODEL` `ANGULAR_EXTRACT_SCOPE_PROPERTY` `ANGULAR_INPUT_NGMODEL` `ANGULAR_INPUT_SCOPE_PROPERTY` | No: `js` can do it | |

## Appendix B. dexi pipe actions in rado

| dexi | rado |
|---|---|
| `robot_execute` | `bot` |
| `dataset_read` | `read` |
| `dataset_write` `dataset_lookup` | `store`; `join` with `read` to look something up |
| `text_format` `math_round` `static_value` `timestamp_value` `text_merge` | `set` with `clean` and `${...}` |
| `math_calculate` `transform_custom` `parse_json` | `set` with `js` |
| `text_split` `each_row` | `split`, after a `set` with `js` for a text |
| `math_avg` `math_min` `math_max` `count_rows` `collect` `group_by_query` | `group` |
| `filter_by_query` `transform_conditions` | `filter` |
| `deduplicate_rows` `sort_rows` | `unique`, `sort` |
| `join_list` | `set` with `js` |
| `transform_explode` `transform_to_type` `transform_from_type` `datatype` | Not needed: fields have names and types |
| `collect_bulk` `pivot` `reverse_pivot` `dataset_read_and_pop` | No: `group`, `split` and `js` do most of it |
| `http_request` `parse_xml` `parse_feed` `jdbc_write` | Later (section 11) |
| `dictionary_*` `transformer_process` `task_add` `products_*` `automatic_extract` | No: they belong to dexi's service |
| `image_*` `address_lookup` `latlng_lookup` | Undecided |
