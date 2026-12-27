# limit

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

Let the first rows through, and end what comes before.

## Example

Take ten rows, and open no more pages than they need.

```json
{ "id": "few", "do": "limit", "max": 10 }
```

## Keys

| Key | Takes | What it means |
|---|---|---|
| `max` | whole number, 1 or more; or one `${...}` reference | **Required.** How many. |

It also has the [keys of every stage](../stages.md#keys-of-every-stage).
