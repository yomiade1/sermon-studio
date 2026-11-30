//! Passages to check against 1.1.1's golden review files
//! (`fixtures/golden/*/cut_*/review_{before,after}`): the list, the
//! listening review and the Bible reference tags when a sermon is first
//! opened, and after each fixture's review edits, made here as
//! `tools/capture-golden/capture_golden.py` makes them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use common::golden;
use ss_core::json::{self, Value};
use ss_transcript::Find;
use ss_transcript::review::{
    self, Plan, Reference, ReviewAction, ReviewLine, ReviewState, bible_tags, items, passage_items,
    progress,
};

/// The fixed clock of the capture (`SOURCE.json`, `fixed_clock_epoch`).
const NOW: f64 = 1_767_268_800.125;

const CUTS: [&str; 5] = [
    "service-a/cut_1",
    "service-b/cut_1",
    "service-b/cut_2",
    "short-clip/cut_1",
    "speech-clip/cut_1",
];

fn find(text: &str) -> Vec<Reference> {
    ss_pipeline::bibleref::find_references(text)
        .into_iter()
        .map(|r| Reference {
            start: r.start,
            label: r.label(),
            text: r.text,
            book: r.book,
        })
        .collect()
}

fn read(path: &Path) -> Value {
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The text 1.1.1's capture writes (`json.dumps(indent=2,
/// ensure_ascii=False)` and a newline).
fn dump(value: &Value) -> String {
    format!("{}\n", json::python_indented_json(value, 2))
}

/// Golden lines with their times exactly as 1.1.1 stored them.
fn lines(path: &Path) -> Vec<ReviewLine> {
    read(path)
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, c)| ReviewLine {
            cue: i as i64 + 1,
            start: c.get("start").unwrap().as_f64().unwrap(),
            end: c.get("end").unwrap().as_f64().unwrap(),
            text: c.get("text").unwrap().as_str().unwrap().to_owned(),
        })
        .collect()
}

/// A cut being reviewed in memory, as 1.1.1's `SermonCut`.
struct Cut {
    lines: Vec<ReviewLine>,
    state: ReviewState,
}

impl Cut {
    fn plan(&self, action: &ReviewAction, id: &str) -> Plan {
        review::plan(&self.lines, &self.state, &find, action, NOW, || {
            id.to_owned()
        })
        .unwrap()
    }

    fn act(&mut self, action: ReviewAction) {
        self.act_named(action, "");
    }

    fn act_named(&mut self, action: ReviewAction, id: &str) {
        let plan = self.plan(&action, id);
        for edit in &plan.changes.edits {
            let line = self.lines.iter_mut().find(|l| l.cue == edit.cue).unwrap();
            assert_eq!(line.text, edit.before);
            line.text.clone_from(&edit.after);
        }
        self.state.apply(&plan.marks);
    }

    /// 1.1.1 `correct_cue_text` with the line's words changed and trimmed.
    fn correct(&mut self, words: &str, to: &str) {
        let line = self
            .lines
            .iter_mut()
            .find(|l| l.text.contains(words))
            .unwrap();
        line.text = line.text.replace(words, to).trim().to_owned();
    }

    fn line(&self, words: &str) -> &ReviewLine {
        self.lines.iter().find(|l| l.text.contains(words)).unwrap()
    }
}

fn check_review(cut: &Cut, folder: &Path, passage: &str) -> usize {
    let listed = items(&cut.lines, &cut.state, &find);
    let ours = Value::Array(listed.iter().map(review::ReviewItem::to_legacy).collect());
    let theirs = std::fs::read_to_string(folder.join("review_items.json")).unwrap();
    assert_eq!(dump(&ours), theirs, "{}", folder.display());

    let passages = passage_items(&cut.lines, &cut.state, &find);
    let ours = Value::Array(
        passages
            .iter()
            .map(review::PassageItem::to_legacy)
            .collect(),
    );
    let theirs = std::fs::read_to_string(folder.join("passage_review_items.json")).unwrap();
    assert_eq!(dump(&ours), theirs, "{}", folder.display());

    let golden_tags = read(&folder.join("bible_tags.json"));
    assert_eq!(
        golden_tags
            .get("service_passage")
            .unwrap()
            .as_str()
            .unwrap(),
        passage
    );
    let mut cues = Vec::new();
    for (i, line) in cut.lines.iter().enumerate() {
        if find(&line.text).is_empty() {
            continue;
        }
        let tags = bible_tags(&line.text, passage, &find)
            .into_iter()
            .map(|t| {
                Value::Array(vec![
                    Value::from(t.label),
                    Value::from(t.offset),
                    Value::from(t.matches),
                ])
            })
            .collect();
        let mut o = json::Object::new();
        o.insert("cue", i);
        o.insert("text", line.text.as_str());
        o.insert("tags", Value::Array(tags));
        cues.push(Value::Object(o));
    }
    let (done, total) = progress(&listed);
    let mut o = json::Object::new();
    o.insert("service_passage", passage);
    o.insert("cues", Value::Array(cues));
    o.insert(
        "progress",
        Value::Array(vec![Value::from(done), Value::from(total)]),
    );
    let theirs = std::fs::read_to_string(folder.join("bible_tags.json")).unwrap();
    assert_eq!(dump(&Value::Object(o)), theirs, "{}", folder.display());
    listed.len()
}

/// The service passage the fixture's details give (the golden file's
/// record of it).
fn service_passage(cut: &str) -> String {
    read(&golden().join(cut).join("review_after/bible_tags.json"))
        .get("service_passage")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// The fixture's review edits (`Scenario.edits`). `strip_on_reopen` makes
/// 1.1.1's reopen, which strips every line (`docs/STATUS.md`, P1-02); the
/// rebuild does not (`fixtures/golden/DIFFERENCES.md`, P3-02, 1).
fn review_edits(name: &str, cut: &mut Cut, strip_on_reopen: bool) {
    let item = |cut: &Cut, test: &dyn Fn(&review::ReviewItem) -> bool| {
        items(&cut.lines, &cut.state, &find)
            .into_iter()
            .find(|i| test(i))
            .unwrap()
    };
    match name {
        "service-a/cut_1" => {
            cut.correct("small allotment", "small community garden");
            let first = item(cut, &|i| i.kind == review::ItemKind::BibleReference);
            cut.act(ReviewAction::Keep { id: first.id });
            let flagged = cut.line("flasks of tea").cue;
            cut.act(ReviewAction::Flag { cue: flagged });
            let it = item(cut, &|i| i.label == "Listener flagged");
            let text = cut
                .line("flasks of tea")
                .text
                .replace("flasks of tea", "flasks of coffee");
            cut.act(ReviewAction::Change {
                id: it.id,
                text: Some(text),
                listened: false,
            });
            if strip_on_reopen {
                for line in &mut cut.lines {
                    line.text = ss_transcript::align::clean(&line.text);
                }
            }
            let ids = read(&golden().join(name).join("transcript_state.json"));
            let ids: Vec<String> = ids
                .get("polish_proposals")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.get("id").unwrap().as_str().unwrap().to_owned())
                .collect();
            let tidy = cut.line("Let me suggest three things").cue;
            cut.act_named(
                ReviewAction::Suggest {
                    cue: tidy,
                    after: "Let me suggest three things the patient farmer does. Then we will think about how they look in our own week.".into(),
                },
                &ids[0],
            );
            cut.act(ReviewAction::Change {
                id: ids[0].clone(),
                text: None,
                listened: true,
            });
            let risky = cut
                .line("Be patient, and stand firm, and do not give up.")
                .cue;
            cut.act_named(
                ReviewAction::Suggest {
                    cue: risky,
                    after: "You also be patient, and strengthen your hearts. That is the word for us this morning. Be patient, stand firm, keep going.".into(),
                },
                &ids[1],
            );
        }
        "service-b/cut_1" => {
            let rule = Find::new("Habakuk");
            for line in &mut cut.lines {
                line.text = rule.replace_in(&line.text, "Habakkuk").0;
            }
            let unclear = item(cut, &|i| i.kind == review::ItemKind::HardToHear);
            let text = unclear
                .text
                .replace("[inaudible]", "You can")
                .trim()
                .to_owned();
            cut.act(ReviewAction::Change {
                id: unclear.id,
                text: Some(text),
                listened: false,
            });
            for it in items(&cut.lines, &cut.state, &find) {
                if it.kind == review::ItemKind::BibleReference && !it.resolved {
                    cut.act(ReviewAction::Keep { id: it.id });
                }
            }
        }
        _ => {}
    }
}

/// The passage marks and suggestions 1.1.1 saved (`transcript_state.json`).
fn check_state(name: &str, cut: &Cut) {
    let golden_state = read(&golden().join(name).join("transcript_state.json"));
    let marks = golden_state
        .get("passage_review")
        .unwrap()
        .as_object()
        .unwrap();
    assert_eq!(marks.len(), cut.state.passages.len(), "{name}");
    for (key, mark) in marks.iter() {
        assert_eq!(
            Some(mark),
            cut.state
                .passages
                .get(key)
                .map(|m| Value::Object(m.clone()))
                .as_ref(),
            "{name} {key}"
        );
    }
    let ours = cut.state.legacy_suggestions(&cut.lines);
    let theirs = golden_state
        .get("polish_proposals")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        dump(&Value::Array(ours)),
        dump(&Value::Array(theirs)),
        "{name}"
    );
}

#[test]
fn review_items_equal_the_golden_files() {
    let mut counted = 0;
    for name in CUTS {
        let folder = golden().join(name);
        let mut cut = Cut {
            lines: lines(&folder.join("recognized/sermon_cues.json")),
            state: ReviewState::default(),
        };
        counted += check_review(&cut, &folder.join("review_before"), "");
        review_edits(name, &mut cut, true);
        counted += check_review(&cut, &folder.join("review_after"), &service_passage(name));
        check_state(name, &cut);
    }
    // 7 + 9, 10 + 10, 2 + 2, 1 + 1, 1 + 1 items.
    assert_eq!(counted, 44);
}

/// Without 1.1.1's reopen, which strips every line, the "Kept as heard"
/// mark on `service-a`'s first reference is kept, and the lines no one
/// edited keep their leading space (`fixtures/golden/DIFFERENCES.md`,
/// P3-02, 1, and P3-06, 1).
#[test]
fn without_the_reopen_strip_a_kept_mark_stays() {
    let name = "service-a/cut_1";
    let folder = golden().join(name);
    let mut cut = Cut {
        lines: lines(&folder.join("recognized/sermon_cues.json")),
        state: ReviewState::default(),
    };
    review_edits(name, &mut cut, false);
    let ours = items(&cut.lines, &cut.state, &find);
    let theirs = read(&folder.join("review_after/review_items.json"));
    let theirs = theirs.as_array().unwrap();
    assert_eq!(ours.len(), theirs.len());
    for (o, t) in ours.iter().zip(theirs) {
        let t_text = t.get("text").unwrap().as_str().unwrap();
        assert_eq!(o.text.trim_start(), t_text);
        assert_eq!(o.label, t.get("label").unwrap().as_str().unwrap());
        assert_eq!(o.index, t.get("cue").unwrap().as_u64().unwrap() as usize);
        // A passage's identity hashes its line's words; a suggestion's
        // is its own.
        let same_id = o.id == t.get("id").unwrap().as_str().unwrap();
        match o.source {
            review::Source::Passage => assert_eq!(o.text == t_text, same_id),
            review::Source::Wording => assert!(same_id),
        }
    }
    assert!(ours[0].resolved, "the kept reference stays checked");
    assert_eq!(progress(&ours), (2, 9));
}
