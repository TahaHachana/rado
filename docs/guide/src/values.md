# Selectors, values and conditions

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Some keys of [steps](steps.md) and of the [stages of flows](stages.md) take one of these.

## Selector

Which element a step is about. **Pick** in the editor writes these. They are CSS selectors, as in style sheets, and there is more that CSS does not have.

| Selector | Matches |
|---|---|
| `h2` | Every `<h2>` |
| `.price` | What has the class `price` |
| `#top` | What has the id `top` |
| `ul li` | Every `<li>` in a `<ul>` |
| `ul > li` | Those directly in it |
| `a[rel=next]` | Links with that attribute |
| `h1, h2` | What either of the two matches |
| `li:first`, `li:eq(2)`, `li:last` | The first, the third and the last `<li>` |
| `li:visible` | Those that can be seen |
| `td:text(Price)` | What has this in its text. `:text_contains(Price)` is the same |
| `td:text_is(Price)` | What has just this text |
| `td:text_start(Price)`, `td:text_end(EUR)` | What has this at the start or the end of its text |
| `td:text_matches(^\d+$)` | What has a text that matches a regular expression |
| `td:text_is(Price):next`, `h2:prev` | The element after it, and the one before it |
| `h2:parent`, `h2:closest(.product)` | What it is in: directly, or the nearest that matches |
| `iframe#pay >> input` | An `<input>` in that frame. `>>` leads into shadow roots too |
| `xpath=//h2` | An XPath |

- Upper and lower case are the same in texts. A text can be in quotes, as in `td:text("Price (EUR)")`.
- In a loop such as [`each`](steps/each.md), selectors look only within the current element. `:self` is that element, and `:page h1` looks in the whole page.
- If a selector matches several elements, the step takes the first, unless it is about all of them, as `each` is.
- In a list of selectors, the next one is tried when the ones before match nothing.

## Read

How to read a field from the page.

| Key | Takes | What it means |
|---|---|---|
| `at` | [selector](values.md#selector), or a list to try in order; may contain `${...}` | Optional. The element; the current one when left out. |
| `get` | text, html, value, count, exists, text_nodes, range, attr:NAME or css:NAME | Default: `"text"`. What to read: `text`, `html`, `value`, `count`, `exists`, `attr:NAME` or `css:NAME`; `text_nodes` for a list of the texts that stand directly in the element, not in others inside it; or `range` for the text from the element up to the one that `until` names. |
| `until` | [selector](values.md#selector), or a list to try in order; may contain `${...}` | Optional. With `range`, the element to stop before: the first match after `at`. |
| `all` | true or false | Default: `false`. Read every matching element, into a list. |
| `clean` | list of [Clean](values.md#clean) | Default: `[]`. Changes to the value, applied in order. Null is left as it is. |
| `optional` | true or false | Default: `false`. Give null when there is no such element, instead of failing. |

## Clean

One of these:

| Form | Takes | What it means |
|---|---|---|
| `"trim"` | | Remove whitespace at both ends. |
| `"strip_html"` | | Remove HTML tags. |
| `{ "replace": … }` | [regular expression, text] | Replace what a regular expression matches. `$1` in the replacement is the first group. `(?i)` at the start of the expression ignores case. |
| `{ "match": … }` | regular expression | Keep the first group a regular expression matches, or the whole match without groups. An error when nothing matches, or null in an `optional` field. |
| `{ "prefix": … }` | text; may contain `${...}` | Add text at the start. |
| `{ "suffix": … }` | text; may contain `${...}` | Add text at the end. |
| `"lower"` | | Make lowercase. |
| `"upper"` | | Make uppercase. |
| `{ "cut_before": … }` | text; may contain `${...}` | Remove everything up to and including the first occurrence of a text. |
| `{ "cut_after": … }` | text; may contain `${...}` | Remove the first occurrence of a text and everything after it. |
| `{ "number": … }` | "." or "," | Read the first number in a text, given what stands before its decimals: `","` reads `1.136,75 €` as 1136.75. An error when there is none, or null in an `optional` field. |
| `{ "round": … }` | whole number, 0 or more | Round to a number of decimals. |
| `"floor"` | | Round down. |
| `"ceil"` | | Round up. |
| `{ "date": … }` | text | Read a date written in this format, such as `%d %B %Y`. |

## Condition

One of these:

| Form | Takes | What it means |
|---|---|---|
| `{ "exists": … }` | [selector](values.md#selector), or a list to try in order; may contain `${...}` | An element matches. |
| `{ "missing": … }` | [selector](values.md#selector), or a list to try in order; may contain `${...}` | No element matches. |
| `{ "equals": … }` | [any JSON value; its strings may contain `${...}`, any JSON value; its strings may contain `${...}`] | Two values are equal. |
| `{ "matches": … }` | [text; may contain `${...}`, regular expression] | A text matches a regular expression. |
| `{ "js": … }` | JavaScript | JavaScript gives something true: an expression, or a function body with `return`. |
| `{ "all": … }` | list of [Condition](values.md#condition) | All of these hold. |
| `{ "any": … }` | list of [Condition](values.md#condition) | At least one of these holds. |
| `{ "not": … }` | [Condition](values.md#condition) | This does not hold. |

## Field

A field of an output row, or of a list or object.

| Key | Takes | What it means |
|---|---|---|
| `type` | "string" or "integer" or "number" or "boolean" or "datetime" or "url" or "file" or "list" or "object" | **Required.** Its type.<br>`"string"`: Text.<br>`"integer"`: A whole number.<br>`"number"`: A number.<br>`"boolean"`: true or false.<br>`"datetime"`: A date and time.<br>`"url"`: An absolute URL.<br>`"file"`: A file.<br>`"list"`: A list. `items` says of what.<br>`"object"`: An object. `fields` says with which fields. |
| `items` | [Field](values.md#field) | Optional. What a list holds. |
| `fields` | object with, by name, [Field](values.md#field) | Default: `{}`. The fields of an object, by name. |
| `required` | true or false | Default: `false`. Refuse to output a row without it. |

## SetField

How to work out a field.

| Key | Takes | What it means |
|---|---|---|
| `value` | any JSON value; its strings may contain `${...}` | Optional. The value. |
| `js` | JavaScript | Optional. JavaScript that gives the value: an expression, or a function body with `return`. It needs `type`. |
| `clean` | list of [Clean](values.md#clean) | Default: `[]`. Changes to the value, applied in order. Null is left as it is. |
| `type` | "string" or "integer" or "number" or "boolean" or "datetime" or "url" or "file" or "list" or "object" | Optional. The type to convert it to. When left out, that of the value, or a text if `clean` changed it as one.<br>`"string"`: Text.<br>`"integer"`: A whole number.<br>`"number"`: A number.<br>`"boolean"`: true or false.<br>`"datetime"`: A date and time.<br>`"url"`: An absolute URL.<br>`"file"`: A file.<br>`"list"`: A list. `items` says of what.<br>`"object"`: An object. `fields` says with which fields. |
| `items` | [Field](values.md#field) | Optional. What a list holds. |
| `fields` | object with, by name, [Field](values.md#field) | Default: `{}`. The fields of an object, by name. |

## Test

One of these:

| Form | Takes | What it means |
|---|---|---|
| `{ "equals": … }` | [any JSON value; its strings may contain `${...}`, any JSON value; its strings may contain `${...}`] | Two values are equal. |
| `{ "at_most": … }` | [any JSON value; its strings may contain `${...}`, any JSON value; its strings may contain `${...}`] | The first value is as much as the second, or less. Numbers and dates are compared as such, others as texts. It does not hold for null. |
| `{ "at_least": … }` | [any JSON value; its strings may contain `${...}`, any JSON value; its strings may contain `${...}`] | The first value is as much as the second, or more, compared as in `at_most`. |
| `{ "matches": … }` | [text; may contain `${...}`, regular expression] | A text matches a regular expression. |
| `{ "js": … }` | JavaScript | JavaScript gives something true: an expression, or a function body with `return`. |
| `{ "all": … }` | list of [Test](values.md#test) | All of these hold. |
| `{ "any": … }` | list of [Test](values.md#test) | At least one of these holds. |
| `{ "not": … }` | [Test](values.md#test) | This does not hold. |

## Summary

One of these:

| Form | Takes | What it means |
|---|---|---|
| `"count"` | | How many rows there are. |
| `{ "sum": … }` | text | The sum of a field. |
| `{ "min": … }` | text | The smallest value of a field. |
| `{ "max": … }` | text | The largest value of a field. |
| `{ "average": … }` | text | The average of a field. |
| `{ "first": … }` | text | The first value of a field. |
| `{ "list": … }` | text | All values of a field, in a list. |
