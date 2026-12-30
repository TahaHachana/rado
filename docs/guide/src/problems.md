# Common problems

Find what you see, and then why. Each has the steps that go wrong, what rado says, and the steps that work. They are shown as they are in the
file of a bot. You need not write that: the form of a step in the editor has the same keys, such as `at` for the selector, and **Edit as JSON** there
shows the step as it is here. The examples use the example pages: [Making a bot in the editor](editor.md#start) says how to get and serve those.

`rado trace --failed` shows where the last run went wrong, and the editor shows the same under **Runs**, with a picture of the page as it was.
[Mending a broken bot](debugging.md) goes through that.

## “nothing matched”

The selector finds nothing in the page:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/table.html" },
{ "id": "countries", "do": "each", "at": "table.countries tr", "steps": [
  { "id": "read", "do": "extract", "fields": { "name": { "at": "a" } } },
  { "id": "save", "do": "emit" }
] }
```

```
error: countries: nothing matched table.countries tr within 10000 ms: table.countries matched 0 (not_found)
```

rado waits ten seconds before it says so, in case the element comes late. The end of the message helps: already the first part,
`table.countries`, matches nothing. In this page `countries` is not a class but an id, which is written with `#`:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/table.html" },
{ "id": "countries", "do": "each", "at": "#countries tbody tr", "steps": [
  { "id": "read", "do": "extract", "fields": { "name": { "at": "a" } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"name":"Switzerland"}
{"name":"Iceland"}
{"name":"Nauru"}
```

If it worked before, the site has changed. Pick the element again in the editor, or look at the page that the trace kept.

### It works for the first of a list, but not for the next

The selector fits only the element that you picked. It may have a text of that one in it, such as `a:text_is('Lamp')`, or count to a place, such as
`li:nth-of-type(3)`, where another has a line less. The run is paused at the one that failed, so choose **Pick**, click the element there, and choose
another under **More**: best one without the text of this one, or with the label in front of a value, such as `li:text_start('Web:') > a`.
**Put the selector in the selected step** writes it into the step that failed. Then choose **Retry**.

If only some have the element at all, tick **optional** instead.

### The element is there, but in a frame

A page can show another page inside it, in an `<iframe>`. Many payment forms, maps and videos are like that. A selector does not look in there by itself:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/frame.html" },
{ "id": "countries", "do": "each", "at": "#countries tbody tr", "steps": [
  { "id": "read", "do": "extract", "fields": { "name": { "at": "a" } } },
  { "id": "save", "do": "emit" }
] }
```

```
error: countries: nothing matched #countries tbody tr within 10000 ms: #countries matched 0 (not_found)
```

Say which frame, and then `>>`:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/frame.html" },
{ "id": "countries", "do": "each", "at": "iframe#countries-frame >> #countries tbody tr", "steps": [
  { "id": "read", "do": "extract", "fields": { "name": { "at": "a" } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"name":"Switzerland"}
{"name":"Iceland"}
{"name":"Nauru"}
```

**Pick** in the editor writes this for you.

## Rows are missing

### The list grows as you scroll

The bot sees only what the page has loaded so far:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/scroll.html" },
{ "id": "stories", "do": "each", "at": "#news li", "steps": [
  { "id": "read", "do": "extract", "fields": { "title": { "at": "h2" } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"title":"Story 1"}
{"title":"Story 2"}
{"title":"Story 3"}
```

There are seven stories. Scroll to the end first:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/scroll.html" },
{ "id": "all", "do": "scroll", "until": "end" },
{ "id": "stories", "do": "each", "at": "#news li", "steps": [
  { "id": "read", "do": "extract", "fields": { "title": { "at": "h2" } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"title":"Story 1"}
{"title":"Story 2"}
{"title":"Story 3"}
{"title":"Story 4"}
{"title":"Story 5"}
{"title":"Story 6"}
{"title":"Story 7"}
```

### There is a button for more

[`load_more`](steps/load_more.md) clicks it until it is gone:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/load-more.html" },
{ "id": "all", "do": "load_more", "at": "#more" },
{ "id": "stories", "do": "each", "at": "#news li", "steps": [
  { "id": "read", "do": "extract", "fields": { "title": { "at": "h2" } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"title":"Story 1"}
{"title":"Story 2"}
{"title":"Story 3"}
{"title":"Story 4"}
{"title":"Story 5"}
{"title":"Story 6"}
{"title":"Story 7"}
```

### The rest is on other pages

[`paginate`](steps/paginate.md) goes through them. In the editor, pick the link to the next page and choose **Go through the pages with it**.
It takes the loop before it along, as in [A list over many pages](editor.md#a-list-over-many-pages).

## A value is null

`optional` does not wait: what is not there when the rest is, is taken as missing. Here the price comes a second later than the name:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/late.html" },
{ "id": "offers", "do": "each", "at": ".offer", "steps": [
  { "id": "read", "do": "extract", "fields": { "name": { "at": "h2" }, "price": { "at": ".price", "optional": true } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"name":"Lamp","price":null}
```

If every offer has a price, leave out `optional`, and `extract` waits for it. If only some have one, wait for the first:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/late.html" },
{ "id": "prices", "do": "wait", "for": { "exists": ".offer .price" } },
{ "id": "offers", "do": "each", "at": ".offer", "steps": [
  { "id": "read", "do": "extract", "fields": { "name": { "at": "h2" }, "price": { "at": ".price", "optional": true } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"name":"Lamp","price":"39.00 EUR"}
```

## A number is not one

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/table.html" },
{ "id": "countries", "do": "each", "at": "tbody tr", "steps": [
  { "id": "read", "do": "extract", "fields": { "population": { "at": "td:eq(2)" } } },
  { "id": "save", "do": "emit" }
] }
```

```
error: save in countries[0]: population: expected a whole number, found "9,050,000" (invalid_value)
```

A person reads “9,050,000” as a number, but in some countries the comma stands before the decimals. So say which mark does that here, and all
others only group digits:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/table.html" },
{ "id": "countries", "do": "each", "at": "tbody tr", "steps": [
  { "id": "read", "do": "extract", "fields": { "population": { "at": "td:eq(2)", "clean": [{ "number": "." }] } } },
  { "id": "save", "do": "emit" }
] }
```

```
{"population":9050000}
{"population":390000}
{"population":12000}
```

For “1.136,75 €” it is `{ "number": "," }`.

## The site is slow

Steps wait ten seconds for what they need, and thirty for a page to open. A bot can have more, in milliseconds. In the editor, `timeout` and
`navigationTimeout` are under **Settings**. In the file, it is:

```json
"settings": { "timeout": 30000, "navigationTimeout": 60000 }
```

A single step can have a `timeout` of its own.

### The bot takes long, though the site answers

It may load much that it does not need, such as pictures, fonts and advertisements. This shows what the pages of the last run loaded, the most first:

```sh
rado trace --requests
```

```
host            kind      requests  blocked  failed    size   time
localhost:8000  document         1        0       0  1.0 kB  14 ms
localhost:8000  image            2        0       0   699 B   2 ms
localhost:8000  other            1        0       0   645 B   1 ms
all                              4        0       0  2.4 kB
```

A site with advertisements has many more lines, most of them with other hosts. What the bot does not need can be left out. In the editor, `block` is under
**Settings** and **More**. This leaves out pictures, fonts, and all from one host:

```json
"settings": { "block": { "types": ["image", "font"], "urls": ["https://ads.example.com/**"] } }
```

Then run the bot again, and check that it gives the same rows. Without its `script` or `stylesheet`, a page may lack what the bot looks for, or show what is hidden
otherwise, so try those last. The time in the table is how long something loaded. The bot gets faster by less than that, since much loads at the same time.

## A cookie banner is in the way

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/cookies.html" },
{ "id": "show", "do": "click", "at": "#show" },
{ "id": "read", "do": "extract", "fields": { "hours": { "at": "#hours" } } },
{ "id": "save", "do": "emit" }
```

```
error: show: #show was not ready in time: it is covered by <div#cookies> (not_actionable)
```

The message names what covers the button. Close it first, but only if it is there, as some visitors never see it:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/cookies.html" },
{ "id": "cookies", "do": "if", "when": { "exists": "#cookies" }, "steps": [
  { "id": "accept", "do": "click", "at": "#accept" }
] },
{ "id": "show", "do": "click", "at": "#show" },
{ "id": "read", "do": "extract", "fields": { "hours": { "at": "#hours" } } },
{ "id": "save", "do": "emit" }
```

```
{"hours":"9:00 to 18:00"}
```

If the banner comes a moment after the page, put a `wait` for it before.

## You have to sign in

A page for members often sends everybody else to the login, and then nothing there matches:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/members.html" },
{ "id": "read", "do": "extract", "fields": { "welcome": { "at": "#welcome" } } },
{ "id": "save", "do": "emit" }
```

```
error: read: welcome: nothing matched #welcome within 10000 ms (not_found)
```

The bot can sign in as you do. Its file is not a place for a password, so declare that as a secret input. In the editor,
choose **Inputs** and **Add to inputs**, call it `password`, and tick `required` and `secret` under **More**. That makes:

```json
"inputs": { "password": { "type": "string", "required": true, "secret": true } }
```

rado takes it from the environment, as in `RADO_SECRET_PASSWORD=rado rado run members.json`, and shows `***` wherever it would appear:

```json
{ "id": "open", "do": "goto", "url": "http://localhost:8000/login.html" },
{ "id": "name", "do": "fill", "at": "[name=user]", "value": "Ann" },
{ "id": "password", "do": "fill", "at": "[name=password]", "value": "${input.password}" },
{ "id": "sign-in", "do": "click", "at": "button" },
{ "id": "read", "do": "extract", "fields": { "welcome": { "at": "#welcome" } } },
{ "id": "save", "do": "emit" }
```

```
{"welcome":"Welcome, Ann"}
```

### Keep the login in a file

Signing in again for every run is slow, and some sites do not like it. [`session`](steps/session.md) keeps the login. This signs in only if it has to:

```json
{ "id": "login", "do": "session", "action": "load" },
{ "id": "open", "do": "goto", "url": "http://localhost:8000/members.html" },
{ "id": "either", "do": "wait", "for": { "exists": "#welcome:text(Welcome), [name=password]" } },
{ "id": "signed-out", "do": "if", "when": { "exists": "[name=password]" }, "steps": [
  { "id": "name", "do": "fill", "at": "[name=user]", "value": "Ann" },
  { "id": "password", "do": "fill", "at": "[name=password]", "value": "${input.password}" },
  { "id": "sign-in", "do": "click", "at": "button" },
  { "id": "in", "do": "wait", "for": { "exists": "#welcome:text(Welcome)" } },
  { "id": "keep", "do": "session", "action": "save" }
] },
{ "id": "read", "do": "extract", "fields": { "welcome": { "at": "#welcome" } } },
{ "id": "save", "do": "emit" }
```

```
{"welcome":"Welcome, Ann"}
```

You say which file, with `rado run members.json --session login.json`. The first run makes it, and the next ones are signed in from the start. In
the editor, choose **Session file** above the steps. Whoever has the file is signed in too, so do not share it.

### Sign in yourself

If signing in needs more than that, such as a code from your phone, do it once yourself and keep the login in a folder:

```
rado debug members.json --profile my-login
```

Sign in in the window that opens, with “stay signed in” if the site offers it. Then type `stop`. From then on, `rado run members.json --profile my-login` is signed in. Whoever has that folder is
signed in too, so do not share it.

## The site refuses the bot

```
error: open: https://example.com/ answered with status 403 (http_error)
```

403 and 429 mean that the site does not want this visit, or not so many of them.

- Look at its terms, and at its `robots.txt`. If it does not allow this, stop here.
- Look for an official way to the data, such as an API or a download. It is quicker, and does not break.
- Go slowly. This waits two seconds between pages. In the editor, `delay` is under **Settings**:

```json
"settings": { "delay": 2000 }
```

- Ask the owners. Many are glad to help if they know what it is for.

rado does not get around such blocks, or solve puzzles that ask whether you are a person.

## rado warns of a robots.txt

```
warning: the robots.txt of https://example.com asks bots not to open https://example.com/private/a; the bot's setting `robots` can be "obey" or "ignore"
```

Many sites have a file, `robots.txt`, that says which pages bots should leave alone. The bot opened one of those. That is only a warning, and the
run goes on, but the owners have asked for it, so look for another way to the data first. The warning comes once for each site.

With this, the bot does not open such pages, and fails where it would. In the editor, `robots` is under **Settings** and **More**:

```json
"settings": { "robots": "obey" }
```

`"ignore"` is for sites where you may do it, such as your own: rado does not look at the file then.

## It works in the editor, but not in `rado run`

- The editor keeps the site open, with its logins and cookies. `rado run` starts anew each time, without them: see [signing in](#you-have-to-sign-in).
- `rado run books.json --headed` shows the browser, so you can watch what is different.
