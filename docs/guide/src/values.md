# Reading, cleaning and conditions

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Some keys of [steps](steps.md) take one of these.

## Read

How to read a field from the page.

| Key | Takes | What it means |
|---|---|---|
| `at` | selector, or a list to try in order; may contain `${...}` | Optional. The element; the current one when left out. |
| `get` | text, html, value, count, exists, text_nodes, range, attr:NAME or css:NAME | Default: `"text"`. What to read: `text`, `html`, `value`, `count`, `exists`, `attr:NAME` or `css:NAME`; `text_nodes` for a list of the texts that stand directly in the element, not in others inside it; or `range` for the text from the element up to the one that `until` names. |
| `until` | selector, or a list to try in order; may contain `${...}` | Optional. With `range`, the element to stop before: the first match after `at`. |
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
| `{ "exists": … }` | selector, or a list to try in order; may contain `${...}` | An element matches. |
| `{ "missing": … }` | selector, or a list to try in order; may contain `${...}` | No element matches. |
| `{ "equals": … }` | [any JSON value; its strings may contain `${...}`, any JSON value; its strings may contain `${...}`] | Two values are equal. |
| `{ "matches": … }` | [text; may contain `${...}`, regular expression] | A text matches a regular expression. |
| `{ "js": … }` | JavaScript | JavaScript gives something true: an expression, or a function body with `return`. |
| `{ "all": … }` | list of [Condition](values.md#condition) | All of these hold. |
| `{ "any": … }` | list of [Condition](values.md#condition) | At least one of these holds. |
| `{ "not": … }` | [Condition](values.md#condition) | This does not hold. |
