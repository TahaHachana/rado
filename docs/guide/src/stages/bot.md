# bot

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run a bot for each row, or once if it is the first stage. The bot's fields are added to the row, and there is a row for each that the bot outputs.

## Example

Open the page of each product, three at a time, and add its description to the row.

```json
{
  "id": "product",
  "do": "bot",
  "bot": "product.json",
  "with": { "url": "${row.url}" },
  "parallel": 3
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `bot` | path of a file in the flow's folder or one below, with / | **Required.** The bot's file, by its path from the flow's own file. |
| `with` | object with, by name, any JSON value; its strings may contain `${...}` | Default: `{}`. Values for the bot's inputs, by name. |
| `fields` | list of text; or object with, by name, text | Optional. The fields of the bot to take; all when left out. An object gives them other names: `{ "detailUrl": "url" }` takes `url` as `detailUrl`. |
| `into` | text | Optional. Put all of the bot's rows in one list field with this name, so that there is one row for each that came in. |
| `parallel` | whole number from 1 to 16 | Optional. How many runs of the bot go at the same time. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
