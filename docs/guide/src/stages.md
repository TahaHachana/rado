# Stages of flows

<!-- Made by `cargo xtask docs`. Changes here are lost. -->

A flow is a list of stages, through which rows go from the first to the last. `do` says of which type each one is. `rado steps --flow` prints this list too, and `rado steps --flow join` describes one of them.

| Stage | What it does |
|---|---|
| [`bot`](stages/bot.md) | Run a bot for each row, or once if it is the first stage. The bot's fields are added to the row, and there is a row for each that the bot outputs. |
| [`read`](stages/read.md) | Give the rows of a `.csv`, `.json` or `.jsonl` file. Only as a first stage. |
| [`set`](stages/set.md) | Set or change fields. All values are worked out from the row as it came in. |
| [`filter`](stages/filter.md) | Let only the rows through for which a condition holds. |
| [`unique`](stages/unique.md) | Let only the first of the rows through that have the same values in some fields. |
| [`split`](stages/split.md) | Make a row for each item of a list field, which is gone afterwards. An empty list gives none. The fields of items that are objects are added to the row. |
| [`sort`](stages/sort.md) | Put the rows in order. It waits for all of them. |
| [`group`](stages/group.md) | Make one row of all that have the same values in some fields. It waits for all of them. |
| [`limit`](stages/limit.md) | Let the first rows through, and end what comes before. |
| [`merge`](stages/merge.md) | Give the rows of several sources, one after the other. Only as a first stage. |
| [`join`](stages/join.md) | Add fields of the rows of another source that match. It waits for all rows of that source. |
| [`store`](stages/store.md) | Keep rows from one run to the next, and say what is new. The editor has a file for them, and `rado run` takes one with `--store`. |

## Keys of every stage

| Key | Takes | What it means |
|---|---|---|
| `id` | a lowercase letter, then lowercase letters, digits, _ or - | **Required.** The stage's name in logs and errors. Unique in the flow. |
| `note` | text | Optional. A comment. It has no effect. |
| `onError` | "fail" or "skip" or "continue" | Default: `"fail"`. What happens when the stage fails for a row.<br>`"fail"`: End the flow.<br>`"skip"`: Drop the row.<br>`"continue"`: Go on with null in the fields that the stage gives. |
| `retry` | whole number, 0 or more | Default: `0`. Extra attempts before `onError` applies. |
