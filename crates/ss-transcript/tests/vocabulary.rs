//! Names and words: 1.1.1's `tests/test_vocabulary.py` ported, the golden
//! correction of `service-b`, and the list file 1.1.1 reads and writes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{PROJECT, golden, golden_cues, read_json, recognised, store_with};
use ss_core::json;
use ss_store::{Change, Durability, Store};
use ss_transcript::vocabulary::{
    self, BIBLICAL_TERMS, LISTS, Policy, Profile, Rule, VocabularyError, apply_approved,
    export_list, import_list, plan, preview, suggestions, undo_last_corrections, validate,
};
use ss_transcript::{Editor, Transcript, TranscriptError};

/// 1.1.1's `fixture()`: one line, and a profile with a rule not approved.
fn fixture(dir: &std::path::Path) -> (Store, i64, Profile) {
    let (store, cut) = store_with(
        dir,
        vec![recognised(2_000, 10_000, "John met john and Johnson.")],
    );
    let mut profile = Profile::default();
    profile.lists[0] = vec!["Église".into()];
    profile.lists[1] = vec!["René".into()];
    profile.lists[2] = vec!["Habakkuk".into()];
    profile.rules = vec![Rule {
        id: "rule1".into(),
        find: "john".into(),
        replace: "Paul".into(),
        approved: false,
        match_case: false,
        whole_word: true,
    }];
    save(&store, &profile);
    (store, cut, profile)
}

fn save(store: &Store, profile: &Profile) {
    store
        .apply(
            vec![Change::ReplaceVocabulary {
                project: PROJECT.into(),
                rows: profile.to_rows(),
            }],
            Durability::Normal,
        )
        .unwrap();
}

fn first_text(store: &Store, cut: i64) -> (String, i64, Option<String>) {
    let cue = store.reader().unwrap().cues(cut).unwrap().remove(0);
    (cue.text, cue.start_ms, cue.heard_text)
}

fn is(error: TranscriptError, want: &VocabularyError) -> bool {
    matches!(error, TranscriptError::Vocabulary(ref e) if e == want)
}

/// `test_only_chosen_policy_and_approved_rules_apply_and_reverse`
#[test]
fn only_the_chosen_policy_and_approved_rules_apply_and_reverse() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut, mut profile) = fixture(dir.path());
    let mut editor = Editor::open(&store, cut).unwrap();
    let source = first_text(&store, cut).2;
    let found = suggestions(editor.transcript(), &profile);
    assert_eq!(found[0].affected_cues, 1);
    assert!(is(
        apply_approved(&mut editor, &store, &profile).unwrap_err(),
        &VocabularyError::SuggestOnly
    ));
    profile.policy = Policy::Approved;
    assert!(
        apply_approved(&mut editor, &store, &profile)
            .unwrap()
            .is_empty()
    );
    profile.rules[0].approved = true;
    save(&store, &profile);
    // What would change (1.1.1's audit `changes`), before it is applied.
    let planned = plan(editor.transcript(), &profile);
    assert!(planned[0].lines[0].before.starts_with("John"));
    assert_eq!(planned[0].lines[0].after, "Paul met Paul and Johnson.");
    assert_eq!(
        apply_approved(&mut editor, &store, &profile).unwrap().len(),
        1
    );
    let (text, start, _) = first_text(&store, cut);
    assert_eq!(text, "Paul met Paul and Johnson.");
    assert_eq!(start, 2_000);
    // Saved and read again (1.1.1 `SermonCut.from_dict(cut.to_dict())`).
    drop(editor);
    let mut editor = Editor::open(&store, cut).unwrap();
    assert!(vocabulary::can_undo_corrections(&editor).unwrap());
    assert_eq!(undo_last_corrections(&mut editor, &store).unwrap().len(), 1);
    let (text, _, heard) = first_text(&store, cut);
    assert_eq!(text, "John met john and Johnson.");
    assert!(!vocabulary::can_undo_corrections(&editor).unwrap());
    // The words as first recognised never changed.
    assert_eq!(heard, source);
}

/// `test_reversal_preserves_later_human_edits`
#[test]
fn undoing_corrections_keeps_later_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut, mut profile) = fixture(dir.path());
    profile.policy = Policy::Approved;
    profile.rules[0].approved = true;
    let mut editor = Editor::open(&store, cut).unwrap();
    apply_approved(&mut editor, &store, &profile).unwrap();
    let id = editor.transcript().cues()[0].id;
    let text = format!("{} Human edit", editor.transcript().cues()[0].text);
    editor.set_cue_text(&store, id, &text).unwrap();
    assert!(is(
        undo_last_corrections(&mut editor, &store).unwrap_err(),
        &VocabularyError::LaterEdits
    ));
    assert!(first_text(&store, cut).0.ends_with("Human edit"));
    // Once the edit is undone, the corrections can be.
    editor.undo(&store).unwrap();
    undo_last_corrections(&mut editor, &store).unwrap();
    assert_eq!(first_text(&store, cut).0, "John met john and Johnson.");
    assert!(is(
        undo_last_corrections(&mut editor, &store).unwrap_err(),
        &VocabularyError::NothingToUndo
    ));
}

/// `test_hints_require_opt_in_and_are_job_specific` (the hint text itself
/// is checked where recognition is set up, in `ss-pipeline`).
#[test]
fn hints_require_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _, mut profile) = fixture(dir.path());
    assert!(profile.hint_terms().is_empty());
    profile.hints_enabled = true;
    assert_eq!(profile.hint_terms(), ["Église", "René", "Habakkuk"]);
    save(&store, &profile);
    assert_eq!(Profile::read(&store, PROJECT).unwrap(), profile);
}

/// `test_import_validation_rejects_ambiguous_approval`
#[test]
fn an_approval_that_is_not_true_or_false_is_refused() {
    let value = json::parse(
        r#"{"policy": "suggest", "church_terms": ["Église"],
            "rules": [{"id": "rule1", "find": "john", "replace": "Paul", "approved": "false",
                       "match_case": false, "whole_word": true}]}"#,
    )
    .unwrap();
    assert!(matches!(validate(&value), Err(VocabularyError::Invalid(_))));
}

#[test]
fn every_rule_of_validate_profile_is_checked() {
    let bad = [
        r#"[]"#,
        r#"{"church_terms": "Église"}"#,
        r#"{"church_terms": [1]}"#,
        r#"{"preacher_terms": [""], "biblical_terms": [null]}"#,
        &format!(r#"{{"theological_terms": ["{}"]}}"#, "x".repeat(201)),
        &format!(r#"{{"church_terms": [{}]}}"#, vec!["\"a\""; 1001].join(",")),
        r#"{"policy": "always"}"#,
        r#"{"rules": {}}"#,
        r#"{"rules": [{"id": "a", "find": "", "replace": "b"}]}"#,
        r#"{"rules": [{"id": "a", "find": "x", "replace": 1}]}"#,
        r#"{"rules": [{"find": "x", "replace": "y"}]}"#,
        r#"{"rules": [{"id": "a", "find": "x", "replace": "y"}, {"id": "a", "find": "z", "replace": "y"}]}"#,
        r#"{"rules": [{"id": "a", "find": "x", "replace": "y", "whole_word": 1}]}"#,
        r#"{"hints_enabled": "yes"}"#,
    ];
    for text in bad {
        let value = json::parse(text).unwrap();
        assert!(validate(&value).is_err(), "{text}");
    }
    let good = json::parse(
        r#"{"church_terms": [" Grace Chapel ", "", "  "], "other": 1,
            "rules": [{"id": "a", "find": "x", "replace": ""}]}"#,
    )
    .unwrap();
    let profile = validate(&good).unwrap();
    assert_eq!(profile.lists[0], ["Grace Chapel"]);
    assert_eq!(profile.policy, Policy::Suggest);
    assert!(!profile.hints_enabled);
    assert!(profile.rules[0].whole_word && !profile.rules[0].match_case);
}

/// The file 1.1.1's "Export this list…" writes, made with Python
/// (`json.dumps(profile, indent=2, ensure_ascii=False)`).
const LEGACY_EXPORT: &str = "{\n  \"church_terms\": [\n    \"Église\"\n  ],\n  \"preacher_terms\": [\n    \"René\"\n  ],\n  \"biblical_terms\": [\n    \"Habakkuk\",\n    \"Nebuchadnezzar\"\n  ],\n  \"theological_terms\": [],\n  \"hints_enabled\": true,\n  \"policy\": \"approved\",\n  \"rules\": [\n    {\n      \"id\": \"rule1\",\n      \"find\": \"john \\\"the\\\" elder\",\n      \"replace\": \"Paul\",\n      \"approved\": true,\n      \"match_case\": false,\n      \"whole_word\": true\n    }\n  ]\n}";

#[test]
fn a_list_is_written_as_1_1_1_writes_it_and_read_back() {
    let mut profile = Profile::default();
    profile.lists[0] = vec!["Église".into()];
    profile.lists[1] = vec!["René".into()];
    profile.lists[2] = vec!["Habakkuk".into(), "Nebuchadnezzar".into()];
    profile.hints_enabled = true;
    profile.policy = Policy::Approved;
    profile.rules = vec![Rule {
        id: "rule1".into(),
        find: "john \"the\" elder".into(),
        replace: "Paul".into(),
        approved: true,
        match_case: false,
        whole_word: true,
    }];
    let text = export_list(&profile);
    assert_eq!(text, LEGACY_EXPORT);
    // Importing asks for approval again.
    let back = import_list(text.as_bytes()).unwrap();
    assert_eq!(back.lists, profile.lists);
    assert_eq!(back.policy, Policy::Suggest);
    assert!(!back.hints_enabled);
    assert!(!back.rules[0].approved);
    assert_eq!(back.rules[0].find, profile.rules[0].find);
    assert!(matches!(
        import_list(&vec![b' '; 2_000_001]),
        Err(VocabularyError::TooLarge)
    ));
    assert!(matches!(
        import_list(b"\xff\xfe"),
        Err(VocabularyError::NotAList)
    ));
    assert_eq!(LISTS.len(), 4);
    assert_eq!(BIBLICAL_TERMS.len(), 6);
}

#[test]
fn rules_apply_in_order_and_preview_shows_unapproved_ones_too() {
    let cues = golden_cues(&golden().join("service-a/cut_1/recognized/sermon_cues.json"));
    let transcript = Transcript::new(cues);
    let mut profile = Profile {
        policy: Policy::Approved,
        ..Profile::default()
    };
    let rule = |id: &str, find: &str, replace: &str, approved: bool| Rule {
        id: id.into(),
        find: find.into(),
        replace: replace.into(),
        approved,
        match_case: false,
        whole_word: true,
    };
    profile.rules = vec![
        rule("a", "patient", "steadfast", true),
        // Matches only after the first: 1.1.1 leaves it out (it suggests
        // only rules that match the text as it is).
        rule("b", "steadfast", "STEADFAST", true),
        rule("c", "the", "thee", false),
    ];
    let planned = plan(&transcript, &profile);
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].rule.id, "a");
    let shown = preview(&transcript, &profile);
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[1].rule.id, "c");
    assert!(shown[1].lines.len() > 10);
    for (lines, line) in shown
        .iter()
        .flat_map(|s| s.lines.iter().map(move |l| (s, l)))
    {
        assert_ne!(line.before, line.after, "{}", lines.rule.id);
    }
}

/// `service-b`'s approved correction, Habakuk → Habakkuk, as 1.1.1 applied
/// it: the same lines, before and after (`transcript_state.applied_rules`),
/// and the same edited lines (`edited/sermon_cues.json`), with no time moved.
#[test]
fn the_golden_correction_is_reproduced() {
    let folder = golden().join("service-b/cut_1");
    let manifest = json::parse(
        &std::fs::read_to_string(golden().join("service-b/job_manifest/05-after-review.json"))
            .unwrap(),
    )
    .unwrap();
    let profile = validate(manifest.get("vocabulary").unwrap()).unwrap();
    assert_eq!(profile.policy, Policy::Approved);
    let recognized = golden_cues(&folder.join("recognized/sermon_cues.json"));
    let transcript = Transcript::new(recognized.clone());
    let state = read_json(&folder.join("transcript_state.json"));
    let batch = &state["applied_rules"][0]["rules"][0];
    let planned = plan(&transcript, &profile);
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].rule.id, batch["rule"]["id"].as_str().unwrap());
    let expected = batch["changes"].as_array().unwrap();
    assert_eq!(planned[0].lines.len(), expected.len());
    for (ours, theirs) in planned[0].lines.iter().zip(expected) {
        assert_eq!(
            transcript.position(ours.cue).unwrap() as u64,
            theirs["cue"].as_u64().unwrap()
        );
        assert_eq!(ours.before, theirs["before"].as_str().unwrap());
        assert_eq!(ours.after, theirs["after"].as_str().unwrap());
    }

    // Through the store and the editor, as the app applies it.
    let dir = tempfile::tempdir().unwrap();
    let lines = recognized
        .iter()
        .map(|c| recognised(c.start.as_millis(), c.end.as_millis(), &c.text))
        .collect();
    let (store, cut) = store_with(dir.path(), lines);
    save(&store, &profile);
    let mut editor = Editor::open(&store, cut).unwrap();
    let profile = Profile::read(&store, PROJECT).unwrap();
    let changed = apply_approved(&mut editor, &store, &profile).unwrap();
    assert_eq!(changed.len(), 2);
    let edited = golden_cues(&folder.join("edited/sermon_cues.json"));
    let now = store.reader().unwrap().cues(cut).unwrap();
    for (i, cue) in now.iter().enumerate() {
        assert_eq!(
            (cue.start_ms, cue.end_ms),
            (
                recognized[i].start.as_millis(),
                recognized[i].end.as_millis()
            )
        );
        if changed.contains(&cue.id) {
            assert_eq!(cue.text, edited[i].text, "line {i}");
        } else {
            assert_eq!(cue.text, recognized[i].text, "line {i}");
        }
    }
    assert_eq!(
        editor.undo_state().unwrap().undo,
        Some(ss_transcript::EditKind::Corrections)
    );
}
