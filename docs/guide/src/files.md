# Saving files

A bot can save files as well as rows: the pictures of products, the PDFs behind links, or a page as it was. This goes through each, on the
example pages. If they are not running yet:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

## In the editor

Open the editor with a bot that is not there yet:

```
rado edit pictures.json
```

1. Leave it at a bot, call it `pictures`, give it the first page `http://localhost:8000/catalogue.html`, and choose **Create**. Then choose **Run**.
2. Choose **Pick**, and click the picture of the lamp. Choose **Save the picture of each of the 2 li**.
3. Choose **2 files** above the steps. Under **Files** are `lamp.svg` and `chair.svg`. Click one to see it, and where it is.

**Pick** offers **Save the file** for a link to a file too. For more than the picture, extract the list as in
[Making a bot in the editor](editor.md#the-list), and give the picture the type `file`.

## By hand

[`download`](steps/download.md) saves what a link leads to, or what a picture shows. Save this bot as `catalogue.json`:

```json
{
  "rado": 1,
  "name": "catalogue",
  "output": {
    "name": { "type": "string" },
    "picture": { "type": "file" },
    "manual": { "type": "file" }
  },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/catalogue.html" },
    {
      "id": "items",
      "do": "each",
      "at": ".item",
      "steps": [
        { "id": "read", "do": "extract", "fields": { "name": { "at": "h2" } } },
        {
          "id": "picture",
          "do": "download",
          "at": "img",
          "name": "${row.name}",
          "to": "row.picture"
        },
        { "id": "manual", "do": "download", "at": "a", "to": "row.manual" },
        { "id": "save", "do": "emit" }
      ]
    }
  ]
}
```

```
rado run catalogue.json
```

```
{"name":"Lamp","picture":"20261226-101500-3f2a/Lamp.svg","manual":"20261226-101500-3f2a/lamp.pdf"}
{"name":"Chair","picture":"20261226-101500-3f2a/Chair.svg","manual":"20261226-101500-3f2a/chair.pdf"}
```

- `at` is the link or the picture, within the current item.
- `name` is what to call the file. The picture is named after the product, and rado adds the ending. Without a `name`, as for the manual, the
  file keeps the one that it has on the site.
- `to` puts the path of the file in the row, so you know which file belongs to which product. Such a field has the type `file`.

## Where the files are

They are in the folder `files`, where you ran the bot. Each run has a folder of its own in there, named after the time, so no run replaces the
files of another. A second file with the same name gets a number, such as `Lamp-2.svg`. rado never deletes any of them.

`rado run catalogue.json --files ~/catalogue` puts them elsewhere. The paths in the rows start from that folder.

## A button that makes a file

Some pages make the file only when you click a button, so there is no address to take it from. `"click": true` clicks, and saves what the page
then offers:

```json
{
  "rado": 1,
  "name": "export",
  "output": { "list": { "type": "file" } },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/catalogue.html" },
    { "id": "export", "do": "download", "at": "#export", "click": true, "to": "row.list" },
    { "id": "save", "do": "emit" }
  ]
}
```

```
rado run export.json
```

```
{"list":"20261226-101502-81c4/catalogue.csv"}
```

## A page as it was

[`pdf`](steps/pdf.md) prints the page, and [`screenshot`](steps/screenshot.md) takes a picture of it. This bot keeps the page of each product:

```json
{
  "rado": 1,
  "name": "sheets",
  "output": { "name": { "type": "string" }, "sheet": { "type": "file" } },
  "steps": [
    { "id": "open", "do": "goto", "url": "http://localhost:8000/products.html" },
    {
      "id": "products",
      "do": "each",
      "at": ".product",
      "steps": [
        { "id": "card", "do": "extract", "fields": { "name": { "at": "h2" } } },
        {
          "id": "detail",
          "do": "visit",
          "at": "a",
          "steps": [
            { "id": "print", "do": "pdf", "name": "${row.name}", "to": "row.sheet" }
          ]
        },
        { "id": "save", "do": "emit" }
      ]
    }
  ]
}
```

```
rado run sheets.json
```

```
{"name":"Lamp","sheet":"20261226-101504-c07e/Lamp.pdf"}
{"name":"Chair","sheet":"20261226-101504-c07e/Chair.pdf"}
{"name":"Clock","sheet":"20261226-101504-c07e/Clock.pdf"}
```

`screenshot` takes what the window shows, the whole page with `"full": true`, or one element with `at`.

## When a file does not come

The run fails, as with any step. If some products have no picture, give the step `"onError": "continue"`: the field is `null` then, and the
bot goes on. A file of more than 100 MB is not saved either, unless `max` allows more megabytes.

To give a file to a site instead, there is [`upload`](steps/upload.md).
