# rado

A web scraping tool. A bot is a JSON file, and `rado` runs it in Chrome. Humans and AI agents write bots the same way.

```
cargo install --path crates/rado-cli
rado run examples/books.json
```

Rows go to standard output, one JSON object per line, or to a file with `--out rows.csv`. Other commands:

- `rado check bot.json` finds mistakes in a bot without running it
- `rado fmt bot.json` formats it
- `rado steps` lists the steps, and `rado steps click` explains one
- `rado schema` prints a JSON Schema for editors

[`examples`](examples) has bots to start from, and [`docs/spec.md`](docs/spec.md) says how everything works.
