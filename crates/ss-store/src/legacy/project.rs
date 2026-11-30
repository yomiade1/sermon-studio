//! A 1.1.1 project (`core/models.py` `Job.to_dict`) as version 3 rows, and
//! back.
//!
//! [`ProjectRows::from_legacy`] spreads a manifest over the tables;
//! [`compose`] reads them and rebuilds the manifest with the same
//! canonical fingerprint. Members with no column (proposals, paragraphs,
//! `transcript_state`, metrics, evidence, unknown members) are kept in the
//! `extra` columns; see [`super::shape`].

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::json::{self, Object, Value};

use super::shape::{Joiner, Shape, Splitter};
use crate::error::{Result, StoreError};

/// Top-level members of a 1.1.1 manifest, in `Job.to_dict` order.
const JOB_KEYS: [&str; 26] = [
    "id",
    "source_path",
    "source_identity",
    "folder",
    "stage",
    "error_message",
    "resume_stage",
    "service_analysis_complete",
    "duration",
    "service_audio_file",
    "service_transcript_file",
    "service_segments",
    "peaks_file",
    "proposals",
    "cuts",
    "created_at",
    "updated_at",
    "metadata",
    "revision",
    "processing_records",
    "metrics",
    "speakers",
    "vocabulary",
    "metadata_evidence",
    "local_ai",
    "publication",
];

/// Members of a cut, in `SermonCut.to_dict` order.
const CUT_KEYS: [&str; 19] = [
    "id",
    "name",
    "start",
    "end",
    "approved",
    "audio_file",
    "segments",
    "paragraphs",
    "replacements",
    "raw_text",
    "human_edited",
    "transcription_complete",
    "exported",
    "audio_bounds",
    "transcript_state",
    "transcript_file",
    "timestamped_file",
    "subtitles_file",
    "manifest_file",
];

const METADATA_KEYS: [&str; 7] = ss_core::SermonMetadata::FIELDS;
const WORD_LISTS: [&str; 4] = [
    "church_terms",
    "preacher_terms",
    "biblical_terms",
    "theological_terms",
];

/// One `projects` row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRow {
    pub id: String,
    pub folder: String,
    pub source_path: String,
    pub source_size: Option<i64>,
    pub source_mtime_ns: Option<i64>,
    pub source_sha256: Option<String>,
    pub stage: String,
    pub metadata: [String; 7],
    pub duration_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub revision: i64,
    pub error_message: Option<String>,
    pub resume_stage: Option<String>,
    pub service_analysis_complete: bool,
    pub hidden: bool,
    pub origin: String,
    pub shape: Shape,
}

/// A timed line: a cue, a service segment or a speaker turn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineRow {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// For cues: the words as first recognised, where 1.1.1 kept them line
    /// for line (`transcript_state.source`).
    pub heard_text: Option<String>,
    pub shape: Shape,
}

/// One `cuts` row and its cues.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CutRow {
    pub id: String,
    pub name: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub approved: bool,
    pub audio_bounds: Option<(i64, i64)>,
    pub human_edited: bool,
    pub transcription_complete: bool,
    pub exported: bool,
    pub cues: Vec<LineRow>,
    pub shape: Shape,
}

/// One correction rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RuleRow {
    pub rule_id: String,
    pub find: String,
    pub replace: String,
    pub approved: bool,
    pub match_case: bool,
    pub whole_word: bool,
    pub shape: Shape,
}

/// Every row of one project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRows {
    pub project: ProjectRow,
    pub service_segments: Vec<LineRow>,
    pub cuts: Vec<CutRow>,
    /// `processing_records`, in order: key and the record as stored.
    pub receipts: Vec<(String, Value)>,
    pub speakers: Vec<(String, String)>,
    pub turns: Vec<LineRow>,
    pub word_lists: Vec<(String, Vec<String>)>,
    pub rules: Vec<RuleRow>,
}

fn split_line(mut s: Splitter, text_key: &str) -> LineRow {
    let start_ms = s.time("start");
    let end_ms = s.time("end");
    let text = s.string(text_key);
    // A value that did not fit its column is kept in the shape.
    LineRow {
        start_ms: start_ms.unwrap_or(0),
        end_ms: end_ms.unwrap_or(0),
        text: text.unwrap_or_default(),
        heard_text: None,
        shape: s.finish(),
    }
}

fn split_rule(mut s: Splitter) -> RuleRow {
    RuleRow {
        rule_id: s.string("id").unwrap_or_default(),
        find: s.string("find").unwrap_or_default(),
        replace: s.string("replace").unwrap_or_default(),
        approved: s.bool("approved").unwrap_or(false),
        match_case: s.bool("match_case").unwrap_or(false),
        whole_word: s.bool("whole_word").unwrap_or(true),
        shape: s.finish(),
    }
}

fn split_cut(mut s: Splitter, position: usize) -> CutRow {
    let id = s.string("id");
    let name = s.string("name");
    let start_ms = s.time("start");
    let end_ms = s.time("end");
    let approved = s.bool("approved");
    let mut cues = s.objects("segments", |seg| split_line(seg, "text"));
    let human_edited = s.bool("human_edited");
    let transcription_complete = s.bool("transcription_complete");
    let exported = s.bool("exported");
    let audio_bounds = s.opt_bounds("audio_bounds");
    let shape = s.finish();
    // The words as first recognised (`transcript_state.source`) stay in the
    // shape; they are also put beside each cue when they line up.
    if let (Some(cues), Some(source)) = (
        cues.as_mut(),
        shape
            .rest
            .get("transcript_state")
            .and_then(|t| t.get("source"))
            .and_then(Value::as_array),
    ) && source.len() == cues.len()
    {
        for (cue, heard) in cues.iter_mut().zip(source) {
            cue.heard_text = heard.get("text").and_then(Value::as_str).map(str::to_owned);
        }
    }
    CutRow {
        // No usable id: a placeholder unique in the project; the original
        // value (or its absence) is in the shape.
        id: id.unwrap_or_else(|| format!("#{position}")),
        name: name.unwrap_or_default(),
        start_ms: start_ms.unwrap_or(0),
        end_ms: end_ms.unwrap_or(0),
        approved: approved.unwrap_or(false),
        audio_bounds: audio_bounds.flatten(),
        human_edited: human_edited.unwrap_or(false),
        transcription_complete: transcription_complete.unwrap_or(false),
        exported: exported.unwrap_or(false),
        cues: cues.unwrap_or_default(),
        shape,
    }
}

impl ProjectRows {
    /// Spreads a 1.1.1 manifest over version 3 rows. Nothing is dropped:
    /// whatever has no column, or does not fit one, is kept in a shape.
    ///
    /// # Errors
    ///
    /// [`StoreError::Refused`] if the manifest is not an object or lacks
    /// the text `id`, `folder` and `source_path` 1.1.1 itself requires.
    pub fn from_legacy(value: &Value, origin: &str) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| StoreError::Refused("The project is not a JSON object.".into()))?;
        let mut s = Splitter::new(object.clone());
        let missing = || StoreError::Refused("The project has no id, folder or recording.".into());
        let id = s.string("id").ok_or_else(missing)?;
        let source_path = s.string("source_path").ok_or_else(missing)?;
        let folder = s.string("folder").ok_or_else(missing)?;
        let identity = s.nested("source_identity", |n| {
            (n.int("size"), n.int("mtime_ns"), n.string("sha256"))
        });
        let stage = s.string("stage");
        let error_message = s.opt_string("error_message");
        let resume_stage = s.opt_string("resume_stage");
        let service_analysis_complete = s.bool("service_analysis_complete");
        let duration_ms = s.opt_time("duration");
        let service_segments = s.objects("service_segments", |seg| split_line(seg, "text"));
        let mut position = 0;
        let cuts = s.objects("cuts", |c| {
            position += 1;
            split_cut(c, position)
        });
        let created_at_ms = s.time("created_at");
        let updated_at_ms = s.time("updated_at");
        let metadata = s.nested("metadata", |n| METADATA_KEYS.map(|k| n.string(k)));
        let revision = s.int("revision");
        let receipts = s.object_map("processing_records");
        let speakers = s.nested("speakers", |n| {
            let labels = n.string_map("labels");
            let turns = n.objects("turns", |t| split_line(t, "speaker"));
            (labels, turns)
        });
        let vocabulary = s.nested("vocabulary", |n| {
            let lists: Vec<(String, Vec<String>)> = WORD_LISTS
                .iter()
                .filter_map(|list| {
                    n.array(list, |v| v.as_str().map(str::to_owned))
                        .map(|terms| ((*list).to_owned(), terms))
                })
                .collect();
            let rules = n.objects("rules", split_rule);
            (lists, rules)
        });
        let shape = s.finish();

        let (source_size, source_mtime_ns, source_sha256) = identity.unwrap_or((None, None, None));
        let metadata = metadata.unwrap_or_default().map(Option::unwrap_or_default);
        let (labels, turns) = speakers.unwrap_or((None, None));
        let (word_lists, rules) = vocabulary.unwrap_or((Vec::new(), None));
        let mut cuts = cuts.unwrap_or_default();
        // Two cuts with the same id cannot share a row key; number the later ones.
        for i in 1..cuts.len() {
            if cuts[..i].iter().any(|c| c.id == cuts[i].id) {
                let original = Value::from(cuts[i].id.clone());
                cuts[i].shape.rest.insert("id", original);
                cuts[i].id = format!("#{}", i + 1);
            }
        }
        Ok(Self {
            project: ProjectRow {
                id,
                folder,
                source_path,
                source_size,
                source_mtime_ns,
                source_sha256,
                stage: stage.unwrap_or_else(|| ss_core::Stage::Queued.as_str().to_owned()),
                metadata,
                duration_ms: duration_ms.flatten(),
                created_at_ms: created_at_ms.unwrap_or(0),
                updated_at_ms: updated_at_ms.unwrap_or(0),
                revision: revision.unwrap_or(0),
                error_message: error_message.flatten(),
                resume_stage: resume_stage.flatten(),
                service_analysis_complete: service_analysis_complete.unwrap_or(false),
                hidden: false,
                origin: origin.to_owned(),
                shape,
            },
            service_segments: service_segments.unwrap_or_default(),
            cuts,
            receipts: receipts
                .unwrap_or_default()
                .into_iter()
                .map(|(k, v)| (k, Value::Object(v)))
                .collect(),
            speakers: labels.unwrap_or_default(),
            turns: turns.unwrap_or_default(),
            word_lists,
            rules: rules.unwrap_or_default(),
        })
    }

    /// Writes every row. The project must not exist yet.
    ///
    /// # Errors
    ///
    /// SQLite errors (including a duplicate id).
    pub fn insert(&self, conn: &Connection) -> Result<()> {
        let p = &self.project;
        let [
            title,
            church,
            preacher,
            service_date,
            passage,
            series,
            topics,
        ] = &p.metadata;
        conn.prepare_cached(
            "INSERT INTO projects (id, folder, source_path, source_size, source_mtime_ns, source_sha256, stage,
                title, church, preacher, service_date, passage, series, topics, duration_ms, created_at_ms,
                updated_at_ms, revision, error_message, resume_stage, service_analysis_complete, hidden, origin, extra)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
        )?
        .execute(params![
            p.id,
            p.folder,
            p.source_path,
            p.source_size,
            p.source_mtime_ns,
            p.source_sha256,
            p.stage,
            title,
            church,
            preacher,
            service_date,
            passage,
            series,
            topics,
            p.duration_ms,
            p.created_at_ms,
            p.updated_at_ms,
            p.revision,
            p.error_message,
            p.resume_stage,
            p.service_analysis_complete,
            p.hidden,
            p.origin,
            p.shape.to_extra(),
        ])?;
        let mut segment = conn.prepare_cached(
            "INSERT INTO service_segments (project, ord, start_ms, end_ms, text, extra) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (i, s) in self.service_segments.iter().enumerate() {
            segment.execute(params![
                p.id,
                idx(i),
                s.start_ms,
                s.end_ms,
                s.text,
                s.shape.to_extra()
            ])?;
        }
        let mut cut_insert = conn.prepare_cached(
            "INSERT INTO cuts (project, position, id, name, start_ms, end_ms, approved, audio_start_ms, audio_end_ms,
                human_edited, transcription_complete, exported, extra)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?;
        let mut cue_insert = conn.prepare_cached(
            "INSERT INTO cues (cut, ord, start_ms, end_ms, text, heard_text, human_edited, extra)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for (position, cut) in self.cuts.iter().enumerate() {
            cut_insert.execute(params![
                p.id,
                idx(position),
                cut.id,
                cut.name,
                cut.start_ms,
                cut.end_ms,
                cut.approved,
                cut.audio_bounds.map(|b| b.0),
                cut.audio_bounds.map(|b| b.1),
                cut.human_edited,
                cut.transcription_complete,
                cut.exported,
                cut.shape.to_extra(),
            ])?;
            let key = conn.last_insert_rowid();
            for (ord, cue) in cut.cues.iter().enumerate() {
                cue_insert.execute(params![
                    key,
                    cue_ord(ord),
                    cue.start_ms,
                    cue.end_ms,
                    cue.text,
                    cue.heard_text,
                    cut.human_edited,
                    cue.shape.to_extra(),
                ])?;
            }
        }
        let mut receipt = conn.prepare_cached(
            "INSERT INTO receipts (project, key, position, status, input_fingerprint, record) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (i, (key, record)) in self.receipts.iter().enumerate() {
            let text_of = |k: &str| record.get(k).and_then(Value::as_str).map(str::to_owned);
            receipt.execute(params![
                p.id,
                key,
                idx(i),
                text_of("status"),
                text_of("input_fingerprint"),
                json::python_indented_json(record, 0),
            ])?;
        }
        let mut speaker = conn.prepare_cached(
            "INSERT INTO speakers (project, key, position, name) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (i, (key, name)) in self.speakers.iter().enumerate() {
            speaker.execute(params![p.id, key, idx(i), name])?;
        }
        let mut turn = conn.prepare_cached(
            "INSERT INTO speaker_turns (project, ord, start_ms, end_ms, speaker, extra) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (i, t) in self.turns.iter().enumerate() {
            turn.execute(params![
                p.id,
                idx(i),
                t.start_ms,
                t.end_ms,
                t.text,
                t.shape.to_extra()
            ])?;
        }
        let mut term = conn.prepare_cached(
            "INSERT INTO vocabulary (project, list, ord, term) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (list, terms) in &self.word_lists {
            for (i, t) in terms.iter().enumerate() {
                term.execute(params![p.id, list, idx(i), t])?;
            }
        }
        let mut rule = conn.prepare_cached(
            "INSERT INTO corrections (project, ord, rule_id, find, replace, approved, match_case, whole_word, extra)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (i, r) in self.rules.iter().enumerate() {
            rule.execute(params![
                p.id,
                idx(i),
                r.rule_id,
                r.find,
                r.replace,
                r.approved,
                r.match_case,
                r.whole_word,
                r.shape.to_extra()
            ])?;
        }
        Ok(())
    }
}

/// A position as an SQLite integer.
pub(crate) fn idx(i: usize) -> i64 {
    i64::try_from(i).unwrap_or(i64::MAX)
}

/// Order keys leave room to insert lines between neighbours.
pub(crate) fn cue_ord(index: usize) -> i64 {
    idx(index).saturating_add(1).saturating_mul(1024)
}

fn join_line(shape: Shape, start_ms: i64, end_ms: i64, text_key: &str, text: String) -> Value {
    let mut j = Joiner::new(shape);
    j.put_time("start", start_ms);
    j.put_time("end", end_ms);
    j.put(text_key, || Value::from(text));
    Value::Object(j.finish())
}

fn read_lines(
    conn: &Connection,
    sql: &str,
    key: &dyn rusqlite::ToSql,
    text_key: &str,
) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([key], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (start, end, text, extra) = row?;
        out.push(join_line(
            Shape::from_extra(extra.as_deref())?,
            start,
            end,
            text_key,
            text,
        ));
    }
    Ok(out)
}

fn bool_value(b: bool) -> Value {
    Value::Bool(b)
}

fn opt_text(v: Option<String>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// Rebuilds the 1.1.1 manifest of project `id` from its rows.
///
/// # Errors
///
/// [`StoreError::NotFound`], SQLite errors, or a damaged `extra` column.
#[allow(clippy::too_many_lines)]
pub fn compose(conn: &Connection, id: &str) -> Result<Value> {
    let row = conn
        .prepare_cached(
            "SELECT folder, source_path, source_size, source_mtime_ns, source_sha256, stage,
                title, church, preacher, service_date, passage, series, topics, duration_ms, created_at_ms,
                updated_at_ms, revision, error_message, resume_stage, service_analysis_complete, extra
             FROM projects WHERE id = ?1",
        )?
        .query_row([id], |r| {
            let mut metadata: [String; 7] = Default::default();
            for (i, m) in metadata.iter_mut().enumerate() {
                *m = r.get(6 + i)?;
            }
            Ok((ProjectRow {
                id: id.to_owned(),
                folder: r.get(0)?,
                source_path: r.get(1)?,
                source_size: r.get(2)?,
                source_mtime_ns: r.get(3)?,
                source_sha256: r.get(4)?,
                stage: r.get(5)?,
                metadata,
                duration_ms: r.get(13)?,
                created_at_ms: r.get(14)?,
                updated_at_ms: r.get(15)?,
                revision: r.get(16)?,
                error_message: r.get(17)?,
                resume_stage: r.get(18)?,
                service_analysis_complete: r.get(19)?,
                hidden: false,
                origin: String::new(),
                shape: Shape::default(),
            }, r.get::<_, Option<String>>(20)?))
        })
        .optional()?
        .ok_or(StoreError::NotFound { what: "project" })?;
    let (mut row, extra) = row;
    row.shape = Shape::from_extra(extra.as_deref())?;

    let segments = read_lines(
        conn,
        "SELECT start_ms, end_ms, text, extra FROM service_segments WHERE project = ?1 ORDER BY ord",
        &id,
        "text",
    )?;
    let mut cuts = Vec::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT key, id, name, start_ms, end_ms, approved, audio_start_ms, audio_end_ms, human_edited,
                transcription_complete, exported, extra
             FROM cuts WHERE project = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, bool>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                [
                    r.get::<_, bool>(8)?,
                    r.get::<_, bool>(9)?,
                    r.get::<_, bool>(10)?,
                ],
                r.get::<_, Option<String>>(11)?,
            ))
        })?;
        for row in rows {
            let (
                key,
                cut_id,
                name,
                start,
                end,
                approved,
                a0,
                a1,
                [edited, complete, exported],
                extra,
            ) = row?;
            let cues = read_lines(
                conn,
                "SELECT start_ms, end_ms, text, extra FROM cues WHERE cut = ?1 AND outside IS NULL ORDER BY ord",
                &key,
                "text",
            )?;
            let mut j = Joiner::new(Shape::from_extra(extra.as_deref())?);
            for k in CUT_KEYS {
                match k {
                    "id" => j.put(k, || Value::from(cut_id.clone())),
                    "name" => j.put(k, || Value::from(name.clone())),
                    "start" => j.put_time(k, start),
                    "end" => j.put_time(k, end),
                    "approved" => j.put(k, || bool_value(approved)),
                    "segments" => j.put(k, || Value::Array(cues.clone())),
                    "human_edited" => j.put(k, || bool_value(edited)),
                    "transcription_complete" => j.put(k, || bool_value(complete)),
                    "exported" => j.put(k, || bool_value(exported)),
                    "audio_bounds" => j.put_opt_bounds(k, a0.zip(a1)),
                    _ => j.keep(k),
                }
            }
            cuts.push(Value::Object(j.finish()));
        }
    }
    let mut receipts = Object::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT key, record FROM receipts WHERE project = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (key, record) = row?;
            receipts.insert(key, json::parse(&record)?);
        }
    }
    let speakers: Object = {
        let mut stmt = conn.prepare_cached(
            "SELECT key, name FROM speakers WHERE project = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, Value::from(r.get::<_, String>(1)?)))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let turns = read_lines(
        conn,
        "SELECT start_ms, end_ms, speaker, extra FROM speaker_turns WHERE project = ?1 ORDER BY start_ms, ord",
        &id,
        "speaker",
    )?;
    let mut lists: Vec<(String, Vec<Value>)> = Vec::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT list, term FROM vocabulary WHERE project = ?1 ORDER BY list, ord",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (list, term) = row?;
            match lists.iter_mut().find(|(l, _)| *l == list) {
                Some((_, terms)) => terms.push(Value::from(term)),
                None => lists.push((list, vec![Value::from(term)])),
            }
        }
    }
    let mut rules = Vec::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT rule_id, find, replace, approved, match_case, whole_word, extra
             FROM corrections WHERE project = ?1 ORDER BY ord",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                [
                    r.get::<_, bool>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, bool>(5)?,
                ],
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        for row in rows {
            let (rule_id, find, replace, [approved, match_case, whole_word], extra) = row?;
            let mut j = Joiner::new(Shape::from_extra(extra.as_deref())?);
            j.put("id", || Value::from(rule_id));
            j.put("find", || Value::from(find));
            j.put("replace", || Value::from(replace));
            j.put("approved", || bool_value(approved));
            j.put("match_case", || bool_value(match_case));
            j.put("whole_word", || bool_value(whole_word));
            rules.push(Value::Object(j.finish()));
        }
    }

    let p = row;
    let mut j = Joiner::new(p.shape);
    for k in JOB_KEYS {
        match k {
            "id" => j.put(k, || Value::from(p.id.clone())),
            "source_path" => j.put(k, || Value::from(p.source_path.clone())),
            "source_identity" => j.put_nested(k, |n| {
                n.keep("path");
                n.put("size", || p.source_size.map_or(Value::Null, Value::from));
                n.put("mtime_ns", || {
                    p.source_mtime_ns.map_or(Value::Null, Value::from)
                });
                n.put("sha256", || opt_text(p.source_sha256.clone()));
            }),
            "folder" => j.put(k, || Value::from(p.folder.clone())),
            "stage" => j.put(k, || Value::from(p.stage.clone())),
            "error_message" => j.put(k, || opt_text(p.error_message.clone())),
            "resume_stage" => j.put(k, || opt_text(p.resume_stage.clone())),
            "service_analysis_complete" => j.put(k, || bool_value(p.service_analysis_complete)),
            "duration" => j.put_opt_time(k, p.duration_ms),
            "service_segments" => j.put(k, || Value::Array(segments.clone())),
            "cuts" => j.put(k, || Value::Array(cuts.clone())),
            "created_at" => j.put_time(k, p.created_at_ms),
            "updated_at" => j.put_time(k, p.updated_at_ms),
            "metadata" => j.put_nested(k, |n| {
                for (key, value) in METADATA_KEYS.iter().zip(&p.metadata) {
                    n.put(key, || Value::from(value.clone()));
                }
            }),
            "revision" => j.put(k, || Value::from(p.revision)),
            "processing_records" => j.put(k, || Value::Object(receipts.clone())),
            "speakers" => j.put_nested(k, |n| {
                n.put("labels", || Value::Object(speakers.clone()));
                n.put("turns", || Value::Array(turns.clone()));
            }),
            "vocabulary" => j.put_nested(k, |n| {
                n.keep("policy");
                n.keep("hints_enabled");
                for list in WORD_LISTS {
                    let terms = lists
                        .iter()
                        .find(|(l, _)| l == list)
                        .map(|(_, t)| t.clone());
                    n.put(list, || Value::Array(terms.unwrap_or_default()));
                }
                n.put("rules", || Value::Array(rules.clone()));
            }),
            _ => j.keep(k),
        }
    }
    Ok(Value::Object(j.finish()))
}
