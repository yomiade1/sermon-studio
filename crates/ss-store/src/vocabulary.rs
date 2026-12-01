//! Names and words (1.1.1 `job.vocabulary`): a sermon's four word lists, its
//! corrections, the speech-model hint switch and the corrections policy;
//! and the library's own Added words list.
//!
//! The lists are `vocabulary` rows and the corrections `corrections` rows,
//! one row a term or rule, so adding or changing one saves only that row.
//! `hints_enabled` and `policy` have no column: they stay in the project's
//! kept 1.1.1 shape (`projects.extra`, nested `vocabulary`), where the
//! legacy manifest is written from. Writing a list or the rules forgets
//! whatever 1.1.1 value was kept in their place (a list that held a
//! number, say), so the export shows what the person sees.
//!
//! **Added words** (`added_words`) is shared by every sermon in the
//! library: Add to dictionary puts a word there (owner, 2026-11-30), the
//! spelling check knows it, and Names and words shows it. It is not part of
//! 1.1.1's manifest, so a manifest export leaves it out.
//!
//! None of these changes is logged: they are not transcript edits, and the
//! transcript's Undo does not take them back.

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::json::Value;

use crate::edits::{MAX_LIST_TERMS, MAX_TERM_CHARS, VOCABULARY_LISTS};
use crate::error::{Result, StoreError};
use crate::legacy::shape::Shape;
use crate::read::Reader;

/// The most corrections a sermon holds (1.1.1 `validate_profile`).
pub const MAX_RULES: usize = 1_000;

/// The most words in Added words.
pub const MAX_ADDED_WORDS: i64 = 10_000;

/// The corrections policies 1.1.1 has: only suggest, or let the person
/// apply the approved corrections.
pub const POLICIES: [&str; 2] = ["suggest", "approved"];

/// One correction (1.1.1 `vocabulary.rules[]`): replace `find` with
/// `replace`, as Find and replace does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectionRow {
    /// 1.1.1's `id`: unique in the sermon.
    pub rule_id: String,
    pub find: String,
    pub replace: String,
    pub approved: bool,
    pub match_case: bool,
    pub whole_word: bool,
}

/// A sermon's Names and words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VocabularyRows {
    /// The four lists, in [`VOCABULARY_LISTS`] order, each in its order.
    pub lists: Vec<(String, Vec<String>)>,
    pub rules: Vec<CorrectionRow>,
    /// Help the speech model with these words next time.
    pub hints_enabled: bool,
    /// `suggest` or `approved` (see [`POLICIES`]).
    pub policy: String,
}

impl VocabularyRows {
    /// The terms of every list, in order: church, preachers, Bible names,
    /// other. As 1.1.1 builds the speech-model hint from them.
    pub fn terms(&self) -> impl Iterator<Item = &str> {
        self.lists
            .iter()
            .flat_map(|(_, terms)| terms.iter().map(String::as_str))
    }

    /// One list's terms (empty for a name that is not a list).
    #[must_use]
    pub fn list(&self, name: &str) -> &[String] {
        self.lists
            .iter()
            .find(|(l, _)| l == name)
            .map_or(&[], |(_, t)| t.as_slice())
    }
}

fn refused(message: &str) -> StoreError {
    StoreError::Refused(message.to_owned())
}

fn check_list(list: &str) -> Result<()> {
    if VOCABULARY_LISTS.contains(&list) {
        Ok(())
    } else {
        Err(refused("That is not one of the Names and words lists."))
    }
}

/// `term` trimmed, refused when empty or over 200 characters.
fn checked_term(term: &str) -> Result<&str> {
    let term = term.trim();
    if term.is_empty() || term.chars().count() > MAX_TERM_CHARS {
        return Err(refused(
            "A word or name in Names and words has 1 to 200 characters.",
        ));
    }
    Ok(term)
}

fn check_rule(rule: &CorrectionRow) -> Result<()> {
    if rule.find.is_empty()
        || rule.find.chars().count() > MAX_TERM_CHARS
        || rule.replace.chars().count() > MAX_TERM_CHARS
    {
        return Err(refused(
            "Each correction needs words to find and words to replace them with, each of at most 200 characters.",
        ));
    }
    if rule.rule_id.is_empty() || rule.rule_id.chars().count() > MAX_TERM_CHARS {
        return Err(refused("That correction could not be saved. Try again."));
    }
    Ok(())
}

fn check_policy(policy: &str) -> Result<()> {
    if POLICIES.contains(&policy) {
        Ok(())
    } else {
        Err(refused(
            "Choose to only suggest corrections, or to apply approved corrections.",
        ))
    }
}

fn project_exists(conn: &Connection, project: &str) -> Result<()> {
    conn.prepare_cached("SELECT 1 FROM projects WHERE id = ?1")?
        .query_row([project], |r| r.get::<_, i64>(0))
        .optional()?
        .map(|_| ())
        .ok_or(StoreError::NotFound { what: "recording" })
}

/// Changes the project's kept 1.1.1 `vocabulary` shape: forgets whatever was
/// kept for `keys`, then sets `options` (members with no column).
fn write_shape(
    conn: &Connection,
    project: &str,
    keys: &[&str],
    options: &[(&str, Value)],
) -> Result<()> {
    let extra: Option<String> = conn
        .prepare_cached("SELECT extra FROM projects WHERE id = ?1")?
        .query_row([project], |r| r.get(0))
        .optional()?
        .ok_or(StoreError::NotFound { what: "recording" })?;
    if extra.is_none() && options.is_empty() {
        return Ok(());
    }
    let mut shape = Shape::from_extra(extra.as_deref())?;
    // A manifest whose `vocabulary` was missing or not an object: the
    // person's lists are written from now on.
    shape.forget("vocabulary");
    let mut nested = shape.take_nested("vocabulary");
    for key in keys {
        nested.forget(key);
    }
    for (key, value) in options {
        nested.forget(key);
        nested.rest.insert(*key, value.clone());
    }
    if nested.to_extra().is_some() {
        shape.nested.push(("vocabulary".to_owned(), nested));
    }
    conn.prepare_cached("UPDATE projects SET extra = ?2 WHERE id = ?1")?
        .execute(params![project, shape.to_extra()])?;
    Ok(())
}

fn list_terms(conn: &Connection, project: &str, list: &str) -> Result<Vec<String>> {
    let rows = conn
        .prepare_cached(
            "SELECT term FROM vocabulary WHERE project = ?1 AND list = ?2 ORDER BY ord",
        )?
        .query_map(params![project, list], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// [`crate::Change::AddVocabularyTerm`].
pub(crate) fn add_term(conn: &Connection, project: &str, list: &str, term: &str) -> Result<()> {
    check_list(list)?;
    let term = checked_term(term)?;
    project_exists(conn, project)?;
    let terms = list_terms(conn, project, list)?;
    let lower = term.to_lowercase();
    if terms.iter().any(|t| t.to_lowercase() == lower) {
        return Ok(());
    }
    if i64::try_from(terms.len()).unwrap_or(i64::MAX) >= MAX_LIST_TERMS {
        return Err(refused(
            "This Names and words list is full (1,000 words). Remove some first.",
        ));
    }
    conn.prepare_cached(
        "INSERT INTO vocabulary (project, list, ord, term)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(ord), -1) + 1 FROM vocabulary WHERE project = ?1 AND list = ?2), ?3)",
    )?
    .execute(params![project, list, term])?;
    write_shape(conn, project, &[list], &[])
}

/// [`crate::Change::RemoveVocabularyTerm`].
pub(crate) fn remove_term(conn: &Connection, project: &str, list: &str, term: &str) -> Result<()> {
    check_list(list)?;
    project_exists(conn, project)?;
    let n = conn
        .prepare_cached("DELETE FROM vocabulary WHERE project = ?1 AND list = ?2 AND term = ?3")?
        .execute(params![project, list, term])?;
    if n > 0 {
        write_shape(conn, project, &[list], &[])?;
    }
    Ok(())
}

/// [`crate::Change::SetCorrection`].
pub(crate) fn set_correction(conn: &Connection, project: &str, rule: &CorrectionRow) -> Result<()> {
    check_rule(rule)?;
    project_exists(conn, project)?;
    let found: Option<(i64, Option<String>)> = conn
        .prepare_cached("SELECT ord, extra FROM corrections WHERE project = ?1 AND rule_id = ?2")?
        .query_row(params![project, rule.rule_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    match found {
        Some((ord, extra)) => {
            // Values 1.1.1 kept in place of a column (an approval written
            // as text, say) give way to the person's choice.
            let extra = if extra.is_some() {
                let mut shape = Shape::from_extra(extra.as_deref())?;
                for key in [
                    "id",
                    "find",
                    "replace",
                    "approved",
                    "match_case",
                    "whole_word",
                ] {
                    shape.forget(key);
                }
                shape.to_extra()
            } else {
                None
            };
            conn.prepare_cached(
                "UPDATE corrections SET find = ?3, replace = ?4, approved = ?5, match_case = ?6,
                    whole_word = ?7, extra = ?8
                 WHERE project = ?1 AND ord = ?2",
            )?
            .execute(params![
                project,
                ord,
                rule.find,
                rule.replace,
                rule.approved,
                rule.match_case,
                rule.whole_word,
                extra
            ])?;
        }
        None => {
            let count: i64 = conn
                .prepare_cached("SELECT COUNT(*) FROM corrections WHERE project = ?1")?
                .query_row([project], |r| r.get(0))?;
            if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_RULES {
                return Err(refused(
                    "This sermon has 1,000 corrections, the most it can hold. Remove some first.",
                ));
            }
            conn.prepare_cached(
                "INSERT INTO corrections (project, ord, rule_id, find, replace, approved, match_case, whole_word)
                 VALUES (?1, (SELECT COALESCE(MAX(ord), -1) + 1 FROM corrections WHERE project = ?1), ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                project,
                rule.rule_id,
                rule.find,
                rule.replace,
                rule.approved,
                rule.match_case,
                rule.whole_word
            ])?;
        }
    }
    write_shape(conn, project, &["rules"], &[])
}

/// [`crate::Change::RemoveCorrection`].
pub(crate) fn remove_correction(conn: &Connection, project: &str, rule_id: &str) -> Result<()> {
    project_exists(conn, project)?;
    let n = conn
        .prepare_cached("DELETE FROM corrections WHERE project = ?1 AND rule_id = ?2")?
        .execute(params![project, rule_id])?;
    if n > 0 {
        write_shape(conn, project, &["rules"], &[])?;
    }
    Ok(())
}

/// [`crate::Change::SetVocabularyOptions`].
pub(crate) fn set_options(
    conn: &Connection,
    project: &str,
    hints_enabled: Option<bool>,
    policy: Option<&str>,
) -> Result<()> {
    if let Some(policy) = policy {
        check_policy(policy)?;
    }
    project_exists(conn, project)?;
    let mut options = Vec::new();
    if let Some(policy) = policy {
        options.push(("policy", Value::from(policy)));
    }
    if let Some(on) = hints_enabled {
        options.push(("hints_enabled", Value::Bool(on)));
    }
    write_shape(conn, project, &[], &options)
}

/// [`crate::Change::ReplaceVocabulary`].
pub(crate) fn replace(conn: &Connection, project: &str, rows: &VocabularyRows) -> Result<()> {
    check_policy(&rows.policy)?;
    project_exists(conn, project)?;
    for (list, terms) in &rows.lists {
        check_list(list)?;
        if i64::try_from(terms.len()).unwrap_or(i64::MAX) > MAX_LIST_TERMS {
            return Err(refused(
                "A Names and words list holds up to 1,000 words or names.",
            ));
        }
    }
    if rows.rules.len() > MAX_RULES {
        return Err(refused("A sermon holds up to 1,000 corrections."));
    }
    let mut ids = std::collections::HashSet::new();
    for rule in &rows.rules {
        check_rule(rule)?;
        if !ids.insert(rule.rule_id.as_str()) {
            return Err(refused("Each correction must have its own id."));
        }
    }
    conn.prepare_cached("DELETE FROM vocabulary WHERE project = ?1")?
        .execute([project])?;
    conn.prepare_cached("DELETE FROM corrections WHERE project = ?1")?
        .execute([project])?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO vocabulary (project, list, ord, term) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (list, terms) in &rows.lists {
        let mut kept: Vec<&str> = Vec::new();
        for term in terms {
            let term = checked_term(term)?;
            if !kept.contains(&term) {
                kept.push(term);
            }
        }
        for (ord, term) in kept.iter().enumerate() {
            insert.execute(params![
                project,
                list,
                i64::try_from(ord).unwrap_or(i64::MAX),
                term
            ])?;
        }
    }
    let mut insert = conn.prepare_cached(
        "INSERT INTO corrections (project, ord, rule_id, find, replace, approved, match_case, whole_word)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (ord, rule) in rows.rules.iter().enumerate() {
        insert.execute(params![
            project,
            i64::try_from(ord).unwrap_or(i64::MAX),
            rule.rule_id,
            rule.find,
            rule.replace,
            rule.approved,
            rule.match_case,
            rule.whole_word
        ])?;
    }
    let mut keys: Vec<&str> = VOCABULARY_LISTS.to_vec();
    keys.push("rules");
    write_shape(
        conn,
        project,
        &keys,
        &[
            ("policy", Value::from(rows.policy.as_str())),
            ("hints_enabled", Value::Bool(rows.hints_enabled)),
        ],
    )
}

fn added_words(conn: &Connection) -> Result<Vec<String>> {
    let rows = conn
        .prepare_cached("SELECT term FROM added_words ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// [`crate::Change::AddWord`]. Returns whether the word was new.
pub(crate) fn add_word(conn: &Connection, term: &str, now: i64) -> Result<bool> {
    let term = checked_term(term)?;
    let words = added_words(conn)?;
    let lower = term.to_lowercase();
    if words.iter().any(|w| w.to_lowercase() == lower) {
        return Ok(false);
    }
    if i64::try_from(words.len()).unwrap_or(i64::MAX) >= MAX_ADDED_WORDS {
        return Err(refused(
            "Added words is full (10,000 words). Remove some first.",
        ));
    }
    conn.prepare_cached("INSERT INTO added_words (term, added_at_ms) VALUES (?1, ?2)")?
        .execute(params![term, now])?;
    Ok(true)
}

/// [`crate::Change::RemoveWord`].
pub(crate) fn remove_word(conn: &Connection, term: &str) -> Result<()> {
    conn.prepare_cached("DELETE FROM added_words WHERE term = ?1")?
        .execute([term])?;
    Ok(())
}

/// Moves the words Add to dictionary put in Church names before Added
/// words existed into Added words, once, as the table is made in a store an
/// earlier development build wrote. Only projects this build made
/// (`origin = 'new'`) are moved: until Names and words was built, Add to
/// dictionary was the only way a word reached their lists. In a project
/// imported from 1.1.1 the words cannot be told from the imported ones, so
/// they stay where they are. Returns how many words were moved.
pub(crate) fn move_dictionary_words(conn: &Connection, now: i64) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let found: Vec<(String, i64, String)> = tx
        .prepare(
            "SELECT v.project, v.ord, v.term FROM vocabulary v JOIN projects p ON p.id = v.project
             WHERE p.origin = 'new' AND v.list = 'church_terms'
             ORDER BY p.created_at_ms, v.project, v.ord",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut moved = 0;
    for (project, ord, term) in &found {
        // A term too long for Added words stays where it is.
        if checked_term(term).is_err() {
            continue;
        }
        add_word(&tx, term, now)?;
        tx.prepare_cached(
            "DELETE FROM vocabulary WHERE project = ?1 AND list = 'church_terms' AND ord = ?2",
        )?
        .execute(params![project, ord])?;
        moved += 1;
    }
    tx.commit()?;
    if moved > 0 {
        tracing::info!(moved, "words added to the dictionary moved to Added words");
    }
    Ok(moved)
}

/// The kept `vocabulary` shape's member `key`, if it is there.
fn kept_option(extra: Option<&str>, key: &str) -> Result<Option<Value>> {
    let mut shape = Shape::from_extra(extra)?;
    let nested = shape.take_nested("vocabulary");
    Ok(nested.rest.get(key).cloned())
}

impl Reader {
    /// A sermon's Names and words: its lists, corrections, hint switch and
    /// corrections policy. A kept value of the wrong kind reads as the
    /// default (hints off, only suggest).
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for no such project; SQLite errors.
    pub fn vocabulary(&self, project: &str) -> Result<VocabularyRows> {
        let extra: Option<String> = self
            .conn
            .prepare_cached("SELECT extra FROM projects WHERE id = ?1")?
            .query_row([project], |r| r.get(0))
            .optional()?
            .ok_or(StoreError::NotFound { what: "recording" })?;
        let hints_enabled = kept_option(extra.as_deref(), "hints_enabled")?
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let policy = kept_option(extra.as_deref(), "policy")?
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|p| POLICIES.contains(&p.as_str()))
            .unwrap_or_else(|| "suggest".to_owned());
        let mut lists = Vec::with_capacity(VOCABULARY_LISTS.len());
        for list in VOCABULARY_LISTS {
            lists.push((list.to_owned(), list_terms(&self.conn, project, list)?));
        }
        let rules = self
            .conn
            .prepare_cached(
                "SELECT rule_id, find, replace, approved, match_case, whole_word
                 FROM corrections WHERE project = ?1 ORDER BY ord",
            )?
            .query_map([project], |r| {
                Ok(CorrectionRow {
                    rule_id: r.get(0)?,
                    find: r.get(1)?,
                    replace: r.get(2)?,
                    approved: r.get(3)?,
                    match_case: r.get(4)?,
                    whole_word: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(VocabularyRows {
            lists,
            rules,
            hints_enabled,
            policy,
        })
    }

    /// Added words: the words people added to the dictionary, for every
    /// sermon, in the order they were added.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn added_words(&self) -> Result<Vec<String>> {
        added_words(&self.conn)
    }

    /// Whether the cut has an undo step of `kind` that has not been undone.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn has_undo_step(&self, cut: i64, kind: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT 1 FROM edit_steps WHERE cut = ?1 AND kind = ?2 AND undone = 0 LIMIT 1",
            )?
            .query_row(params![cut, kind], |r| r.get::<_, i64>(0))
            .optional()?
            .is_some())
    }
}
