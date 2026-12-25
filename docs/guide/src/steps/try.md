# try

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Run alternatives in order until one succeeds.

## Example

Use the search field, or a link if there is none.

```json
{
  "id": "find",
  "do": "try",
  "any": [
    [
      { "id": "query", "do": "fill", "at": "input[name=q]", "value": "${input.query}" }
    ],
    [
      { "id": "link", "do": "click", "at": "a.all-items" }
    ]
  ]
}
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `any` | list of list of [step](../steps.md) | **Required.** The alternatives, each a list of steps. |

It also has the [keys of every step](../steps.md#keys-of-every-step).
