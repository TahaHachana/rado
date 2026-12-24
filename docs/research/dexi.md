# dexi.io study notes

Studied 2026-12-24 by driving the dexi web app with agito: opened example extractors and a pipe,
read their JSON and the editor's client code, and built one of each robot type.
Behaviour is described in our own words; no dexi code is copied here.

**Not observed:** full (non-editor) executions. The account had 0 workers. Claims marked
*(inferred)* come from editor behaviour or client code, not from watching the server run.

## 1. Model

| Robot type | What it is |
|---|---|
| Extractor (`SCRAPER`) | A graph of browser steps that produces rows |
| Pipe (`PIPES`) | A dataflow graph of nodes: run robots, transform, store |
| Crawler, Autobot, Sequence, Agent | Also offered; not studied |

A robot is one JSON document. Runs, schedules and inputs live outside it, in configurations.

### Extractor JSON

```jsonc
{
  "type": "SCRAPER", "name": "...", "engine": "chrome@latest",
  "firstStep": "<step id>",
  "steps": {
    "<step id>": {
      "id": "...", "action": "EXTRACT", "title": null,
      "tags": ["h1", {"type": "CSS|XPATH", "value": "..."}],  // selector fallbacks, first match wins
      "field": "title",          // input or output field, depending on the action
      "value": null,             // URL, attribute name, script, key... depends on the action
      "options": {}, "formatters": [{"type": "trim", "args": []}],
      "next": ["<step id>"],     // more than one = branches, in order
      "branchMode": "ALL", "errorMode": "REPORT_HERE", "errorMessage": null,
      "maxRetries": 1, "timeout": -1, "waitAfter": -1,
      "groupId": null, "snippetId": null, "snippetStepId": null
    }
  },
  "input":  {"<field>": {"type": "string", "required": false, "defaultValue": null, "order": 0}},
  "output": {"<field>": {}},
  "testInput": {}
}
```

Field types: string, number, enum, boolean, datetime, link, file, image, object, plus arrays.
Input and output can instead reference a shared, named **data type**.

Robot settings: user agent, engine, wait between steps, proxies, JS injected into every frame, fixed HTTP
headers, image/CSS/JS toggles, network filters (block, cache or ignore by URL pattern, method and type),
force single page, include inputs in rows, include error in rows, group rows by input, output formatter.

### Pipe JSON

```jsonc
{
  "type": "PIPES",
  "pipes": [{
    "id": "...", "title": "...", "action": "transform_custom",
    "options": {"inputs": ["title", "url"], "script": "return ...", "outputType": "string", "outputList": false},
    "errorMode": "IGNORE", "concurrencyMode": "CONCURRENT",
    "defaultOutput": {}, "defaultOutputEnabled": false,
    "connections": [{"fromConnector": "result", "toPipeId": "...", "toConnector": "value"}],
    "x": 0, "y": 0, "width": 250, "height": 40
  }]
}
```

- Nodes have typed input and output connectors. Many compute them from their options: picking a robot in
  "Execute robot" makes that robot's inputs and outputs appear.
- The pipe's own input is the inputs of nodes nothing connects to; its output is the outputs of nodes with
  no outgoing connection. Both are recalculated on save.

## 2. How an extractor executes

1. Run a step, then its first `next`.
2. At the end of a path, walk back to the nearest step with an unplayed branch or an unfinished loop, and
   continue from there. `JOIN` stops at the nearest loop.
3. Going back **restores that step's saved state**: page, scopes, inputs and outputs. This is why a
   list/detail robot needs no "go back" step. If the page was changed in place (AJAX), the robot must undo it itself.
4. `FLUSH` emits the current output as a row and clears it, unless "Keep values" is on.

**Scopes.** `EACH` pushes the current element as scope, so later selectors are relative to it and `:self` is
the element. `SCOPE`, `SCOPE_POP` and `SCOPE_CLEAR` control this by hand.

| Setting | Values |
|---|---|
| Error handling | `REPORT_HERE` stop and fail; `IGNORE` continue; `SKIP_BRANCH` go to the next branch or iteration |
| Branching | `ALL` play every branch; `FIRST` stop at the first branch that succeeds |
| Retries | 1 to 10 per step |

There is no if/else step. Conditions are assertions that fail, combined with `SKIP_BRANCH` or `FIRST`.

**Waiting.** Steps wait for the page to go idle by default. `WAITFOR` adds explicit waits.

**Scripts** see `$input` and `$output` (read/write), `$dexi`, and `this` as the matched element.

## 3. Selectors

CSS by default, or XPath. Extensions, which chain (`span:text_contains("RAM"):parent:next > span`):

| Kind | Syntax |
|---|---|
| Move | `:self` `:parent` `:next` `:prev` `:closest(sel)` `:root` `:shadow-root` |
| Pick | `:first` `:last` `:eq(n)` `:visible` |
| Text, case-insensitive | `:text(x)` `:text_is(x)` `:text_contains(x)` `:text_start(x)` `:text_end(x)` `:text_matches(regex)` `:text_bestmatch(x)` `:text_bestmatch_numeric(x)` |

`>` also steps from an iframe into its document. Plain descendant selectors search inside iframes too.

## 4. Extractor steps (75)

Columns: action, name in the UI, own options. All steps also have the common settings from section 2.
"Extract options" means output field, append to existing, extract as file, formatters.

### Navigation
| Action | Name | Options / behaviour |
|---|---|---|
| `VISIT` | Go to URL | Fixed URL, or from an input field |
| `PAGING` | Page iteration | Loop. Next-button selector, total-pages element, max pages, JS click. Ends when the button is gone |
| `SCROLL_INFINITE` | Scroll infinite | Container, max scrolls (default 100), pause |
| `SCROLL_TO` | Scroll to element | |
| `CLICK_FOREVER` | Click forever | "Load more": max clicks (default 100), pause, JS click |
| `HISTORY_BACK` `HISTORY_FORWARD` `RELOAD` | Back, Forward, Reload | |

### Input
| Action | Name | Options / behaviour |
|---|---|---|
| `INPUT` | Input value | Fixed or input field, focus before, blur after, closest `<select>` option |
| `KEYPRESS` | Press key | Enter, Escape, Backspace, Delete, Tab, Space, Home, End, Page Up/Down, arrows |
| `CLICK` | Click element | JS click, right-click |
| `CLICK_IF` `CLICK_IFNOT` | Click when true / false | Decided by an input field |
| `MOUSE_OVER` `MOUSE_OUT` | Move mouse over / out | |
| `CAPTCHA_RESOLVE` | Resolve CAPTCHA | Solver account, type, answer field, attempts, timeout |
| `OUT2IN` | Copy output to input | |

### Extraction
| Action | Name | Options / behaviour |
|---|---|---|
| `EXTRACT` | Extract value | Form value or element content. Extract options |
| `EXTRACT_LIST` | Extract list | All matches joined: separator, quotes |
| `EXTRACTATTRIBUTE` | Extract attribute | Attribute name |
| `EXTRACT_STYLE` | Extract style | Computed CSS property |
| `EXTRACT_JS` | Extract value through Javascript | Script returning a value |
| `EXTRACT_RANGE` | Extract range | From element to element, include first / last |
| `EXTRACT_LOCATION` | Extract location | Current URL |
| `EXTRACT_REQUEST` | Extract request parameter | Query or form-body parameter of the page request |
| `EXTRACT_CLICK_DESTINATION` | Extract link destination | Clicks, captures the target URL, cancels navigation |
| `EXTRACT_ADDRESS` | Extract address | Google geocoding into address parts |
| `HTML_GRAB` | Search and grab | First regex match in an element or the page |
| `EXTRACT_FILE` | Extract file | Downloads `src` / `href` |
| `CLICK_DOWNLOAD` | Click and download | Wait time, JS click |
| `EXTRACT_PDF` | Extract PDF | Page as PDF, or a PDF frame matched by URL |
| `EXTRACT_WARC` | Extract WARC | Web archive of the page |
| `EXTRACT_IMAGE` | Extract image | `srcset`, `src` or `href` |
| `EXTRACT_SCREENSHOT` | Extract screenshot | Element or page |
| `EXTRACT_OCR` | Extract OCR | Language, layout mode, digits only, background colour |
| `SCREEN` | Capture screen shot | Deprecated |

### Output
| Action | Name | Options / behaviour |
|---|---|---|
| `FLUSH` | Save current output | Emit row; keep values |
| `FLUSH_ARRAY` | Save array entry | Push an entry into an array field |
| `ASSIGN` | Assign value to output | Fixed value |
| `ASSIGN_EXECUTIONID` | Assign Execution ID to output | |
| `IN2OUT` | Copy input to output | |

### Loops and flow
| Action | Name | Options / behaviour |
|---|---|---|
| `EACH` | Loop through elements | Offset, skip last, increment, limit |
| `ITERATE_OPTIONS` | Iterate options | Each `<select>` option; same options as `EACH` |
| `WHILE` `DOWHILE` | While, Do - While | While an element exists; max repeats (1000) |
| `COUNTER` | Counter | Start value, increase by |
| `JOIN` | Join | Merge branches, keep their outputs, return to the loop |
| `NEXT` | Copy state to next branch | |
| `STOP_ALL` | Stop and exit | |

### Assertions and waiting
| Action | Name | Options / behaviour |
|---|---|---|
| `WAITFOR` | Wait for | Page load, element, fixed time, AJAX, DOM changes, JS condition; total timeout, grace period |
| `IF` `IFNOT` | Assert true / false | Input value is truthy, or element exists |
| `HTML_CONTAINS` | HTML contains | Regex |
| `INPUT_EQUALS` `OUTPUT_EQUALS` | Assert input / output equals | Reverse, case-insensitive |

### Scopes, cookies, sessions, page changes, other
| Action | Name | Options / behaviour |
|---|---|---|
| `SCOPE` `SCOPE_POP` `SCOPE_CLEAR` | Push / pop / clear scope | |
| `EXTRACT_COOKIE` `REMOVE_COOKIE` | Extract / remove cookie | Name, domain |
| `INSERT_COOKIE` | Set cookie | Name, value, domain, path, expiry, secure, httpOnly |
| `CLEAR_COOKIES` | Clear all cookies | |
| `SESSION_SAVE` | Save session | ID, cookies, storage, `window.name`, proxy, max sessions, TTL |
| `SESSION_LOAD` | Load session | ID |
| `DETACH` | Remove element | First or all |
| `HTMLIFY` | HTMLify text | Wraps bare text nodes in `<span>` so they can be selected |
| `FORCE_STYLE` | Override style | CSS property, value |
| `EXECJS` | Execute javascript | On the page or an element |
| `ANGULAR_EXTRACT_NGMODEL` `ANGULAR_EXTRACT_SCOPE_PROPERTY` | Extract `$ngModel` / `$scope` property | AngularJS 1 |
| `ANGULAR_INPUT_NGMODEL` `ANGULAR_INPUT_SCOPE_PROPERTY` | Update `$ngModel` / `$scope` property | AngularJS 1 |
| `RECORD_TIMESTAMP` | Record timestamp | Date format |
| `THROW` | Throw error | Message |
| `NONE` | Do nothing | |

### Output formatters
Chained on extract steps, and used by the "Format text" pipe action. Regexes are case-insensitive.
`striphtml` `trim` `replace` `regex` (keep match) `ifregex` `ifnregex` `format` (`%1`) `uppercase` `lowercase`
`cutleft` `cutright` `round` `floor` `ceil` `prefix` `suffix` `datetime` `textpattern` (`%name%` groups)

## 5. Pipe actions (50 core)

`!` = required. Actions that call something take a maximum concurrency.

| Group | Action | Name | Fields | In → Out |
|---|---|---|---|---|
| dexi | `robot_execute` | Execute robot | robot!, concurrency, retries | robot inputs → result |
| dexi | `automatic_extract` | Extract using AI | type! | url → result |
| dexi | `datatype` | Data type | data type! | its fields → its fields |
| dexi | `dataset_read` | For each row in data set | data set! | → columns |
| dexi | `dataset_read_and_pop` | Remove rows from data set | data set!, limit | → columns |
| dexi | `dataset_write` | Save row to data set | data set! | row → success |
| dexi | `dataset_lookup` | Data set lookup | data set!, insert if empty | input → result, found |
| dexi | `dictionary_write` | Save entry to dictionary | dictionary! | depends on dictionary |
| dexi | `dictionary_lookup` | Dictionary lookup | dictionary!, verified only, insert if empty | depends on dictionary |
| dexi | `transformer_process` | Execute Transformer | transformer! | input type → output type |
| dexi | `task_add` | Create task | | id, name!, description, node, issue → success |
| dexi | `products_read` | For each product in index | index!, type!, latest only!, muted! | → product |
| dexi | `products_refresh` | Refresh product index | index! | → success |
| Text | `text_format` | Format text | variables, formatters! | text → text |
| Text | `text_split` | Split text | splitter!, limit | text → part |
| Text | `text_merge` | Combine text | combiner | text1, text2 → result |
| Math | `math_round` | Round | decimals | number → rounded |
| Math | `math_avg` `math_min` `math_max` | Average, Minimum, Maximum | | numbers → value |
| Math | `math_calculate` | Apply calculation | inputs!, expression! | inputs → result |
| Fixed | `static_value` | Fixed Text | value! | → value |
| Fixed | `timestamp_value` | Timestamp (Now) | format! | → value |
| Images | `image_filter` | Apply filter | filters! | image → image |
| Images | `image_resize` | Resize image | width!, height!, keep proportions | image → image |
| Images | `image_crop` | Crop image | x!, y!, width!, height! | image → image |
| Images | `image_ocr` | Extract OCR from image | mode!, language!, digits | image → text |
| Collections | `filter_by_query` | Filter rows | query! | input → matched, failed |
| Collections | `group_by_query` | Group rows | fields! | list → grouped, key, count |
| Collections | `deduplicate_rows` | Filter duplicate rows | unique fields! | input → results |
| Collections | `sort_rows` | Sort rows | sorting! | list → sorted |
| Collections | `count_rows` | Count rows | | list → count |
| Collections | `each_row` | Each row | | list → row |
| Collections | `collect` | Collect list | | item → list |
| Collections | `collect_bulk` | Collect chunks | chunk size! | item → list |
| Collections | `join_list` | Join list | delimiter, quotes | list → text |
| Collections | `pivot` | Pivot Data | pivot!, separator | list → rows |
| Collections | `reverse_pivot` | Reverse Pivot | column name!, fields!, include empty | row → row |
| Geography | `address_lookup` | Address lookup | account!, region, language | address! → row |
| Geography | `latlng_lookup` | Latitude/longitude lookup | account!, language | lat!, lng! → row |
| Transforms | `transform_explode` | As Fields | | object → one connector per property |
| Transforms | `transform_to_type` | Object to Fields | data type! | object → fields |
| Transforms | `transform_from_type` | Fields To Object | data type! | fields → object |
| Transforms | `parse_json` `parse_xml` | Parse JSON, Parse XML | data type! | text → object |
| Transforms | `parse_feed` | Parse Feed | | xml → site, items |
| Transforms | `transform_custom` | Custom Logic | inputs, JS!, output type!, output is list | inputs → result |
| Transforms | `transform_conditions` | Conditions | inputs!, conditions! | inputs → result |
| HTTP | `http_request` | HTTP Request | url, method, headers, body, TLS version | url, headers, body → headers, status, body |
| Data stores | `jdbc_write` | Write row to SQL DB | table! | columns (hidden for this account) |

Query operators: in, not in, equal, not equal, starts with, ends with, contains, does not contain, greater / lower
than (or equal), between, matches, does not match, image equals, image in.

**Integrations.** Built in: Google Sheets (read/write cell, read range, list sheets, clear range, A1
conversion), Facebook, Instagram, Foursquare, MonkeyLearn, BigML, Clearbit, Flickr, Diffbot, Semantria.
Installed as apps: Google Drive, Cloud Storage and Vision, S3, Azure Blob, OneDrive, Dropbox, FTP, SQL, MongoDB,
Cassandra, Slack, email, Twitter, Knack and others. Apps can add extractor steps as well as pipe actions.

## 6. Editors and debugging

**Extractor editor.** Live page on top, step graph below. Tabs: Steps, Elements, Network, Inputs, Outputs,
Results Preview, Settings, Versions, Console.

- Playback: restart, step back, step forward, play/pause. Loops show their index and can be moved to another iteration.
- Clicking an element suggests actions for it: extract, click, loop, wait, screenshot, select parent.
- "Extract table" on one cell found all columns, asked for names and types, and built loop, extracts and save.
- Drafts are separate from saved versions, and old versions can be restored.
- After a failed run, the editor reopens at the failed step with its saved pages, inputs, outputs and loop
  positions. Steps needing the server are blocked until restart.

**Pipe editor.** Drag-and-drop canvas with typed connectors. Debug mode replays a finished execution on a
timeline: breakpoints, speed, pause on error, node state, log.

## 7. Ideas for rado

**Keep:** the bot as one portable JSON file; steps declared as data (fields, types, help) so the editor, validator
and agent tools share one definition; selector fallback lists; the text and relative selectors; per-step
retries and error mode; "Extract table"; network filters; reopening a failed run at the failed step.

**Improve:**
- Readable step IDs and defaults left out, so files diff well and an agent can write them. dexi writes about
  20 mostly empty keys per step.
- A real `if`, instead of failing assertions plus skip branch.
- Nested loop bodies instead of only `next` pointers, so the file reads in execution order.
- One schema version and strict validation. dexi mixes types: string or object selectors, `"1"` or `1`.
- Record every run as a trace by default, and use it for both humans (timeline) and agents (query by step).

**Hard part to decide early:** restoring page state after each loop iteration. Chrome cannot snapshot a live
page. dexi appears to keep earlier pages open and open new ones on navigation *(inferred)*. Options are the
same approach with extra tabs, history navigation, or reload and replay.

**Skip at first:** AngularJS steps, WARC, address lookup, social integrations, CAPTCHA solving.

## 8. agito bug found on the way

`agito mcp --connect http://127.0.0.1:<port>` times out with Chrome 159. `get` in
`crates/agito/src/launch/endpoint.rs` reads to end of stream, but Chrome keeps the connection open despite
`Connection: close`. It should stop after `Content-Length` bytes. Passing the `ws://` URL works.
