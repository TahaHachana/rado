//! The documentation (section 13 of the spec).

use std::path::{Path, PathBuf};

const SITE: &str = "https://tahahachana.github.io/rado/";
const REPOSITORY: &str = "https://github.com/TahaHachana/rado/";
const GUIDE: &str = "docs/guide/src";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The folders of the guide.
const PARTS: [&str; 3] = [GUIDE, "docs/guide/src/steps", "docs/guide/src/commands"];

/// The Markdown files in a folder, but not in those inside it.
fn pages(folder: &str) -> Vec<String> {
    let files = std::fs::read_dir(root().join(folder)).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let names = names.filter(|name| name.ends_with(".md"));
    names.map(|name| format!("{folder}/{name}")).collect()
}

/// The lines that are not in blocks of code.
fn prose(text: &str) -> impl Iterator<Item = &str> {
    let mut is_code = false;
    text.lines().filter(move |line| {
        let is_fence = line.trim_start().starts_with("```");
        is_code ^= is_fence;
        !is_code && !is_fence
    })
}

/// What a page links to, and its pictures.
fn links(text: &str) -> Vec<&str> {
    let after = prose(text).flat_map(|line| line.split("](").skip(1));
    after
        .filter_map(|rest| Some(rest.split_once(')')?.0))
        .collect()
}

/// The anchor of a heading, as GitHub and mdBook make it.
fn anchor(heading: &str) -> String {
    let heading = heading.trim_start_matches('#').trim().to_lowercase();
    let kept = heading.chars().filter_map(|c| match c {
        ' ' => Some('-'),
        c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
        _ => None,
    });
    kept.collect()
}

/// Why a link in `page` leads nowhere, or nothing. Other websites are not asked.
fn fault(page: &str, link: &str) -> Option<String> {
    let (target, part) = link.split_once('#').unwrap_or((link, ""));
    let folder = Path::new(page).parent().unwrap();
    let file = if let Some(rest) = target.strip_prefix(SITE) {
        let name = if rest.is_empty() { "index.html" } else { rest };
        Path::new(GUIDE).join(name).with_extension("md")
    } else if let Some(rest) = target.strip_prefix(REPOSITORY) {
        let path = rest
            .strip_prefix("blob/main/")
            .or(rest.strip_prefix("raw/main/"))
            .or(rest.strip_prefix("tree/main/"));
        PathBuf::from(path?)
    } else if target.contains("://") {
        return None;
    } else if target.is_empty() {
        PathBuf::from(page)
    } else {
        folder.join(target)
    };
    let is_in_guide = page.starts_with(GUIDE) && !target.contains("://");
    // How many folders of the guide the link is in, part by part.
    let mut depth =
        folder.components().count() as isize - Path::new(GUIDE).components().count() as isize;
    let leaves = target.split('/').any(|part| {
        depth += if part == ".." { -1 } else { 1 };
        depth < 0
    });
    if is_in_guide && leaves {
        return Some(format!("{page}: {link} is not in the site"));
    }
    let path = root().join(&file);
    if !path.exists() {
        return Some(format!("{page}: {link} is not there"));
    }
    if part.is_empty() || path.extension().is_none_or(|end| end != "md") {
        return None;
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let has_part = prose(&text).any(|line| line.starts_with('#') && anchor(line) == part);
    (!has_part).then(|| format!("{page}: {link} has no such heading"))
}

#[test]
fn doc_1_links_and_pictures_lead_somewhere() {
    let mut files = vec!["README.md".to_owned()];
    for folder in ["docs", "examples"].iter().chain(&PARTS) {
        files.extend(pages(folder));
    }
    let mut count = 0;
    let mut faults = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(root().join(file)).unwrap();
        // The pictures of the readme are HTML, so that it has one for each look.
        let html = ["src=\"", "srcset=\""].map(|start| text.split(start).skip(1));
        let html = html
            .into_iter()
            .flatten()
            .filter_map(|rest| rest.split('"').next());
        for link in links(&text).into_iter().chain(html) {
            // A page of the guide that is still to be written.
            if link.is_empty() && file.ends_with("SUMMARY.md") {
                continue;
            }
            count += 1;
            faults.extend(fault(file, link));
        }
    }
    assert!(count > 20, "{count}");
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn doc_1_a_link_that_leads_nowhere_is_found() {
    let text = "[a](gone.md) ![b](gone.png)\n```\n[c](code.md)\n```\n[d](editor.md#the-list)";
    assert_eq!(links(text), ["gone.md", "gone.png", "editor.md#the-list"]);
    let page = "docs/guide/src/index.md";
    let is_wrong = |link: &str| fault(page, link).is_some();
    for link in [
        "gone.md",
        "gone.png",
        "editor.md#gone",
        "#gone",
        // It is there, but not in the site.
        "../../spec.md",
        "https://tahahachana.github.io/rado/gone.html",
        "https://github.com/TahaHachana/rado/blob/main/gone.md",
    ] {
        assert!(is_wrong(link), "{link}");
    }
    let step = "docs/guide/src/steps/each.md";
    assert!(fault(step, "../steps.md#keys-of-every-step").is_none());
    assert!(fault(step, "../../book.toml").is_some());
    for link in [
        "editor.md",
        "editor.md#the-list",
        "#installing",
        "https://tahahachana.github.io/rado/",
        "https://tahahachana.github.io/rado/editor.html#the-list",
        "https://github.com/TahaHachana/rado/blob/main/docs/spec.md",
        "https://github.com/TahaHachana/rado",
        "https://example.com/gone",
    ] {
        assert!(!is_wrong(link), "{link}");
    }
}

/// A page that is not in the summary is not in the site.
#[test]
fn doc_1_every_page_is_in_the_summary() {
    let summary = std::fs::read_to_string(root().join(GUIDE).join("SUMMARY.md")).unwrap();
    for page in PARTS.into_iter().flat_map(pages) {
        let name = &page[GUIDE.len() + 1..];
        let is_named = links(&summary).contains(&name);
        assert!(is_named || name == "SUMMARY.md", "{name}");
    }
}

#[test]
fn doc_6_rado_is_described_the_same_everywhere() {
    let line = "A web scraping tool for humans and AI agents";
    for file in [
        "README.md",
        "docs/guide/src/index.md",
        "docs/guide/book.toml",
        "crates/rado/Cargo.toml",
        "crates/rado/src/main.rs",
    ] {
        let text = std::fs::read_to_string(root().join(file)).unwrap();
        assert!(text.contains(line), "{file}");
    }
    let readme = std::fs::read_to_string(root().join("README.md")).unwrap();
    assert!(readme.split_whitespace().count() < 250, "it stays short");
}

/// Each picture is there in both looks, with the same text for people who cannot see it.
#[test]
fn doc_5_pictures_come_in_both_looks_with_a_text() {
    let mut used = Vec::new();
    for page in pages(GUIDE) {
        let text = std::fs::read_to_string(root().join(&page)).unwrap();
        let pictures = prose(&text).filter_map(|line| line.trim().strip_prefix("!["));
        let pictures: Vec<_> = pictures
            .map(|line| line.strip_suffix(')').unwrap().split_once("](").unwrap())
            .collect();
        for pair in pictures.chunks(2) {
            let [(text, light), (same, dark)] = pair else {
                panic!("{page}: {pair:?} has no other look");
            };
            assert!(text.len() > 30 && text == same, "{page}: {light}");
            assert_eq!(light.replace("-light.", "-dark."), *dark, "{page}");
            used.extend([light, dark].map(|file| file.rsplit('/').next().unwrap().to_owned()));
        }
    }
    let files = std::fs::read_dir(root().join(GUIDE).join("pictures")).unwrap();
    for file in files {
        let name = file.unwrap().file_name().into_string().unwrap();
        assert!(used.contains(&name), "{name} is not used");
    }
    assert!(used.len() >= 12, "{used:?}");
}
