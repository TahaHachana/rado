# Connecting an agent

`rado mcp` is an [MCP](https://modelcontextprotocol.io) server. An AI agent that is connected to it can look at a site, write a
bot, run it, and mend it when the site changes.

Give it a folder for the bots. With Claude Code:

```
claude mcp add rado -- rado mcp --dir ~/bots
```

Other programs have a file for this, often in this form. The folder must be a full path:

```json
{ "mcpServers": { "rado": { "command": "rado", "args": ["mcp", "--dir", "/home/me/bots"] } } }
```

Then ask for what you want: which site, what a row is, and which fields it has. For example:

> Build a rado bot for https://books.toscrape.com and save it as books.json. One row for each book of the first 3 pages: title,
> price as a number, and the UPC, which is on the book's own page. Run it and check the rows.

## The tools

| Tool | Does |
|---|---|
| `steps` | Explains the bot format and the types of steps |
| `check` | Finds mistakes in a bot, and writes it to a file |
| `run` | Runs a bot |
| `results` | Shows the rows of a run, or what each step did |
| `open` | Starts a session: a bot that pauses, or only a page to explore |
| `look` | Shows the page of a session, with a selector for each element |
| `debug` | Goes through a bot step by step, tries selectors and steps, and mends the bot |
| `close` | Ends a session or a run |

The bots are ordinary files. You can run them yourself, without an agent: `rado run ~/bots/books.json`.

## What it can and cannot do

- It reads and writes `.json` files in that folder only, and opens no files of your computer in the browser. It can open any
  website that your computer can reach, those in your own network too.
- It is not given secrets. A bot can use one through a `secret` input: set `RADO_SECRET_PASSWORD` for the server, and the bot
  reads it as `${input.password}`. The agent sees `***` instead.
- A web page can have text that tries to give an agent orders. rado marks all text from pages as such, but it is up to the
  agent to ignore it. Look at a bot before you run it with secrets or on a site where you are signed in.
