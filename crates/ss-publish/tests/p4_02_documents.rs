//! P4-02 Word and PDF: the rebuild against the 1.1.1 golden files.
//!
//! For every golden package with documents:
//! - the content model round-trips `document_content.json` and gives
//!   `document_preview.txt`;
//! - the Word file holds the same six parts as 1.1.1, byte for byte;
//! - the PDF layout gives the text of `transcript.pdf.txt`, line for line and
//!   page for page, and the page sizes of `transcript.pdf.json`. 1.1.1 also
//!   wrote, hidden by a clip, the last line of a page onto the next page and
//!   the first line of a page onto the one before; the comparison allows
//!   those copies and the rebuild does not write them;
//! - the PDF is tagged (structure tree, `MarkInfo`, title, language, PDF/UA
//!   identifier), and when `pdftotext` (poppler-utils) is installed, the text
//!   it extracts is the layout's text. Without `pdftotext` that one check is
//!   skipped with a note.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use ss_publish::docx::{DocumentContent, docx_bytes, docx_parts, preview_text};
use ss_publish::pdf::{PdfOptions, layout, pdf_bytes};

const FIXTURES: [&str; 5] = [
    "service-a/cut_1/packages/documents-readable",
    "service-a/cut_1/packages/documents-verbatim-timestamps",
    "service-b/cut_1/packages/documents-recognized-timestamps",
    "short-clip/cut_1/packages/documents-readable",
    "speech-clip/cut_1/packages/documents-recognized-timestamps",
];

fn golden(fixture: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden")
        .join(fixture)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn content(fixture: &str) -> DocumentContent {
    serde_json::from_str(&read(&golden(fixture).join("document_content.json"))).unwrap()
}

#[test]
fn content_model_and_preview_match() {
    for fixture in FIXTURES {
        let dir = golden(fixture);
        let expected: serde_json::Value =
            serde_json::from_str(&read(&dir.join("document_content.json"))).unwrap();
        let c = content(fixture);
        c.settings.validate().unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap(), expected, "{fixture}");
        assert_eq!(
            preview_text(&c),
            read(&dir.join("document_preview.txt")),
            "{fixture}"
        );
    }
}

#[test]
fn word_parts_match_byte_for_byte() {
    for fixture in FIXTURES {
        let dir = golden(fixture);
        let c = content(fixture);
        let record: serde_json::Value =
            serde_json::from_str(&read(&dir.join("transcript.docx.json"))).unwrap();
        let names: Vec<&str> = record["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap())
            .collect();
        let parts = docx_parts(&c);
        assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), names);

        // The parts inside the real container, in order.
        let bytes = docx_bytes(&c).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), names.len());
        for (i, name) in names.iter().enumerate() {
            let mut entry = archive.by_index(i).unwrap();
            assert_eq!(entry.name().unwrap(), *name);
            let mut text = String::new();
            std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
            let expected = read(&dir.join("transcript.docx.parts").join(name));
            assert_eq!(text, expected, "{fixture}: {name}");
        }
    }
}

/// Golden pages: each page's lines, without the page number, and the page
/// numbers.
fn golden_pages(fixture: &str) -> (Vec<Vec<String>>, Vec<String>) {
    let text = read(&golden(fixture).join("transcript.pdf.txt"));
    let mut pages = Vec::new();
    let mut footers = Vec::new();
    for page in text.split("\x0c\n") {
        let mut lines: Vec<String> = page
            .strip_suffix('\n')
            .unwrap_or(page)
            .split('\n')
            .map(str::to_owned)
            .collect();
        footers.push(lines.pop().unwrap());
        pages.push(lines);
    }
    (pages, footers)
}

#[test]
fn pdf_text_and_pages_match() {
    for fixture in FIXTURES {
        let c = content(fixture);
        let laid = layout(&c).unwrap();
        let (expected, footers) = golden_pages(fixture);
        let ours: Vec<Vec<String>> = laid
            .pages
            .iter()
            .map(|p| p.lines.iter().map(|l| l.text.clone()).collect())
            .collect();
        assert_eq!(ours.len(), expected.len(), "{fixture}: page count");
        for (n, page) in ours.iter().enumerate() {
            assert_eq!(laid.pages[n].footer, footers[n], "{fixture}");
            // 1.1.1 may also have written the previous page's last line at the
            // top and the next page's first line at the bottom.
            let before = n
                .checked_sub(1)
                .and_then(|p| ours[p].last())
                .into_iter()
                .collect::<Vec<_>>();
            let after = ours
                .get(n + 1)
                .and_then(|p| p.first())
                .into_iter()
                .collect::<Vec<_>>();
            let matches = [0, 1].iter().any(|&a: &usize| {
                [0, 1].iter().any(|&b: &usize| {
                    if a > before.len() || b > after.len() {
                        return false;
                    }
                    let candidate: Vec<&String> = before[..a]
                        .iter()
                        .copied()
                        .chain(page.iter())
                        .chain(after[..b].iter().copied())
                        .collect();
                    candidate.len() == expected[n].len()
                        && candidate.iter().zip(&expected[n]).all(|(x, y)| *x == y)
                })
            });
            assert!(
                matches,
                "{fixture}: page {}\nours: {page:#?}\ngolden: {:#?}",
                n + 1,
                expected[n]
            );
        }
        let sizes: serde_json::Value =
            serde_json::from_str(&read(&golden(fixture).join("transcript.pdf.json"))).unwrap();
        for size in sizes["page_points"].as_array().unwrap() {
            let (w, h) = laid.page_size;
            assert_eq!(size[0].as_f64().unwrap(), f64::from(w));
            assert_eq!(size[1].as_f64().unwrap(), f64::from(h));
        }
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

#[test]
fn pdf_is_tagged_with_title_and_language() {
    for fixture in FIXTURES {
        let c = content(fixture);
        let bytes = pdf_bytes(&c, &PdfOptions::default(), &|| false).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.7"), "{fixture}");
        for needle in [
            "/StructTreeRoot",
            "/MarkInfo",
            "/Marked true",
            "/Lang(en)",
            "/DisplayDocTitle true",
            "/Outlines",
            "pdfuaid:part",
            "/H1",
            "/P",
        ] {
            assert!(contains(&bytes, needle), "{fixture}: no {needle}");
        }
        // The title is in the document information (as a text string).
        assert!(contains(&bytes, "/Title"), "{fixture}");
        // The same content gives the same bytes.
        assert_eq!(
            bytes,
            pdf_bytes(&c, &PdfOptions::default(), &|| false).unwrap()
        );
    }
}

/// `pdftotext` output without empty lines, pages split on form feeds.
fn extracted(pdf: &Path) -> Option<Vec<Vec<String>>> {
    let output = Command::new("pdftotext")
        .arg("-enc")
        .arg("UTF-8")
        .arg(pdf)
        .arg("-")
        .output()
        .ok()?;
    assert!(output.status.success(), "pdftotext failed");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut pages: Vec<Vec<String>> = text
        .split('\x0c')
        .map(|p| {
            p.lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect()
        })
        .collect();
    while pages.last().is_some_and(Vec::is_empty) {
        pages.pop();
    }
    Some(pages)
}

#[test]
fn pdf_reader_extracts_the_layout_text() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in FIXTURES {
        let c = content(fixture);
        let path = dir.path().join("transcript.pdf");
        ss_publish::pdf::write_pdf(&path, &c, &PdfOptions::default(), &|| false).unwrap();
        // For checking by hand in a PDF reader, Word, or a PDF/UA validator.
        if let Some(out) = std::env::var_os("SS_DOCUMENTS_OUT") {
            let name = fixture.replace('/', "_");
            let out = Path::new(&out);
            std::fs::copy(&path, out.join(format!("{name}.pdf"))).unwrap();
            ss_publish::docx::write_docx(&out.join(format!("{name}.docx")), &c).unwrap();
        }
        let Some(pages) = extracted(&path) else {
            eprintln!("pdftotext is not installed; skipping the PDF text extraction check");
            return;
        };
        let laid = layout(&c).unwrap();
        assert_eq!(pages.len(), laid.pages.len(), "{fixture}");
        for (page, ours) in pages.iter().zip(&laid.pages) {
            let mut expected: Vec<String> = ours.lines.iter().map(|l| l.text.clone()).collect();
            expected.push(ours.footer.clone());
            assert_eq!(page, &expected, "{fixture}");
        }
    }
}
