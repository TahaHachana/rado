# rado

A web scraping tool. A bot is a JSON file, and `rado` runs it in Chrome. Humans and AI agents write bots the same way.

```
cargo install rado
rado run books.json
```

Rows go to standard output, one JSON object per line, or to a file with `--out rows.csv`. Other commands:

- `rado edit bot.json` opens the editor, where you make a bot by clicking on the site: see [making a bot in the editor](https://github.com/TahaHachana/rado/blob/main/examples/editor.md)
- `rado debug bot.json` runs a bot step by step, and lets you try selectors and mend steps on the live page
- `rado trace` shows what happened in the last run, and `rado trace --row 5` where a row came from
- `rado check bot.json` finds mistakes in a bot without running it
- `rado fmt bot.json` formats it
- `rado steps` lists the steps, and `rado steps click` explains one
- `rado mcp` lets AI agents write, run and debug bots: see [connecting an agent](https://github.com/TahaHachana/rado/blob/main/examples/agents.md)
- `rado schema` prints a JSON Schema for editors

It needs Chrome or Chromium. [`books.json`](https://github.com/TahaHachana/rado/blob/main/examples/books.json) is one of the
[examples](https://github.com/TahaHachana/rado/tree/main/examples) to start from, [mending a broken bot](https://github.com/TahaHachana/rado/blob/main/examples/debugging.md) shows how to debug one, and the
[specification](https://github.com/TahaHachana/rado/blob/main/docs/spec.md) says how everything works.

## License

[MIT](https://github.com/TahaHachana/rado/blob/main/LICENSE-MIT) or
[Apache-2.0](https://github.com/TahaHachana/rado/blob/main/LICENSE-APACHE), at your choice. The driver contains code and
descriptions from other projects: see [NOTICE.md](https://github.com/TahaHachana/rado/blob/main/NOTICE.md).
