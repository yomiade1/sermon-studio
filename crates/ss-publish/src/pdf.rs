//! Tagged, accessible PDF transcripts.
//!
//! A port of 1.1.1 `write_pdf` (`core/document_export.py`), which laid the
//! document out with Qt's `QTextDocument` and painted it with `QPdfWriter`.
//! [`layout`] reproduces that layout: the same page and text sizes, line
//! breaks and page breaks, measured with the DejaVu Sans fonts bundled in
//! `assets/fonts/` (the font the golden files were captured with, standing in
//! for Segoe UI). [`pdf_bytes`] then writes the pages as a PDF/UA-1 document:
//! every line is tagged inside its heading or paragraph, the page numbers are
//! marked as artifacts, and the document carries a title, a language and an
//! outline.
//!
//! Differences from 1.1.1, each on purpose:
//! - 1.1.1 painted each page through a clip, so the last line of one page and
//!   the first line of the next were often written, hidden, onto both pages,
//!   and copied or read aloud twice. Each line is written once here.
//! - A character DejaVu Sans has no glyph for is drawn as U+FFFD; the line's
//!   real text is kept as its `ActualText`, so copying and screen readers get
//!   the words. Invisible format characters without a glyph are not drawn.
//! - Control characters are left out instead of failing (see
//!   [`crate::docx::clean_text`]).
//! - Mixed right-to-left and left-to-right text on one line is not reordered.
//! - The PDF carries no creation date, so the same content gives the same bytes.

use std::path::Path;

use krilla::configure::{Accessibility, ConfigurationBuilder, Validator};
use krilla::destination::XyzDestination;
use krilla::geom::Point;
use krilla::metadata::Metadata;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::tagging::{
    Artifact, ArtifactType, ContentTag, Node, SpanTag, Tag, TagGroup, TagKind, TagTree,
};
use krilla::text::{Font, GlyphId, KrillaGlyph};
use krilla::{Document, SerializeSettings};
use read_fonts::{FontRef, TableProvider};

use crate::docx::{DocumentContent, DocumentError, clean_text};

const REGULAR: &[u8] = include_bytes!("../assets/fonts/DejaVuSans.ttf");
const BOLD: &[u8] = include_bytes!("../assets/fonts/DejaVuSans-Bold.ttf");

/// The PDF's `Creator`, as 1.1.1 wrote it.
pub const CREATOR: &str = "Offline Sermon Studio";

/// Page margin on every side, in points (1.1.1: one inch).
const MARGIN: f32 = 72.0;
/// Height taken from the page for the margins and the page number (1.1.1).
const RESERVED_HEIGHT: f32 = 168.0;
/// Qt sizes CSS pixels for 96 dots per inch; the PDF has 72.
const CSS_PX: f32 = 0.75;
/// `line-height: 115%` on paragraphs.
const LINE_HEIGHT: f32 = 1.15;
/// Title, heading and page number sizes in points.
const TITLE_SIZE: f32 = 20.0;
const HEADING_SIZE: f32 = 14.0;
const FOOTER_SIZE: f32 = 9.0;

/// Settings for the PDF that are not part of the shared content model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfOptions {
    /// The document language as a BCP 47 tag, read by screen readers.
    pub language: String,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
        }
    }
}

/// What a block is, for its font and its tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// The title (bold, 20 pt; tagged as a level 1 heading).
    Title,
    /// The "Attribution" heading (bold, 14 pt; tagged as a level 2 heading).
    Heading,
    /// A metadata line, a paragraph or an attribution line.
    Paragraph,
}

/// One line placed on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedLine {
    /// Index of the block (heading or paragraph) the line belongs to.
    pub block: usize,
    /// What the block is.
    pub kind: BlockKind,
    /// The line's text, as drawn.
    pub text: String,
    /// The line's text as written, when [`Self::text`] had to replace or
    /// leave out characters the font cannot draw.
    pub actual_text: Option<String>,
    /// Font size in points.
    pub size: f32,
    /// Baseline, in points from the top of the page.
    pub baseline: f32,
}

/// One laid-out page.
#[derive(Debug, Clone, PartialEq)]
pub struct LaidPage {
    /// The lines, in reading order.
    pub lines: Vec<PlacedLine>,
    /// "Page N of M".
    pub footer: String,
}

/// A laid-out document.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// Page width and height in points.
    pub page_size: (f32, f32),
    /// The pages.
    pub pages: Vec<LaidPage>,
    /// Each block's kind and its text, in order (for the tags and outline).
    pub blocks: Vec<(BlockKind, String)>,
}

impl Layout {
    /// The text a reader extracts: each page's lines and then its page
    /// number, one per line, with pages separated by a form feed. This is
    /// the shape of the golden `transcript.pdf.txt` files.
    #[must_use]
    pub fn text(&self) -> String {
        self.pages
            .iter()
            .map(|page| {
                let mut text = String::new();
                for line in &page.lines {
                    text.push_str(line.actual_text.as_deref().unwrap_or(&line.text));
                    text.push('\n');
                }
                text.push_str(&page.footer);
                text.push('\n');
                text
            })
            .collect::<Vec<_>>()
            .join("\x0c\n")
    }
}

fn font_error() -> DocumentError {
    DocumentError::Pdf("the bundled font could not be read".into())
}

/// One shaped glyph.
struct ShapedGlyph {
    id: u32,
    /// The bytes of the text the glyph stands for.
    text_range: std::ops::Range<usize>,
    /// Advance in points, rounded as Qt rounds it.
    advance: f32,
    /// Offsets in ems.
    x_offset: f32,
    y_offset: f32,
}

/// A font for measuring and shaping, with Qt's rounding of its metrics.
struct Measure<'a> {
    font: FontRef<'a>,
    shaper_data: harfrust::ShaperData,
    units: f64,
    ascender: f64,
    descender: f64,
}

impl<'a> Measure<'a> {
    fn new(data: &'a [u8]) -> Result<Self, DocumentError> {
        let font = FontRef::new(data).map_err(|_| font_error())?;
        let head = font.head().map_err(|_| font_error())?;
        let hhea = font.hhea().map_err(|_| font_error())?;
        let shaper_data = harfrust::ShaperData::new(&font);
        Ok(Self {
            units: f64::from(head.units_per_em()),
            ascender: f64::from(hhea.ascender().to_i16()),
            descender: f64::from(hhea.descender().to_i16()),
            shaper_data,
            font,
        })
    }

    /// Ascent and descent in points, rounded to whole pixels as Qt's font
    /// engine does for hinted text at 72 dots per inch.
    fn ascent_descent(&self, size: f32) -> (f32, f32) {
        let scale = f64::from(size) / self.units;
        let ascent = (self.ascender * scale).round();
        let descent = (-self.descender * scale).round();
        // Small whole numbers: exact in f32.
        #[allow(clippy::cast_possible_truncation)]
        (ascent as f32, descent as f32)
    }

    fn has_glyph(&self, c: char) -> bool {
        self.font
            .cmap()
            .ok()
            .and_then(|cmap| cmap.map_codepoint(c))
            .is_some()
    }

    /// Shapes `text`. Each glyph's advance is as Qt measures it: the
    /// font's advance truncated to 1/64 point, plus the kerning rounded to
    /// 1/64 point.
    fn shape(&self, text: &str, size: f32) -> Vec<ShapedGlyph> {
        if text.is_empty() {
            return Vec::new();
        }
        let shaper = self.shaper_data.shaper(&self.font).build();
        let mut buffer = harfrust::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = shaper.shape(buffer, harfrust::ShapeOptions::new());
        let hmtx = self.font.hmtx().ok();
        let scale = f64::from(size) / self.units;
        let infos = shaped.glyph_infos();
        let mut starts: Vec<usize> = infos
            .iter()
            .map(|info| usize::try_from(info.cluster).unwrap_or(0).min(text.len()))
            .collect();
        starts.sort_unstable();
        starts.dedup();
        infos
            .iter()
            .zip(shaped.glyph_positions())
            .map(|(info, pos)| {
                let start = usize::try_from(info.cluster).unwrap_or(0).min(text.len());
                let end = starts
                    .iter()
                    .copied()
                    .find(|&s| s > start)
                    .unwrap_or(text.len());
                let base = hmtx
                    .as_ref()
                    .and_then(|h| h.advance(harfrust::GlyphId::new(info.glyph_id)))
                    .map_or(0.0, f64::from);
                let kern = f64::from(pos.x_advance) - base;
                let advance =
                    (base * scale * 64.0).floor() / 64.0 + (kern * scale * 64.0).round() / 64.0;
                // Advances and offsets are small; f32 holds them closely enough.
                #[allow(clippy::cast_possible_truncation)]
                ShapedGlyph {
                    id: info.glyph_id,
                    text_range: start..end,
                    advance: advance as f32,
                    x_offset: (f64::from(pos.x_offset) / self.units) as f32,
                    y_offset: (f64::from(pos.y_offset) / self.units) as f32,
                }
            })
            .collect()
    }

    /// The width of each byte of `text` (a cluster's width on its first byte).
    fn widths(&self, text: &str, size: f32) -> Vec<f32> {
        let mut widths = vec![0.0f32; text.len() + 1];
        for glyph in self.shape(text, size) {
            widths[glyph.text_range.start] += glyph.advance;
        }
        widths
    }

    /// Glyphs for krilla, advances in ems.
    fn glyphs(&self, text: &str, size: f32) -> Vec<KrillaGlyph> {
        self.shape(text, size)
            .into_iter()
            .map(|g| {
                KrillaGlyph::new(
                    GlyphId::new(g.id),
                    g.advance / size,
                    g.x_offset,
                    g.y_offset,
                    0.0,
                    g.text_range,
                    None,
                )
            })
            .collect()
    }
}

/// Code points that are invisible by default; left out when the font has no
/// glyph for them instead of being drawn as a replacement mark.
fn default_ignorable(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x061C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F
        | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFF8 | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0000..=0xE0FFF)
}

/// One `<br/>`-separated segment as Qt's HTML import gives it: control
/// characters left out, runs of white space collapsed to one space, and no
/// space at either end.
fn html_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    let mut space = false;
    for c in segment.chars() {
        if matches!(c, ' ' | '\t' | '\r' | '\x0c') {
            space = true;
            continue;
        }
        if c.is_control() {
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out
}

/// Text the font can draw, with the way back to the text as written.
struct Drawable {
    /// Missing characters as U+FFFD; missing invisible ones left out.
    text: String,
    /// For each byte offset of `text` that starts a character, and for its
    /// end, the matching byte offset in the written text.
    original_at: Vec<usize>,
    changed: bool,
}

impl Drawable {
    fn new(measure: &Measure<'_>, written: &str) -> Self {
        let mut text = String::with_capacity(written.len());
        let mut original_at = vec![0; written.len() + 4];
        let mut changed = false;
        for (at, c) in written.char_indices() {
            let start = text.len();
            if measure.has_glyph(c) {
                text.push(c);
            } else {
                changed = true;
                if !default_ignorable(c) {
                    text.push('\u{FFFD}');
                }
            }
            if text.len() > start {
                original_at.resize(original_at.len().max(text.len() + 1), 0);
                original_at[start] = at;
            }
        }
        original_at.resize(text.len() + 1, 0);
        original_at[text.len()] = written.len();
        Self {
            text,
            original_at,
            changed,
        }
    }

    /// The written text behind `self.text[start..end]`, when it differs.
    fn actual(&self, written: &str, start: usize, end: usize) -> Option<String> {
        if !self.changed {
            return None;
        }
        let from = if start == 0 {
            0
        } else {
            self.original_at[start]
        };
        let to = self.original_at[end];
        let original = written.get(from..to)?.trim_end_matches(' ');
        (original != self.text[start..end].trim_end_matches(' ')).then(|| original.to_owned())
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x2FFF | 0x3040..=0x30FF | 0x3100..=0x9FFF | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Byte offsets where a new line may start, after Unicode line-breaking
/// rules as far as transcripts need them: after spaces, after a hyphen
/// inside a word (not before a digit), after a slash between letters,
/// around an em dash, and between Chinese, Japanese or Korean characters.
fn break_opportunities(text: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut breaks = Vec::new();
    for k in 1..chars.len() {
        let (at, c) = chars[k];
        let prev = chars[k - 1].1;
        let before_prev = if k >= 2 { Some(chars[k - 2].1) } else { None };
        let allowed = if c == ' ' {
            false
        } else if prev == ' ' {
            true
        } else if matches!(prev, '-' | '\u{2010}' | '\u{2013}') {
            before_prev.is_some_and(char::is_alphabetic) && !c.is_ascii_digit()
        } else if prev == '/' {
            before_prev.is_some_and(char::is_alphabetic) && c.is_alphabetic()
        } else if prev == '\u{2014}' {
            c != '\u{2014}'
        } else if c == '\u{2014}' {
            true
        } else {
            is_cjk(prev) || is_cjk(c)
        };
        if allowed {
            breaks.push(at);
        }
    }
    breaks
}

/// Qt's `WrapAtWordBoundaryOrAnywhere`: greedy filling at break
/// opportunities; a word wider than the line breaks between characters.
/// Spaces at the end of a line do not count towards its width. Returns each
/// line as a byte range of `text`, without its trailing spaces.
fn wrap(text: &str, widths: &[f32], line_width: f32) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut prefix = vec![0.0f32; text.len() + 1];
    for i in 0..text.len() {
        prefix[i + 1] = prefix[i] + widths.get(i).copied().unwrap_or(0.0);
    }
    let trimmed_end =
        |start: usize, end: usize| start + text[start..end].trim_end_matches(' ').len();
    let width = |start: usize, end: usize| prefix[trimmed_end(start, end)] - prefix[start];
    let mut candidates = break_opportunities(text);
    candidates.push(text.len());
    let mut lines = Vec::new();
    let mut start = 0;
    let mut fits: Option<usize> = None;
    let mut index = 0;
    while index < candidates.len() {
        let end = candidates[index];
        if width(start, end) > line_width {
            if let Some(good) = fits.take() {
                lines.push((start, trimmed_end(start, good)));
                start = good;
                continue;
            }
            // One word wider than the line: break it between characters.
            let mut cut = start;
            for (offset, c) in text[start..end].char_indices() {
                let next = start + offset + c.len_utf8();
                if cut > start && width(start, next) > line_width {
                    break;
                }
                cut = next;
            }
            if cut < end {
                lines.push((start, cut));
                start = cut;
                continue;
            }
        }
        fits = Some(end);
        index += 1;
    }
    if start < text.len() {
        lines.push((start, trimmed_end(start, text.len())));
    }
    lines
}

struct Block {
    kind: BlockKind,
    text: String,
}

/// The blocks of 1.1.1's HTML, in order: the title, metadata lines, an
/// empty paragraph (which Qt gives no height), the paragraphs, then the
/// attribution heading and lines.
fn blocks(content: &DocumentContent) -> Vec<Block> {
    let paragraph = |text: String| Block {
        kind: BlockKind::Paragraph,
        text,
    };
    let mut blocks = vec![Block {
        kind: BlockKind::Title,
        text: content.title.clone(),
    }];
    blocks.extend(
        content
            .metadata
            .iter()
            .map(|(k, v)| paragraph(format!("{k}: {v}"))),
    );
    blocks.extend(content.paragraphs.iter().cloned().map(paragraph));
    if !content.rights.is_empty() {
        blocks.push(Block {
            kind: BlockKind::Heading,
            text: "Attribution".to_owned(),
        });
        blocks.extend(
            content
                .rights
                .iter()
                .map(|(k, v)| paragraph(format!("{k}: {v}"))),
        );
    }
    blocks
}

/// Lays the document out as 1.1.1 did.
///
/// # Errors
///
/// [`DocumentError::Pdf`] if a bundled font cannot be read.
pub fn layout(content: &DocumentContent) -> Result<Layout, DocumentError> {
    let regular = Measure::new(REGULAR)?;
    let bold = Measure::new(BOLD)?;
    let (page_width, page_height) = content.settings.page_size.points();
    let line_width = page_width - 2.0 * MARGIN;
    let body_height = page_height - RESERVED_HEIGHT;
    let body_size = f32::from(content.settings.font_size);

    let mut pages: Vec<Vec<PlacedLine>> = vec![Vec::new()];
    let mut laid_blocks = Vec::new();
    let mut y = 0.0f32;
    let mut page = 0usize;
    let mut previous_bottom: Option<f32> = None;
    for block in blocks(content) {
        let (measure, size, top, bottom, advance_factor) = match block.kind {
            BlockKind::Title => (&bold, TITLE_SIZE, 18.0, 16.0, 1.0),
            BlockKind::Heading => (&bold, HEADING_SIZE, 16.0, 12.0, 1.0),
            BlockKind::Paragraph => (&regular, body_size, 0.0, 8.0, LINE_HEIGHT),
        };
        let cleaned = clean_text(&block.text);
        let segments: Vec<String> = cleaned.split('\n').map(html_segment).collect();
        if segments.iter().all(String::is_empty) {
            // Qt gives an empty paragraph no height and no margins.
            continue;
        }
        let mut lines = Vec::new();
        for segment in &segments {
            let draw = Drawable::new(measure, segment);
            let widths = measure.widths(&draw.text, size);
            let wrapped = wrap(&draw.text, &widths, line_width);
            if wrapped.is_empty() {
                // An empty line between two `<br/>`s still takes its height.
                lines.push((String::new(), draw.actual(segment, 0, 0)));
            }
            for (start, end) in wrapped {
                lines.push((
                    draw.text[start..end].to_owned(),
                    draw.actual(segment, start, end),
                ));
            }
        }
        if let Some(previous) = previous_bottom {
            y += previous.max(top) * CSS_PX;
        }
        let (ascent, descent) = measure.ascent_descent(size);
        let natural = ascent + descent;
        let block_index = laid_blocks.len();
        for (text, actual_text) in lines {
            #[allow(clippy::cast_precision_loss)]
            let page_bottom = (page + 1) as f32 * body_height;
            if y + natural > page_bottom {
                page += 1;
                pages.push(Vec::new());
                #[allow(clippy::cast_precision_loss)]
                {
                    y = page as f32 * body_height;
                }
            }
            #[allow(clippy::cast_precision_loss)]
            let top_on_page = MARGIN + y - page as f32 * body_height;
            if let Some(lines_on_page) = pages.last_mut() {
                lines_on_page.push(PlacedLine {
                    block: block_index,
                    kind: block.kind,
                    text,
                    actual_text,
                    size,
                    baseline: top_on_page + ascent,
                });
            }
            y += natural * advance_factor;
        }
        laid_blocks.push((block.kind, cleaned.into_owned()));
        previous_bottom = Some(bottom);
    }
    let count = pages.len();
    Ok(Layout {
        page_size: (page_width, page_height),
        pages: pages
            .into_iter()
            .enumerate()
            .map(|(i, lines)| LaidPage {
                lines,
                footer: format!("Page {} of {count}", i + 1),
            })
            .collect(),
        blocks: laid_blocks,
    })
}

fn font(data: &'static [u8]) -> Result<Font, DocumentError> {
    Font::new(data.into(), 0).ok_or_else(font_error)
}

/// The document as a tagged PDF/UA-1 file.
///
/// `cancelled` is checked before each page; when it returns `true` the work
/// stops with [`DocumentError::Cancelled`].
///
/// # Errors
///
/// [`DocumentError::Cancelled`], or [`DocumentError::Pdf`] if the PDF cannot
/// be made or fails its PDF/UA-1 checks.
pub fn pdf_bytes(
    content: &DocumentContent,
    options: &PdfOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>, DocumentError> {
    let laid = layout(content)?;
    let regular = font(REGULAR)?;
    let bold = font(BOLD)?;
    let regular_measure = Measure::new(REGULAR)?;
    let bold_measure = Measure::new(BOLD)?;
    let configuration = ConfigurationBuilder::new()
        .set_validator(Validator::Ua(Accessibility::UA1))
        .finish()
        .map_err(|e| DocumentError::Pdf(format!("{e:?}")))?;
    let settings = SerializeSettings {
        configuration,
        enable_tagging: true,
        ..SerializeSettings::default()
    };
    let mut document = Document::new_with(settings);
    let (page_width, page_height) = laid.page_size;
    let title = if content.title.trim().is_empty() {
        "Transcript".to_owned()
    } else {
        clean_text(&content.title).into_owned()
    };

    // One tag group per block; lines are added to their block as drawn.
    let mut groups: Vec<TagGroup> = laid
        .blocks
        .iter()
        .map(|(kind, text)| {
            let tag: TagKind = match kind {
                BlockKind::Title => Tag::Hn(one(), Some(title.clone())).into(),
                BlockKind::Heading => Tag::Hn(two(), Some(text.clone())).into(),
                BlockKind::Paragraph => Tag::P.into(),
            };
            TagGroup::new(tag)
        })
        .collect();
    let mut outline = Outline::new();
    let mut outlined = vec![false; laid.blocks.len()];

    for (page_index, page) in laid.pages.iter().enumerate() {
        if cancelled() {
            return Err(DocumentError::Cancelled);
        }
        let page_settings = PageSettings::from_wh(page_width, page_height)
            .ok_or_else(|| DocumentError::Pdf("invalid page size".into()))?;
        let mut pdf_page = document.start_page_with(page_settings);
        let mut surface = pdf_page.surface();
        for line in &page.lines {
            let (face, measure) = if line.kind == BlockKind::Paragraph {
                (regular.clone(), &regular_measure)
            } else {
                (bold.clone(), &bold_measure)
            };
            let span = SpanTag::empty().with_actual_text(line.actual_text.as_deref());
            let id = surface.start_tagged(ContentTag::Span(span));
            surface.draw_glyphs(
                Point::from_xy(MARGIN, line.baseline),
                &measure.glyphs(&line.text, line.size),
                face,
                &line.text,
                line.size,
                false,
            );
            surface.end_tagged();
            if let Some(group) = groups.get_mut(line.block) {
                group.push(id);
            }
            if line.kind != BlockKind::Paragraph
                && let Some(done) = outlined.get_mut(line.block)
                && !*done
            {
                *done = true;
                let text = laid.blocks.get(line.block).map_or("", |b| b.1.as_str());
                let label = if line.kind == BlockKind::Title {
                    title.clone()
                } else {
                    text.to_owned()
                };
                outline.push_child(OutlineNode::new(
                    label,
                    XyzDestination::new(page_index, Point::from_xy(0.0, line.baseline - line.size)),
                ));
            }
        }
        // The page number, centred in a band 54 points above the bottom edge.
        let footer_glyphs = regular_measure.glyphs(&page.footer, FOOTER_SIZE);
        let footer_width: f32 = footer_glyphs
            .iter()
            .map(|g| g.x_advance * FOOTER_SIZE)
            .sum();
        let (ascent, descent) = regular_measure.ascent_descent(FOOTER_SIZE);
        let x = MARGIN + (page_width - 2.0 * MARGIN - footer_width) / 2.0;
        let baseline = page_height - 54.0 + (18.0 - (ascent + descent)) / 2.0 + ascent;
        surface.start_tagged(ContentTag::Artifact(Artifact::with_kind(
            ArtifactType::PageNumber,
        )));
        surface.draw_glyphs(
            Point::from_xy(x, baseline),
            &footer_glyphs,
            regular.clone(),
            &page.footer,
            FOOTER_SIZE,
            false,
        );
        surface.end_tagged();
        surface.finish();
        pdf_page.finish();
    }

    let mut tree = TagTree::new().with_lang(Some(options.language.clone()));
    for group in groups {
        if !group.children.is_empty() {
            tree.push(Node::Group(group));
        }
    }
    document.set_tag_tree(tree);
    document.set_outline(outline);
    document.set_metadata(
        Metadata::new()
            .title(title)
            .language(options.language.clone())
            .creator(CREATOR.to_owned()),
    );
    document
        .finish()
        .map_err(|e| DocumentError::Pdf(e.to_string()))
}

fn one() -> std::num::NonZeroU16 {
    std::num::NonZeroU16::MIN
}

fn two() -> std::num::NonZeroU16 {
    std::num::NonZeroU16::MIN.saturating_add(1)
}

/// 1.1.1 `write_pdf`: writes the PDF to `path`.
///
/// The caller writes into a staging folder (see the package writer); this
/// never touches any other file. Nothing is written when cancelled.
///
/// # Errors
///
/// As [`pdf_bytes`], or [`DocumentError::Io`] if the file cannot be written.
pub fn write_pdf(
    path: &Path,
    content: &DocumentContent,
    options: &PdfOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), DocumentError> {
    let bytes = pdf_bytes(content, options, cancelled)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::{DocumentOptions, PageSize};

    fn content(paragraphs: Vec<String>, settings: DocumentOptions) -> DocumentContent {
        DocumentContent {
            title: "Faith and Hope".into(),
            metadata: vec![
                ("Church".into(), "Community Church".into()),
                ("Transcript".into(), "Easy to read".into()),
            ],
            paragraphs,
            rights: vec![],
            settings,
        }
    }

    fn all_text(laid: &Layout) -> String {
        laid.text()
    }

    #[test]
    fn long_unicode_text_paginates_and_larger_text_takes_more_pages() {
        // 1.1.1 test_long_unicode_pagination_and_text_size.
        let text = (0..55)
            .map(|i| {
                format!("Passage {i}: Grâce, café, naïve, Ελληνικά, שלום. ")
                    + &"Faith and hope endure. ".repeat(15)
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let paragraphs: Vec<String> = text.lines().map(str::to_owned).collect();
        let mut pages = Vec::new();
        for size in [11, 14] {
            let settings = DocumentOptions {
                font_size: size,
                page_size: PageSize::A4,
                ..DocumentOptions::default()
            };
            let c = content(paragraphs.clone(), settings);
            let laid = layout(&c).unwrap();
            let text = all_text(&laid);
            assert!(text.contains("Passage 0:") && text.contains("Passage 54:"));
            assert!(text.contains("café"));
            assert!(pdf_bytes(&c, &PdfOptions::default(), &|| false).is_ok());
            pages.push(laid.pages.len());
        }
        assert!(pages[1] > pages[0] && pages[0] > 1, "{pages:?}");
    }

    #[test]
    fn control_characters_are_left_out_instead_of_failing() {
        let c = content(
            vec!["Bell\u{7} and\0 null\u{FFFF}, tab\there, form\u{c}feed.".into()],
            DocumentOptions::default(),
        );
        let laid = layout(&c).unwrap();
        assert!(all_text(&laid).contains("Bell and null, tab here, form feed."));
        assert!(pdf_bytes(&c, &PdfOptions::default(), &|| false).is_ok());
    }

    #[test]
    fn missing_glyphs_are_replaced_and_the_words_kept_as_actual_text() {
        let c = content(
            vec!["Peace 平安 to you.\u{E0001}".into()],
            DocumentOptions::default(),
        );
        let laid = layout(&c).unwrap();
        let line = laid.pages[0]
            .lines
            .iter()
            .find(|l| l.text.starts_with("Peace"))
            .unwrap();
        assert_eq!(line.text, "Peace \u{FFFD}\u{FFFD} to you.");
        assert_eq!(
            line.actual_text.as_deref(),
            Some("Peace 平安 to you.\u{E0001}")
        );
        // No .notdef glyph reaches the PDF, so the PDF/UA-1 checks pass.
        let bytes = pdf_bytes(&c, &PdfOptions::default(), &|| false).unwrap();
        if let Some(out) = std::env::var_os("SS_DOCUMENTS_OUT") {
            std::fs::write(Path::new(&out).join("missing-glyphs.pdf"), bytes).unwrap();
        }
    }

    #[test]
    fn a_word_wider_than_the_line_breaks_anywhere() {
        let c = content(vec!["x".repeat(400)], DocumentOptions::default());
        let laid = layout(&c).unwrap();
        let lines: Vec<&PlacedLine> = laid.pages[0]
            .lines
            .iter()
            .filter(|l| l.text.starts_with('x'))
            .collect();
        assert!(lines.len() > 1);
        assert_eq!(lines.iter().map(|l| l.text.len()).sum::<usize>(), 400);
    }

    #[test]
    fn line_breaks_inside_a_paragraph_are_kept() {
        let c = content(
            vec!["First line\nSecond   line".into()],
            DocumentOptions::default(),
        );
        let text = all_text(&layout(&c).unwrap());
        assert!(text.contains("First line\nSecond line\n"));
    }

    #[test]
    fn page_sizes_and_footers() {
        for (size, points) in [
            (PageSize::Letter, (612.0, 792.0)),
            (PageSize::A4, (595.0, 842.0)),
        ] {
            let settings = DocumentOptions {
                page_size: size,
                ..DocumentOptions::default()
            };
            let laid = layout(&content(vec!["Words.".into()], settings)).unwrap();
            assert_eq!(laid.page_size, points);
            assert_eq!(laid.pages[0].footer, "Page 1 of 1");
        }
    }

    #[test]
    fn hyphens_break_inside_words_but_not_before_numbers() {
        assert_eq!(break_opportunities("well-known 7:24-27"), vec![5, 11]);
    }

    #[test]
    fn cancelling_stops_the_work() {
        let c = content(vec!["Words.".into()], DocumentOptions::default());
        assert!(matches!(
            pdf_bytes(&c, &PdfOptions::default(), &|| true),
            Err(DocumentError::Cancelled)
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cancelled.pdf");
        assert!(write_pdf(&path, &c, &PdfOptions::default(), &|| true).is_err());
        assert!(!path.exists());
    }
}
