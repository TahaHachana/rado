# First rows

In a few minutes you will have a table of books, with their names and prices. They come from
[books.toscrape.com](https://books.toscrape.com), a shop that was made for practising: nothing in it can be bought or broken.

## Install rado

1. You need Chrome or Chromium. If you use one of them already, that will do.
2. Install [Rust](https://rustup.rs), which builds rado. On Linux it needs a C compiler too, such as the package `build-essential` of Ubuntu.
3. In a new terminal, run:

```
cargo install rado
```

This can take some minutes, once.

## Start a bot

A **bot** is a file that says where to go and what to read there. Start one:

```
rado edit books.json
```

The editor opens in your browser, and asks what you want to make. Leave it at a bot, enter `books` as the name and `books.toscrape.com` as the
first page, and choose **Create**. Then choose **Run**. The shop shows at the top left.

## Click on what you want

1. Choose **Pick**, and click the name of the first book, “A Light in the ...”.
2. The editor sees that there are 20 like it. Choose **Extract the list of 20 li**. (`li` is what the page calls an entry of a list.)
3. A table shows what can be read of each book. Untick `link` and `image`, so that `name` and `priceColor` are left, and call
   the second one `price`.

![The fields of a book, with a tick, a name, a type and the first values of each. Two are ticked: “name” and “price”.](pictures/first-fields-light.png)
![The fields of a book, with a tick, a name, a type and the first values of each. Two are ticked: “name” and “price”.](pictures/first-fields-dark.png)

4. Choose **Extract these from all 20**.

The bot reads all 20 books, and they appear under **Rows**:

![The rows that the bot gave: a numbered table with the name and the price of each book.](pictures/first-rows-light.png)
![The rows that the bot gave: a numbered table with the name and the price of each book.](pictures/first-rows-dark.png)

## Take the rows with you

Choose **Save as CSV** above the rows. Your browser saves them as `books-rows.csv`, which opens in any spreadsheet program.

## Use the bot

The bot is saved already, so you can close the editor's tab. The editor ends a minute later, and then the terminal is free again. Now the bot
works without it:

```
rado run books.json --out books.csv
```

`books.csv` is such a file too. It starts like this:

```
name,price
A Light in the Attic,51.77
Tipping the Velvet,53.74
Soumission,50.1
```

Run it again tomorrow, and you get the prices of tomorrow.

## What next

- [Making a bot in the editor](editor.md) goes on from here: opening the page of each product, and what to do when something is missing.
- To try your own site, do the same with its address. Look at its terms first: not every site allows this.
  Under **Settings**, `delay` lets the bot wait between pages, so that it is no burden. `1000` is a second.
