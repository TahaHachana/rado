# rado

**A web scraping tool for humans and AI agents**

rado collects data from websites. You make a **bot**, which says where to go and what to read there, and rado runs it in Chrome and
gives you rows: as JSON, or as a table for a spreadsheet.

A bot is a small file. You can make one by clicking on the site, write it yourself, or have an AI agent do it. All three work
on the same file, so you can change from one to another at any time.

## Installing

You need Chrome or Chromium, and [Rust](https://rustup.rs). Then:

```
cargo install rado
```

## Where to go from here

- [First rows](first.md): a table of books in a few minutes. Start here
- [Making a bot in the editor](editor.md): more about each product, from its own page, still without writing anything
- [Writing a bot by hand](by-hand.md): what is in the file, and how to write one yourself
- [Saving files](files.md): pictures, PDFs, and pages as they were
- [Many inputs and pages at once](many.md): run a bot for a whole table, several at a time
- [Comparing two shops with a flow](flows.md): connect bots, and hear only of what changed
- [Mending a broken bot](debugging.md): find out why a bot fails, and change it on the page where it failed
- [Common problems](problems.md): rows are missing, a banner is in the way, a site wants a login
- [Connecting an agent](agents.md): let an AI agent build, run and mend bots

The reference has all [steps](steps.md) that a bot can take, all [stages](stages.md) of flows, and all [commands](commands.md). `rado steps` and `rado help` list them too.

The other guides use pages that come with rado's source code. To follow them, get that first, and run the commands in its folder:

```
git clone https://github.com/TahaHachana/rado
cd rado
```

There are more [example bots](https://github.com/TahaHachana/rado/tree/main/examples) in it.
