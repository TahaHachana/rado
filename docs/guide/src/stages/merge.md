# merge

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Give the rows of several sources, one after the other. Only as a first stage.

## Example

Put the products of two shops in one list.

```json
{
  "id": "both",
  "do": "merge",
  "sources": [
    [
      { "id": "here", "do": "bot", "bot": "shop-a.json" }
    ],
    [
      { "id": "there", "do": "bot", "bot": "shop-b.json" }
    ]
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `sources` | list of list of [stage](../stages.md) | **Required.** The sources, each a list of stages. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
