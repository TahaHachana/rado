# Saving files

A bot can save files as well as rows: the pictures of products, the PDFs behind links, or a page as it was. This goes through each, on the
example pages. If they are not running yet:

```
git clone https://github.com/TahaHachana/rado
cd rado
python3 -m http.server -d examples/pages
```

Leave that running, and use another terminal for the rest.

If you have not made a bot in the editor yet, start with [Making a bot in the editor](editor.md).

## Only the pictures

Open the editor with a bot that is not there yet:

```
rado edit pictures.json
```

1. Leave it at a bot, call it `pictures`, give it the first page `http://localhost:8000/catalogue.html`, and choose **Create**. Then choose **Run**.
2. Choose **Pick**, and click the picture of the lamp. Choose **Save the picture of each of the 2 items**.
3. Choose **2 files** above the steps. Under **Files** are `lamp.svg` and `chair.svg`. Click one to see it, and where it is.

**Pick** offers **Save the file** for a link to a file too.

## Files that belong to a row

Mostly you want to know which file belongs to which product. This gets the name, the picture and the manual of each:

```
rado edit catalogue.json
```

1. Leave it at a bot again, call it `catalogue`, give it the same first page, and choose **Create**. Then choose **Run**.
2. **Pick** the name “Lamp”, and choose **Extract the list of 2 items**. The editor proposes `image`, `title` and `link`.
3. Rename `image` to `picture`, and `link` to `manual`. Change the type of both from `url` to `file`. As a `url`, you would get only the address.
4. Choose **Extract these from all 2**.

Each file has a step `download`, and its field in the row says where the file is. The bot does the same without the editor:

```
rado run catalogue.json
```

```
{"picture":"20261226-101500-3f2a/lamp.svg","title":"Lamp","manual":"20261226-101500-3f2a/lamp.pdf"}
{"picture":"20261226-101500-3f2a/chair.svg","title":"Chair","manual":"20261226-101500-3f2a/chair.pdf"}
```

The files keep the names that they have on the site. To call them something else, select the step `download`, and write for example `${row.title}` in `name`.
That stands for the title in the current row, and rado adds the ending.

## Where the files are

They are in the folder `files`, where you ran the bot. Each run has a folder of its own in there, named after the time, so no run replaces the
files of another. A second file with the same name gets a number, such as `Lamp-2.svg`. rado never deletes any of them.

`rado run catalogue.json --files ~/catalogue` puts them elsewhere. The paths in the rows start from that folder.

## A button that makes a file

Some pages make the file only when you click a button, so there is no address to take it from. The button “Export the list” is one of these:

```
rado edit export.json
```

1. Call the bot `export`, give it the same first page, choose **Create**, and then **Run**.
2. Open the menu of the step `open` with the right mouse button, choose **Add a step after it**, and then **download**.
3. **Pick** the button, and choose **Put the selector in the selected step**.
4. Open **More** in the form of the step, and tick `click`. Now the step clicks, and saves what the page then offers.
5. Choose **Continue**, and then **1 file** above the steps. It is `catalogue.csv`.

## A page as it was

The step [`pdf`](steps/pdf.md) prints the page. This bot keeps the page of each product:

```
rado edit sheets.json
```

1. Call the bot `sheets`, give it the first page `http://localhost:8000/products.html`, choose **Create**, and then **Run**.
2. **Pick** the name “Lamp”, and choose **Extract the list of 3 items** and **Extract these from all 3**.
3. Click the step `emit`. Choose the **▾** beside **Run again**, and then **Run to selected**. **Pick** the link “Details” of the lamp, and choose **Go to its page**.
4. The step `visit` has no steps yet. Click **No steps** below it, press the key **+**, and choose **pdf**.
5. In the form, write `${row.title}` in `name`, and `row.sheet` in `to`. The path of the file then goes to the field `sheet` of the row.
6. Choose **Continue**. Then choose **3 files**. They are `Lamp.pdf`, `Chair.pdf` and `Clock.pdf`.

[`screenshot`](steps/screenshot.md) takes a picture instead: of what the window shows, of the whole page if you tick `full`, or of one element with `at`.

## When a file does not come

The run fails, as with any step. If some products have no picture, select the step, open **More**, and set `onError` to `continue`: the field is `null` then,
and the bot goes on. A file of more than 100 MB is not saved either, unless `max` allows more megabytes.

To give a file to a site instead, there is [`upload`](steps/upload.md).
