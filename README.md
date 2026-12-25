# rado

A web scraping tool for humans and AI agents. A bot is a JSON file that either can write, and `rado` runs it in Chrome.

```
cargo install rado
rado edit books.json
rado run books.json --out books.csv
```

`rado edit` opens an editor, where you make a bot by clicking on the site. `rado run` gives its rows: as JSON, one object per
line, or as a CSV file. It needs Chrome or Chromium.

**[Read the documentation](https://tahahachana.github.io/rado/)**

- [Making a bot in the editor](https://tahahachana.github.io/rado/editor.html)
- [Mending a broken bot](https://tahahachana.github.io/rado/debugging.html)
- [Connecting an AI agent](https://tahahachana.github.io/rado/agents.html)
- [Example bots](https://github.com/TahaHachana/rado/tree/main/examples)

`rado help` lists all commands, and `rado steps` what a bot can do. Those who work on rado itself find how everything works in
the [specification](https://github.com/TahaHachana/rado/blob/main/docs/spec.md).

## License

[MIT](https://github.com/TahaHachana/rado/blob/main/LICENSE-MIT) or
[Apache-2.0](https://github.com/TahaHachana/rado/blob/main/LICENSE-APACHE), at your choice. The driver contains code and
descriptions from other projects: see [NOTICE.md](https://github.com/TahaHachana/rado/blob/main/NOTICE.md).
