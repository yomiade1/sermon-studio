//! Word documents, and the content model they share with the PDF.
//!
//! A port of 1.1.1 `core/document_export.py`: [`DocumentOptions`] (form,
//! timestamps, page size, text size), [`document_content`] (the one model
//! behind the preview, the Word file and the PDF), [`preview_text`], and
//! [`docx_bytes`], which writes the same six OOXML parts as 1.1.1, byte for byte.
//!
//! The model lives here rather than in its own module because this package
//! owns only `docx.rs` and `pdf.rs`; [`crate::pdf`] uses it from here.
//!
//! Text is never changed in the model. When a document is written, characters
//! that XML 1.0 cannot hold are left out (vertical tab and form feed become a
//! space) instead of failing the export, as 1.1.1 did; see [`clean_text`].

use std::io::{Cursor, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use ss_core::SermonMetadata;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// Why a document could not be made.
#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    /// A setting outside the supported choices.
    #[error("Unsupported document settings")]
    UnsupportedSettings,
    /// Timestamps were asked for with the easy-to-read text.
    #[error("Document timestamps require recognized or corrected Verbatim text")]
    TimestampsNeedWordForWord,
    /// A cue's times are not finite or lie outside the sermon section.
    #[error("Document cue timing lies outside this sermon")]
    CueOutsideSection,
    /// A cue time could not be written as a timestamp.
    #[error("Document cue time could not be written: {0}")]
    Time(#[from] ss_core::time::TimeError),
    /// The Word container could not be written.
    #[error("Could not write the Word document: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// A file could not be written.
    #[error("Could not write the document: {0}")]
    Io(#[from] std::io::Error),
    /// The PDF could not be made.
    #[error("Could not make the PDF: {0}")]
    Pdf(String),
    /// The person cancelled.
    #[error("Cancelled")]
    Cancelled,
}

/// Which text the document holds. The labels are the 1.1.1 ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentForm {
    /// The easy-to-read text (`transcript.txt`).
    #[default]
    Readable,
    /// Word for word, with corrections (`verbatim.txt`).
    Verbatim,
    /// Word for word, as first recognised (`recognized.txt`).
    Recognized,
}

impl DocumentForm {
    /// The name shown in the document's "Transcript" line.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Readable => "Easy to read",
            Self::Verbatim => "Word for word, with corrections",
            Self::Recognized => "Word for word, as heard",
        }
    }

    /// The package text file this form's paragraphs come from.
    #[must_use]
    pub fn payload_name(self) -> &'static str {
        match self {
            Self::Readable => "transcript.txt",
            Self::Verbatim => "verbatim.txt",
            Self::Recognized => "recognized.txt",
        }
    }
}

/// Paper size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PageSize {
    /// US Letter, 8.5 by 11 inches.
    #[default]
    Letter,
    /// ISO A4.
    A4,
}

impl PageSize {
    /// Width and height in twentieths of a point, as Word stores them.
    #[must_use]
    pub fn twips(self) -> (u32, u32) {
        match self {
            Self::Letter => (12240, 15840),
            Self::A4 => (11906, 16838),
        }
    }

    /// Width and height in points, as Qt's page sizes give them.
    #[must_use]
    pub fn points(self) -> (f32, f32) {
        match self {
            Self::Letter => (612.0, 792.0),
            Self::A4 => (595.0, 842.0),
        }
    }
}

/// Document settings: the `documents` object of a preset (1.1.1 names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DocumentOptions {
    /// Which text.
    pub form: DocumentForm,
    /// Start each line with its time; word-for-word forms only.
    pub timestamps: bool,
    /// Paper size.
    pub page_size: PageSize,
    /// Body text size in points: 11, 12 or 14.
    pub font_size: u8,
}

impl Default for DocumentOptions {
    fn default() -> Self {
        Self {
            form: DocumentForm::Readable,
            timestamps: false,
            page_size: PageSize::Letter,
            font_size: 11,
        }
    }
}

impl DocumentOptions {
    /// The text sizes offered.
    pub const FONT_SIZES: [u8; 3] = [11, 12, 14];

    /// 1.1.1 `validate_document_options` for settings that already parsed.
    ///
    /// # Errors
    ///
    /// [`DocumentError::UnsupportedSettings`] for a text size not offered;
    /// [`DocumentError::TimestampsNeedWordForWord`] for timestamps on the
    /// easy-to-read text.
    pub fn validate(&self) -> Result<(), DocumentError> {
        if !Self::FONT_SIZES.contains(&self.font_size) {
            return Err(DocumentError::UnsupportedSettings);
        }
        if self.timestamps && self.form == DocumentForm::Readable {
            return Err(DocumentError::TimestampsNeedWordForWord);
        }
        Ok(())
    }
}

/// The shared model behind the preview, the Word file and the PDF.
///
/// Serialises to the same JSON as 1.1.1 `document_content`
/// (`fixtures/golden/*/packages/documents-*/document_content.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentContent {
    /// The sermon title, or the section name when there is no title.
    pub title: String,
    /// Label and value lines under the title.
    pub metadata: Vec<(String, String)>,
    /// The body, one entry per paragraph; empty entries are blank lines.
    pub paragraphs: Vec<String>,
    /// Attribution lines, shown under an "Attribution" heading.
    pub rights: Vec<(String, String)>,
    /// The settings the document was made with.
    pub settings: DocumentOptions,
}

/// One timed line of the section, times relative to the section start.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedText {
    /// Start, in seconds.
    pub start: f64,
    /// End, in seconds.
    pub end: f64,
    /// The words, exactly as stored.
    pub text: String,
}

/// Attribution text from the publish options (`rights` in a preset).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rights {
    /// Sermon attribution.
    pub sermon: String,
    /// Music attribution.
    pub music: String,
    /// Bible translation attribution.
    pub bible_translation: String,
}

/// What [`document_content`] reads: a frozen snapshot of one section.
#[derive(Debug, Clone, Copy)]
pub struct DocumentSource<'a> {
    /// The recording's details.
    pub metadata: &'a SermonMetadata,
    /// The section (cut) name.
    pub section: &'a str,
    /// Section length in seconds (`cut.end - cut.start`).
    pub section_seconds: f64,
    /// The package text for the chosen form (`transcript.txt`,
    /// `verbatim.txt` or `recognized.txt`); used without timestamps.
    pub payload: &'a str,
    /// The timed lines for the chosen form: the words as first recognised
    /// for [`DocumentForm::Recognized`], the corrected lines for
    /// [`DocumentForm::Verbatim`]. Used with timestamps.
    pub cues: &'a [TimedText],
    /// `source_provenance` from the transcript state, if recorded.
    pub source_provenance: Option<&'a str>,
    /// Attribution text.
    pub rights: &'a Rights,
}

/// Shown when a 1.1.1 project recorded no provenance for its source words.
pub const LEGACY_PROVENANCE: &str = "Legacy source; original recognition may be unavailable";

/// 1.1.1 `document_content`: builds the model from a frozen snapshot.
///
/// # Errors
///
/// Invalid settings (see [`DocumentOptions::validate`]), or, with
/// timestamps, a cue whose times are not finite or not inside
/// `0 <= start < end <= section_seconds`.
pub fn document_content(
    source: &DocumentSource<'_>,
    settings: DocumentOptions,
) -> Result<DocumentContent, DocumentError> {
    settings.validate()?;
    let form = settings.form;
    let paragraphs = if settings.timestamps {
        let outside = |cue: &TimedText| {
            !(cue.start.is_finite() && cue.end.is_finite())
                || !(0.0 <= cue.start && cue.start < cue.end && cue.end <= source.section_seconds)
        };
        if source.cues.iter().any(outside) {
            return Err(DocumentError::CueOutsideSection);
        }
        source
            .cues
            .iter()
            .map(|cue| {
                let stamp = ss_core::time::legacy::srt_timestamp(cue.start)?.replace(',', ".");
                Ok(format!("[{stamp}] {}", cue.text))
            })
            .collect::<Result<Vec<_>, DocumentError>>()?
    } else {
        python_splitlines(source.payload)
    };
    let meta = source.metadata;
    let mut metadata: Vec<(String, String)> = [
        ("Church", meta.church.as_str()),
        ("Preacher", meta.preacher.as_str()),
        ("Service date", meta.service_date.as_str()),
        ("Section", source.section),
        ("Transcript", form.label()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(label, value)| (label.to_owned(), value.to_owned()))
    .collect();
    if form == DocumentForm::Recognized {
        let provenance = source.source_provenance.unwrap_or(LEGACY_PROVENANCE);
        metadata.push(("Source provenance".to_owned(), provenance.to_owned()));
    }
    if settings.timestamps {
        metadata.push((
            "Timestamps".to_owned(),
            "Relative to the start of this sermon section".to_owned(),
        ));
    }
    let rights = [
        ("Sermon attribution", source.rights.sermon.as_str()),
        ("Music attribution", source.rights.music.as_str()),
        (
            "Bible translation attribution",
            source.rights.bible_translation.as_str(),
        ),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(label, value)| (label.to_owned(), value.to_owned()))
    .collect();
    let title = if meta.title.is_empty() {
        source.section
    } else {
        meta.title.as_str()
    };
    Ok(DocumentContent {
        title: title.to_owned(),
        metadata,
        paragraphs,
        rights,
        settings,
    })
}

/// Python's `str.splitlines()`: splits on every line boundary Python knows,
/// with no empty entry after a final boundary.
fn python_splitlines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}'
            | '\u{2029}' => lines.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// 1.1.1 `preview_text`: the plain-text preview of a document.
#[must_use]
pub fn preview_text(content: &DocumentContent) -> String {
    let mut lines: Vec<String> = vec![content.title.clone()];
    lines.extend(content.metadata.iter().map(|(k, v)| format!("{k}: {v}")));
    lines.push(String::new());
    lines.extend(content.paragraphs.iter().cloned());
    lines.push(String::new());
    lines.extend(content.rights.iter().map(|(k, v)| format!("{k}: {v}")));
    lines.join("\n")
}

/// Text as it may be written into a document: characters XML 1.0 cannot hold
/// (C0 controls other than tab, line feed and carriage return; U+FFFE; U+FFFF)
/// are left out, except vertical tab and form feed, which become a space.
///
/// 1.1.1 refused to write such a document; the rebuild writes it without them.
#[must_use]
pub fn clean_text(value: &str) -> std::borrow::Cow<'_, str> {
    let allowed = |c: char| {
        matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}')
    };
    if value.chars().all(allowed) {
        return std::borrow::Cow::Borrowed(value);
    }
    let cleaned: String = value
        .chars()
        .filter_map(|c| match c {
            '\x0b' | '\x0c' => Some(' '),
            c if allowed(c) => Some(c),
            _ => None,
        })
        .collect();
    tracing::debug!("left out characters a document cannot hold");
    std::borrow::Cow::Owned(cleaned)
}

/// XML character data: cleaned, then `&`, `<` and `>` escaped (as Python's
/// `xml.sax.saxutils.escape`).
fn xml_text(value: &str) -> String {
    let cleaned = clean_text(value);
    let mut out = String::with_capacity(cleaned.len());
    for c in cleaned.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XML_DECLARATION: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn paragraph(out: &mut String, text: &str, style: &str) {
    out.push_str(r#"<w:p><w:pPr><w:pStyle w:val=""#);
    out.push_str(style);
    out.push_str(r#""/></w:pPr>"#);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<w:r><w:br/></w:r>");
        }
        out.push_str(r#"<w:r><w:t xml:space="preserve">"#);
        out.push_str(&xml_text(line));
        out.push_str("</w:t></w:r>");
    }
    out.push_str("</w:p>");
}

/// The six OOXML parts, in 1.1.1 order, each without its XML declaration.
#[must_use]
pub fn docx_parts(content: &DocumentContent) -> Vec<(&'static str, String)> {
    let settings = content.settings;
    let (width, height) = settings.page_size.twips();
    let mut body = String::new();
    paragraph(&mut body, &content.title, "Title");
    for (k, v) in &content.metadata {
        paragraph(&mut body, &format!("{k}: {v}"), "Metadata");
    }
    paragraph(&mut body, "", "Normal");
    for p in &content.paragraphs {
        paragraph(&mut body, p, "Normal");
    }
    if !content.rights.is_empty() {
        paragraph(&mut body, "Attribution", "Heading1");
        for (k, v) in &content.rights {
            paragraph(&mut body, &format!("{k}: {v}"), "Normal");
        }
    }
    body.push_str(&format!(
        r#"<w:sectPr><w:footerReference w:type="default" r:id="footer"/><w:pgSz w:w="{width}" w:h="{height}"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720"/></w:sectPr>"#
    ));
    let size = u32::from(settings.font_size) * 2;
    let styles = format!(
        r#"<w:styles xmlns:w="{W}">
      <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Segoe UI" w:hAnsi="Segoe UI" w:eastAsia="Segoe UI" w:cs="Segoe UI"/><w:color w:val="000000"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr></w:rPrDefault></w:docDefaults>
      <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/><w:widowControl/></w:pPr></w:style>
      <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:after="240"/></w:pPr><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style>
      <w:style w:type="paragraph" w:styleId="Metadata"><w:name w:val="Metadata"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="60"/></w:pPr></w:style>
      <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="Heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>
    </w:styles>"#
    );
    vec![
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>"#.to_owned(),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="document" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#
            ),
        ),
        (
            "word/_rels/document.xml.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="styles" Type="{R}/styles" Target="styles.xml"/><Relationship Id="footer" Type="{R}/footer" Target="footer1.xml"/></Relationships>"#
            ),
        ),
        (
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}</w:body></w:document>"#),
        ),
        ("word/styles.xml", styles),
        (
            "word/footer1.xml",
            format!(
                r#"<w:ftr xmlns:w="{W}"><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">Page </w:t></w:r><w:fldSimple w:instr="PAGE"><w:r><w:rPr><w:sz w:val="18"/></w:rPr><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"#
            ),
        ),
    ]
}

/// The Word document as bytes: the parts of [`docx_parts`], each with its XML
/// declaration, deflated in a zip container.
///
/// Every entry carries the fixed date 1980-01-01, so the same content always
/// gives the same bytes (1.1.1 stamped the time of writing).
///
/// # Errors
///
/// [`DocumentError::Zip`] if the container cannot be written.
pub fn docx_bytes(content: &DocumentContent) -> Result<Vec<u8>, DocumentError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in docx_parts(content) {
        zip.start_file(name, options)?;
        zip.write_all(XML_DECLARATION.as_bytes())?;
        zip.write_all(xml.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

/// 1.1.1 `write_docx`: writes the Word document to `path`.
///
/// The caller writes into a staging folder (see the package writer); this
/// never touches any other file.
///
/// # Errors
///
/// As [`docx_bytes`], or [`DocumentError::Io`] if the file cannot be written.
pub fn write_docx(path: &Path, content: &DocumentContent) -> Result<(), DocumentError> {
    let bytes = docx_bytes(content)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(paragraphs: &[&str]) -> DocumentContent {
        DocumentContent {
            title: "Title".into(),
            metadata: vec![("Section".into(), "Sermon".into())],
            paragraphs: paragraphs.iter().map(|p| (*p).to_owned()).collect(),
            rights: vec![],
            settings: DocumentOptions::default(),
        }
    }

    #[test]
    fn splitlines_matches_python() {
        assert_eq!(python_splitlines("a\nb\r\nc\rd\n"), ["a", "b", "c", "d"]);
        assert_eq!(python_splitlines("a\n\nb"), ["a", "", "b"]);
        assert_eq!(python_splitlines("a\u{2029}b\x0cc"), ["a", "b", "c"]);
        assert!(python_splitlines("").is_empty());
        assert_eq!(python_splitlines("\n"), [""]);
    }

    #[test]
    fn options_are_validated() {
        assert!(DocumentOptions::default().validate().is_ok());
        let mut o = DocumentOptions {
            font_size: 13,
            ..DocumentOptions::default()
        };
        assert!(matches!(
            o.validate(),
            Err(DocumentError::UnsupportedSettings)
        ));
        o.font_size = 14;
        o.timestamps = true;
        assert!(matches!(
            o.validate(),
            Err(DocumentError::TimestampsNeedWordForWord)
        ));
        o.form = DocumentForm::Verbatim;
        assert!(o.validate().is_ok());
        let parsed: DocumentOptions =
            serde_json::from_str(r#"{"form":"recognized","page_size":"A4"}"#).unwrap();
        assert_eq!(parsed.form, DocumentForm::Recognized);
        assert_eq!(parsed.page_size, PageSize::A4);
        assert_eq!(parsed.font_size, 11);
        assert!(serde_json::from_str::<DocumentOptions>(r#"{"page_size":"Legal"}"#).is_err());
        assert!(serde_json::from_str::<DocumentOptions>(r#"{"font_size":true}"#).is_err());
    }

    #[test]
    fn text_is_escaped_and_control_characters_are_left_out() {
        let parts = docx_parts(&content(&["a < b & c > d", "bell\u{7}\x0bnul\0\u{FFFF}"]));
        let document = &parts[3].1;
        assert!(document.contains("a &lt; b &amp; c &gt; d"));
        assert!(document.contains(">bell nul</w:t>"));
        assert!(!document.contains('\u{7}'));
    }

    #[test]
    fn line_breaks_inside_a_paragraph_become_breaks() {
        let parts = docx_parts(&content(&["one\ntwo"]));
        assert!(parts[3].1.contains(
            r#"<w:r><w:t xml:space="preserve">one</w:t></w:r><w:r><w:br/></w:r><w:r><w:t xml:space="preserve">two</w:t></w:r>"#
        ));
    }

    #[test]
    fn same_content_gives_same_bytes() {
        let c = content(&["Words."]);
        assert_eq!(docx_bytes(&c).unwrap(), docx_bytes(&c).unwrap());
    }

    #[test]
    fn content_follows_the_legacy_rules() {
        let metadata = SermonMetadata {
            title: String::new(),
            church: "Example Chapel".into(),
            ..SermonMetadata::default()
        };
        let cues = [
            TimedText {
                start: 0.5,
                end: 2.0,
                text: " Heard words.".into(),
            },
            TimedText {
                start: 2.0,
                end: 4.0,
                text: "More.".into(),
            },
        ];
        let rights = Rights {
            music: "Song used with permission.".into(),
            ..Rights::default()
        };
        let source = DocumentSource {
            metadata: &metadata,
            section: "Sermon",
            section_seconds: 4.0,
            payload: "Unused.",
            cues: &cues,
            source_provenance: None,
            rights: &rights,
        };
        let settings = DocumentOptions {
            form: DocumentForm::Recognized,
            timestamps: true,
            ..DocumentOptions::default()
        };
        let c = document_content(&source, settings).unwrap();
        assert_eq!(c.title, "Sermon");
        assert_eq!(
            c.paragraphs,
            ["[00:00:00.500]  Heard words.", "[00:00:02.000] More."]
        );
        assert_eq!(c.metadata[0], ("Church".into(), "Example Chapel".into()));
        assert_eq!(c.metadata[3].1, LEGACY_PROVENANCE);
        assert_eq!(
            c.rights,
            [(
                "Music attribution".into(),
                "Song used with permission.".into()
            )]
        );
        let late = [TimedText {
            start: 3.0,
            end: 4.5,
            text: "Late.".into(),
        }];
        let bad = DocumentSource {
            cues: &late,
            ..source
        };
        assert!(matches!(
            document_content(&bad, settings),
            Err(DocumentError::CueOutsideSection)
        ));
        let readable = document_content(&source, DocumentOptions::default()).unwrap();
        assert_eq!(readable.paragraphs, ["Unused."]);
    }
}
