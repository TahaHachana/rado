//! The bots in `examples`: valid, formatted, and giving the right rows on their pages.

use std::path::{Path, PathBuf};
use std::process::Command;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn rado(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

#[test]
fn the_examples_are_valid_and_formatted() {
    let files = ["", "shops"].map(|folder| std::fs::read_dir(examples().join(folder)).unwrap());
    let paths = files.into_iter().flatten().map(|file| file.unwrap().path());
    let bots: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(bots.len(), 13);
    for bot in bots {
        let bot = bot.to_str().unwrap();
        for args in [&["check", bot][..], &["fmt", "--check", bot]] {
            let (code, out, err) = rado(args);
            assert_eq!(code, Some(0), "{args:?} {out} {err}");
        }
    }
}

/// The bot that the spec shows is the one in `examples`, which runs on the real site.
#[test]
fn the_spec_shows_the_books_bot() {
    let spec = std::fs::read_to_string(examples().join("../docs/spec.md")).unwrap();
    let spec = spec.replace("\r\n", "\n");
    let mut blocks = spec.split("```json\n").skip(1);
    let shown = blocks.find(|block| block.contains("books.toscrape.com"));
    let shown = shown.unwrap().split("```").next().unwrap();
    let kept = std::fs::read_to_string(examples().join("books.json")).unwrap();
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(json(shown), json(&kept));
}

#[cfg(feature = "integration")]
#[path = "../../rado-cdp/tests/common/mod.rs"]
mod common;

/// Serves the pages of the examples, and returns their address.
#[cfg(feature = "integration")]
async fn serve_pages() -> String {
    let files = std::fs::read_dir(examples().join("pages")).unwrap();
    let pages: Vec<_> = files
        .map(|file| {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            (format!("/{name}"), std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    let routes: Vec<_> = pages
        .iter()
        .map(|(path, body)| (path.as_str(), 200, body.as_str()))
        .collect();
    common::serve(&routes).await
}

/// Milestone 1 is done when these run: a table, a list with detail pages, pagination, load more,
/// infinite scroll and a form.
#[cfg(feature = "integration")]
#[tokio::test(flavor = "multi_thread")]
async fn the_examples_give_the_right_rows() {
    use serde_json::{Value, json};

    let site = serve_pages().await;

    let country = |name: &str, capital: &str, population: u32, languages: &[&str], id: &str| {
        json!({ "name": name, "capital": capital, "population": population,
                "languages": languages, "link": format!("{site}/table.html#{id}") })
    };
    let quote = |text: &str, author: &str, page: u32| json!({ "text": text, "author": author, "page": page });
    let stories: Vec<_> = (1..=7)
        .map(|i| json!({ "title": format!("Story {i}"), "day": format!("2026-12-{}", 25 - i) }))
        .collect();
    let train = |time: &str, price: f64| {
        json!({ "trip": "Basel to Zürich", "options": "2026-12-24, class 1, with a bicycle",
                "time": time, "price": price })
    };
    let expected = [
        (
            "table",
            vec![
                country(
                    "Switzerland",
                    "Bern",
                    9_050_000,
                    &["German", "French", "Italian", "Romansh"],
                    "ch",
                ),
                country("Iceland", "Reykjavík", 390_000, &["Icelandic"], "is"),
                country("Nauru", "", 12_000, &["Nauruan", "English"], "nr"),
            ],
        ),
        (
            "list-detail",
            vec![
                json!({ "name": "Lamp", "price": 49.0, "description": "A lamp for the desk.",
                        "variants": [{ "sku": "L1-1", "name": "White" }, { "sku": "L1-2", "name": "Black" }] }),
                json!({ "name": "Chair", "price": 120.5, "description": "Sits four hours without a creak.",
                        "variants": [{ "sku": "C2-1", "name": "Oak" }] }),
                json!({ "name": "Clock", "price": 18.0, "description": null, "variants": null }),
            ],
        ),
        (
            "pagination",
            vec![
                quote("Well begun is half done.", "Aristotle", 1),
                quote("Simplicity is the ultimate sophistication.", "Unknown", 1),
                quote("Measure twice, cut once.", "Proverb", 2),
                quote("The map is not the territory.", "Alfred Korzybski", 2),
                quote("Make haste slowly.", "Augustus", 3),
            ],
        ),
        ("load-more", stories.clone()),
        ("infinite-scroll", stories),
        (
            "form",
            vec![
                train("07:02", 74.0),
                train("09:32", 58.0),
                train("12:15", 39.0),
            ],
        ),
    ];
    let runs = expected.map(|(name, expected)| {
        let site = format!("site={site}");
        tokio::task::spawn_blocking(move || {
            let bot = examples().join(format!("{name}.json"));
            let mut args = vec!["run", bot.to_str().unwrap(), "--strict", "--input", &site];
            if name == "form" {
                args.extend(["--input", "from=Basel"]);
            }
            let (code, out, err) = rado(&args);
            assert_eq!(code, Some(0), "{name}: {err}");
            let rows = out.lines().map(|line| serde_json::from_str(line).unwrap());
            assert_eq!(rows.collect::<Vec<Value>>(), expected, "{name}: {err}");
        })
    });
    for run in runs {
        run.await.unwrap();
    }
}

/// What `rado trace --failed` says of the broken bot.
#[cfg(feature = "integration")]
const FAILED: &str = "\
products (each) #2
  [0]
    detail (visit) #4
      facts (extract) #5
";

/// How the bot is mended in `rado debug`. Lines with `>` are typed.
#[cfg(feature = "integration")]
const SESSION: &str = r#"> continue
failed at facts (extract) in products[0]  http://localhost:8000/product-1.html
price: nothing matched .cost within 10000 ms
> find .price
.price matched 1
  <p class="price">Price: 49.00 EUR</p>
> edit facts { "do": "extract", "fields": { "price": { "at": ".price", "clean": [{ "replace": ["[^0-9.]", ""] }] }, "description": { "at": ".description", "optional": true } } }
it applies the next time the step runs; `save` keeps it
> retry
at has-variants (if) in products[0]  http://localhost:8000/product-1.html
> row
  name = "Lamp"
  price = "49.00"
> save
saved
> continue
row 1: {"name":"Lamp","price":49.0,
row 2: {"name":"Chair","price":120.5,
row 3: {"name":"Clock","price":18.0,
"#;

/// Milestone 2 is done when a broken bot is understood from its trace alone, and mended in a debug
/// session without a restart. The bot is that of `docs/guide/src/debugging.md`, which mends it in the
/// editor.
#[cfg(feature = "integration")]
#[tokio::test(flavor = "multi_thread")]
async fn the_guide_mends_a_broken_bot() {
    use std::io::Write;
    use std::process::Stdio;

    let site = serve_pages().await;
    let guide = std::fs::read_to_string(examples().join("../docs/guide/src/debugging.md")).unwrap();
    // Nothing on these pages comes late.
    let guide = guide.replace("\r\n", "\n").replace("10000 ms", "1000 ms");
    let mut blocks = guide.split("```\n").skip(1).step_by(2);
    let (commands, error) = (blocks.next().unwrap(), blocks.next().unwrap());
    let session = SESSION
        .replace("10000 ms", "1000 ms")
        .replace("http://localhost:8000", &site);

    let folder = std::env::temp_dir().join(format!("rado-guide-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let whole = std::fs::read_to_string(examples().join("list-detail.json")).unwrap();
    let whole = whole.replace("http://localhost:8000", &site);
    let whole = whole.replacen(
        "\"steps\"",
        "\"settings\": { \"timeout\": 1000 }, \"steps\"",
        1,
    );
    assert!(commands.contains(r#"sed 's/"\.price"/".cost"/' examples/list-detail.json"#));
    let broken = whole.replace("\".price\"", "\".cost\"");
    assert_ne!(whole, broken);
    let bot = folder.join("shop.json");
    std::fs::write(&bot, &broken).unwrap();

    let start = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(args)
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let rado = |args: &[&str]| {
        let out = start(args).wait_with_output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    tokio::task::block_in_place(|| {
        let (code, _, err) = rado(&["run", "shop.json"]);
        assert_eq!(code, Some(1), "{err}");
        assert!(err.contains(error.trim()), "{err}");

        // The trace alone says which step it was, and has the page with the right class.
        let (_, out, _) = rado(&["trace", "--failed"]);
        for line in FAILED.lines() {
            assert!(out.contains(line), "no {line:?} in {out}");
        }
        let (_, out, _) = rado(&["trace", "--event", "5"]);
        let file = out.lines().find(|line| line.ends_with(".html")).unwrap();
        let page = std::fs::read_to_string(folder.join(file.trim())).unwrap();
        assert!(
            page.contains(r#"<p class="price">Price: 49.00 EUR</p>"#),
            "{page}"
        );

        let mut debug = start(&["debug", "shop.json", "--headless"]);
        let typed = session.lines().filter_map(|line| line.strip_prefix("> "));
        let typed: Vec<_> = typed.collect();
        let mut stdin = debug.stdin.take().unwrap();
        stdin
            .write_all((typed.join("\n") + "\n").as_bytes())
            .unwrap();
        drop(stdin);
        let out = debug.wait_with_output().unwrap();
        let shown = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(0), "{shown}");
        let mut from = 0;
        for line in session.lines().filter(|line| !line.starts_with("> ")) {
            let at = shown[from..].find(line);
            from += at.unwrap_or_else(|| panic!("no {line:?} after {from} in {shown}"));
        }

        // Saved, it is the bot as it was before.
        let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let saved = std::fs::read_to_string(&bot).unwrap();
        assert_eq!(json(&saved), json(&whole));
        let (code, out, err) = rado(&["run", "shop.json"]);
        assert_eq!((code, out.lines().count()), (Some(0), 3), "{err}");
    });
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Serves the pages of a folder slowly, as they are just then, and PDFs only to who is signed in.
/// Also gives what was asked for, and how much of that at the same time at most.
#[cfg(feature = "integration")]
async fn serve_members(
    pages: PathBuf,
) -> (
    String,
    std::sync::Arc<std::sync::Mutex<(Vec<String>, usize)>>,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new((Vec::new(), 0)));
    let (log, now) = (asked.clone(), Arc::new(AtomicUsize::new(0)));
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (log, now, pages) = (log.clone(), now.clone(), pages.clone());
            tokio::spawn(async move {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    if socket.read_buf(&mut request).await.unwrap_or_default() == 0 {
                        return;
                    }
                }
                let request = String::from_utf8_lossy(&request).to_lowercase();
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                {
                    let mut log = log.lock().unwrap();
                    log.0.push(path.clone());
                    log.1 = log.1.max(now.fetch_add(1, Ordering::SeqCst) + 1);
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                let name = path.split('?').next().unwrap_or_default();
                let kind = match name.rsplit('.').next().unwrap_or_default() {
                    "pdf" => "application/pdf",
                    "js" => "text/javascript",
                    _ => "text/html",
                };
                let is_refused = kind == "application/pdf" && !request.contains("member=ann");
                let page = std::fs::read(pages.join(&name[1..]));
                let (status, body) = match page {
                    _ if is_refused => ("403 No", Vec::new()),
                    Ok(page) => ("200 OK", page),
                    Err(_) => ("404 No", Vec::new()),
                };
                let length = body.len();
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(&[head.into_bytes(), body].concat()).await;
            });
        }
    });
    (site, asked)
}

/// Milestone 5 is done when a bot saves a file from each detail page of a list, signed in, for a
/// list of inputs in parallel: `invoices.json`, as the readme of the examples runs it.
#[cfg(feature = "integration")]
#[tokio::test(flavor = "multi_thread")]
async fn the_invoices_of_several_years_are_saved() {
    use serde_json::{Value, json};

    let (site, asked) = serve_members(examples().join("pages")).await;
    let readme = std::fs::read_to_string(examples().join("README.md")).unwrap();
    let command = readme.lines().find(|line| line.contains("--session"));
    let command = command.unwrap();
    let command = command
        .strip_prefix("RADO_SECRET_PASSWORD=rado rado ")
        .unwrap();
    let folder = std::env::temp_dir().join(format!("rado-invoices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir(&folder).unwrap();

    let invoice = |number: &str, date: &str, total: f64| json!({ "number": number, "date": date, "total": total });
    let expected = [
        invoice("2024-1", "2024-03-02", 49.0),
        invoice("2024-2", "2024-11-18", 120.5),
        invoice("2025-1", "2025-01-09", 18.0),
        invoice("2025-2", "2025-06-30", 1250.0),
        invoice("2025-3", "2025-12-01", 67.5),
    ];
    // The second run is signed in, and does not need the password.
    for (password, signs_in) in [("rado", true), ("wrong", false)] {
        *asked.lock().unwrap() = (Vec::new(), 0);
        let args = command
            .split(' ')
            .map(|arg| match arg.strip_prefix("examples/") {
                Some(name) => examples().join(name).to_str().unwrap().to_owned(),
                None => arg.to_owned(),
            });
        let run = tokio::process::Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(args)
            .args(["--strict", "--input", &format!("site={site}")])
            .env("RADO_SECRET_PASSWORD", password)
            .current_dir(&folder)
            .kill_on_drop(true)
            .output();
        let run = tokio::time::timeout(std::time::Duration::from_secs(60), run);
        let out = run.await.expect("it ends").unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(0), "{err}");
        assert!(err.contains("2 entries, 5 rows in"), "{err}");
        assert!(err.contains("5 files in files"), "{err}");

        let rows = String::from_utf8(out.stdout).unwrap();
        let rows = rows.lines().map(|line| serde_json::from_str(line).unwrap());
        let mut rows: Vec<Value> = rows.collect();
        // Those of the years mix, but each year is in order.
        rows.sort_by_key(|row| row["date"].as_str().unwrap()[..4].to_owned());
        let mut runs = Vec::new();
        for row in &mut rows {
            let file = row.as_object_mut().unwrap().remove("file").unwrap();
            let file = file.as_str().unwrap();
            let number = row["number"].as_str().unwrap();
            let (run, name) = file.split_once('/').unwrap();
            assert_eq!(name, format!("{number}.pdf"));
            let page = examples().join(format!("pages/invoice-{number}.pdf"));
            let saved = std::fs::read(folder.join("files").join(file)).unwrap();
            assert_eq!(saved, std::fs::read(page).unwrap(), "{file}");
            runs.push(run.to_owned());
        }
        assert_eq!(rows, expected);
        runs.dedup();
        assert_eq!(runs.len(), 2, "a folder for each year: {runs:?}");

        let (asked, at_once) = &*asked.lock().unwrap();
        let logins = asked.iter().filter(|path| *path == "/login.html").count();
        assert_eq!(logins > 0, signs_in, "{asked:?}");
        assert!(*at_once > 1, "{asked:?}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Milestone 6 is done when a flow gets the products of two shops, opens the page of each in
/// parallel, joins them, and gives only what changed since the last run; and when a failure in it is
/// explained from the trace alone: `shops/price-watch.json`, as the readme of the examples runs it.
#[cfg(feature = "integration")]
#[tokio::test(flavor = "multi_thread")]
async fn the_prices_of_two_shops_are_watched() {
    use serde_json::{Value, json};

    let folder = std::env::temp_dir().join(format!("rado-prices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    // The readme names them from the folder that `examples` is in.
    let copy = |from: &str| {
        std::fs::create_dir_all(folder.join(from)).unwrap();
        for file in std::fs::read_dir(examples().join("..").join(from)).unwrap() {
            let file = file.unwrap();
            if file.path().is_file() {
                std::fs::copy(file.path(), folder.join(from).join(file.file_name())).unwrap();
            }
        }
    };
    copy("examples/shops");
    copy("examples/pages");
    let change = |file: &str, from: &str, to: &str| {
        let file = folder.join("examples").join(file);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(from), "{text}");
        std::fs::write(file, text.replacen(from, to, 1)).unwrap();
    };
    let (site, asked) = serve_members(folder.join("examples/pages")).await;
    let readme = std::fs::read_to_string(examples().join("README.md")).unwrap();
    let command = readme.lines().find(|line| line.contains("--store"));
    let command = command.unwrap().strip_prefix("rado ").unwrap();

    let start = |args: Vec<&str>| {
        let run = tokio::process::Command::new(env!("CARGO_BIN_EXE_rado"))
            .args(args)
            .current_dir(&folder)
            .kill_on_drop(true)
            .output();
        async {
            let run = tokio::time::timeout(std::time::Duration::from_secs(60), run);
            let out = run.await.expect("it ends").unwrap();
            let text = |bytes| String::from_utf8(bytes).unwrap();
            (out.status.code(), text(out.stdout), text(out.stderr))
        }
    };
    let input = format!("site={site}");
    let run = async || {
        let mut args: Vec<_> = command.split(' ').collect();
        args.extend(["--strict", "--input", &input]);
        let (code, out, err) = start(args).await;
        let rows = out.lines().map(|line| serde_json::from_str(line).unwrap());
        (code, rows.collect::<Vec<Value>>(), err)
    };
    let row = |name: &str, price: f64, market: Option<f64>, page: u32, change: &str| {
        json!({ "name": name, "price": price, "marketPrice": market,
                "url": format!("{site}/product-{page}.html"), "change": change })
    };

    let (code, rows, err) = run().await;
    assert_eq!(code, Some(0), "{err}");
    let all = [
        row("Lamp", 49.0, Some(54.9), 1, "new"),
        row("Chair", 120.5, Some(112.0), 2, "new"),
        row("Clock", 18.0, None, 3, "new"),
    ];
    assert_eq!(rows, all);
    {
        let (asked, at_once) = &*asked.lock().unwrap();
        for page in ["/product-", "/market-"] {
            let pages = asked.iter().filter(|path| path.starts_with(page));
            assert_eq!(pages.count(), 3, "{asked:?}");
        }
        assert!(*at_once > 1, "{asked:?}");
    }
    let (code, rows, err) = run().await;
    assert_eq!((code, rows), (Some(0), vec![]), "{err}");

    // A price in each of the shops.
    change("pages/product-1.html", "49.00", "45.00");
    change("pages/market-1.html", "112,00", "99,00");
    let (code, rows, err) = run().await;
    let changed = [
        row("Lamp", 45.0, Some(54.9), 1, "changed"),
        row("Chair", 120.5, Some(99.0), 2, "changed"),
    ];
    assert_eq!((code, rows), (Some(0), changed.to_vec()), "{err}");

    // One shop changes its page, so a selector of a bot finds nothing.
    change("pages/market-2.html", "Preis", "Unser Preis");
    let settings = "\"settings\": { \"timeout\": 1000 }, \"steps\"";
    change("shops/offer.json", "\"steps\"", settings);
    let (code, rows, _) = run().await;
    assert_eq!((code, rows), (Some(1), vec![]));
    // The trace says which stage, row, bot and step it was,
    let (_, said, _) = start(vec!["trace", "--failed"]).await;
    let has = |said: &str, parts: &[&str]| {
        for part in parts {
            assert!(said.contains(part), "no {part:?} in {said}");
        }
    };
    has(
        &said,
        &[
            "offer (bot offer.json)",
            "row 1",
            "facts",
            "td:text_is('Preis')",
        ],
    );
    // and names the run of the bot, which has the page as it was.
    let word =
        |word: &&str| word.starts_with("20") && folder.join(".rado/runs").join(word).is_dir();
    let words = said
        .lines()
        .skip(1)
        .flat_map(|line| line.split([' ', '/', '"', ':', ',']));
    let bot = words.filter(|w| word(w)).last().expect(&said).to_owned();
    let (_, said, _) = start(vec!["trace", &bot, "--failed"]).await;
    has(
        &said,
        &["facts (extract) #2", ":text_is('Preis') matched 0"],
    );
    let (_, said, _) = start(vec!["trace", &bot, "--event", "2"]).await;
    let page = said
        .lines()
        .find(|line| line.ends_with(".html"))
        .expect(&said);
    let page = std::fs::read_to_string(folder.join(page.trim())).unwrap();
    has(&page, &["Unser Preis", "54,90"]);

    // Mended, it goes on from what it knew before.
    let both = "[\"td:text_is('Preis'):next\", \"td:text_is('Unser Preis'):next\"]";
    change("shops/offer.json", "\"td:text_is('Preis'):next\"", both);
    let (code, rows, err) = run().await;
    assert_eq!((code, rows), (Some(0), vec![]), "{err}");
    std::fs::remove_dir_all(&folder).unwrap();
}
