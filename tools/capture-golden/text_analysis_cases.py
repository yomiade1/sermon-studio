"""Data-driven cases for the text analysis port (P2-04): bibleref, detector, structure.

The four fixture recordings give one proposal between them, so these cases add
synthetic services and lines, built here from a fixed seed. Everything is
invented; no real church, person, recording or transcript is used.

``text_analysis_cases`` runs the legacy functions on them and records what
1.1.1 returned, or the exception it raised. ``python_text_classes`` records
which characters Python 3.11's ``re`` treats as ``\\w``, ``\\d`` and ``\\s``,
and which match an ASCII letter under IGNORECASE: Rust's ``regex`` crate uses
a newer Unicode version and different definitions, so the port maps text to
Python's classes before matching and checks its tables against this file.
"""
from __future__ import annotations

import math
import random
import re
import unicodedata

SEED = 20261129

# Pieces for references: books in several spellings and cases, numbers as
# digits (ASCII and other scripts) and words, and characters where Python's
# and Rust's regular expressions disagree.
_BOOKS = ["John", "john", "JOHN", "Psalm", "Psalms", "psalm", "Song of Solomon", "song of songs", "Romans",
          "Kings", "Corinthians", "Peter", "Timothy", "Revelation", "Revelations", "Job", "Mark", "Acts",
          "Philippians", "Isaiah", "Habakkuk", "Jude", "Judges", "Ruth", "Samuel", "Thessalonians",
          # 1.1.1 matches these spellings but its book lookup raises StopIteration (the Kelvin sign does not).
          "Pſalm", "İsaiah", "Phılippians", "\u212aings"]
_ORDINALS = ["1 ", "2 ", "3 ", "1st ", "2nd ", "3rd ", "First ", "second ", "THIRD ", "I ", "II ", "III ", "IIII ",
             "4 ", "1  ", "1\t"]
_NUMBERS = ["1", "3", "8", "16", "23", "28", "40", "119", "150", "151", "0", "1000", "007", "٣", "١٦", "３",
            "²", "8́", "one", "eight", "Eight", "seventeen", "twenty", "twenty-eight", "twenty eight",
            "forty one", "ninety-nine", "nineteen", "ſix", "fıve", "SIXTY-SIX", "\U00011F53"]
_JOINERS = [" ", "  ", ":", " : ", "-", "–", " - ", ", ", ",", " chapter ", ", chapter ", " Chapter ", " verse ",
            " verses ", ", verse ", " and verse ", " and ", " through ", " to ", " v ", ".", "", "\xa0",
            "\x1c", " ", "　"]
_NOISE = ["the", "In", "read", "Bible", "a", "job", "mark", "acts", "Psalmist", "Johnny", "_", "é", "İ", "ı",
          "ſ", "K", "́", "‍", "‿", "½", "Ⅷ", "\U00011F04", "x", "(", ")", "[", "]", "!",
          "?", "'", "’", "♪"]

# Pieces for cues: every legacy cue pattern, near misses and the same
# troublesome characters.
_CUE_PHRASES = [
    "open your Bibles", "turn with me in our Bible", "Turn with me to", "if you have your bibles", "open our bibles",
    "turn in your bibles", "our text this morning", "our passage today", "our scripture tonight",
    "the sermon this morning", "the message today", "message tonight", "in our series", "in our study",
    "scripture reading", "reading from the", "reading of", "let's read", "lets read", "let’s read",
    "hear the word of the Lord", "this is the word of the lord", "the word of God for the people of God",
    "let's pray", "let us pray", "bow your heads", "bow our heads", "pray with me", "heavenly father",
    "dear Lord", "dear god", "dear father", "in Jesus name", "in jesus' name", "in Jesus’ name", "amen", "AMEN",
    "Amen.", "amens", "invitation", "come forward", "respond to the Lord", "respond to god", "respond to this",
    "if you would like to talk with someone", "if you like to pray with someone", "as we close", "in closing",
    "closing hymn", "closing song", "stand and sing", "stand as we sing", "let's stand", "benediction",
    "may the Lord bless you", "go in peace", "announcement", "announcements", "this week we", "this week at",
    "sign-up", "sign up", "signup", "next sunday", "potluck", "bulletin", "offering", "tithe", "tithes",
    "♪", "♫", "[Music]", "[music playing]", "[Singing]", "[applause]", "[APPLAUSE and cheers]", "(music)",
    "(singing softly)", "[music", "music]", "(music", "John 3:16", "Romans chapter eight", "Psalm 23",
    "Pſalm 23", "lET'S PRAY", "ſign up", "Kindly", "praying", "prayerful", "open your bible", "turn to",
]
_CUE_NOISE = ["the", "and", "we", "will", "now", "together", "everyone", "", " ", "  ", "\t", "\xa0", "\x1c",
              "İ", "ı", "́", "é", "_", "½", ",", ".", "!", "?", "'"]

# Lines used to build synthetic services.
# Talking lines are made from three parts, so they rarely repeat: 1.1.1 takes
# lines repeated within five minutes for song lyrics.
TALK_OPENINGS = [
    "Grace is a gift", "Think about the farmer", "The early church", "Every one of us", "Hope in the Lord",
    "So this week", "When the disciples were afraid", "Patience in the waiting", "The good news", "Our neighbour",
    "A cup of cold water", "The lost sheep", "Faith like a mustard seed", "A quiet morning", "The open door",
]
TALK_MIDDLES = [
    "is not something we earn", "keeps on going through the long season", "was noticed by the whole town",
    "looks different from what we expected", "asks us to trust a little longer", "reaches the people we forget",
    "is closer than it seems", "grows slowly before anyone sees it", "comes back to the same question",
    "calls for a small faithful step", "changes the way we see our street", "stays when everything else moves",
]
TALK_ENDINGS = [
    "and that is worth remembering today.", "even when nobody is watching.", "so keep planting and keep watering.",
    "because the harvest is not ours to rush.", "and that changes how we treat each other.",
    "which is why we keep showing up.", "and the story is still being written.", "so do not give up on it.",
    "and that is where we will spend our time.", "even on the hardest Monday morning.",
]
TALK = None  # marker: block() makes a fresh talking line for each segment
SHORT_TALK = ["Yes.", "Right.", "Okay, so.", "Mm-hmm."]
SONG = [
    "♪ Morning light is breaking over every hill ♪",
    "♪ Sing it out, sing it out, the night is gone ♪",
    "[Music]",
    "(singing)",
]
LYRICS = ["Holy holy holy is the Lord", "Holy holy holy is the Lord", "Worthy worthy worthy is the Lamb"]
START_CUES = [
    "If you have your Bibles, turn with me to Romans 8:28.",
    "Open your Bibles to the book of James, chapter one.",
    "Our text this morning comes from Psalm 23.",
    "Today we continue in our series on the Gospel of Mark.",
    "Our Scripture reading this morning is from Isaiah chapter forty, verses twenty-eight through thirty-one.",
    "Let's read together from Philippians 4:6-7.",
]
END_CUES = [
    "As we close, take this one thing home with you.",
    "In closing, remember that he is faithful.",
    "If you would like to pray with someone, our team will be at the front.",
    "Come forward if you want to respond to the Lord this morning.",
    "Please stand and sing our closing hymn.",
    "May the Lord bless you and keep you. Go in peace.",
    "Receive the benediction.",
]
PRAYERS = [
    "Let us pray. Heavenly Father, open our ears to your word.",
    "Let's pray. Lord, thank you for this morning.",
    "Please bow your heads with me.",
    "In Jesus' name, amen.",
    "Amen.",
]
OTHER = [
    "A few announcements this week: the potluck is next Sunday after the service.",
    "Sign-up sheets are on the table at the back, and the bulletin has the details.",
    "We will now receive the morning offering.",
]


def python_text_classes():
    """Ranges of non-ASCII code points by class, as Python 3.11's ``re`` sees them."""
    word, decimal, space = re.compile(r"\w"), re.compile(r"\d"), re.compile(r"\s")
    letters = [(chr(c), re.compile(chr(c), re.IGNORECASE)) for c in range(ord("a"), ord("z") + 1)]
    classes = {"word": [], "decimal": [], "space": []}
    letter_matches = []

    def add(name, cp):
        ranges = classes[name]
        if ranges and ranges[-1][1] == cp - 1:
            ranges[-1][1] = cp
        else:
            ranges.append([cp, cp])

    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        ch = chr(cp)
        if word.fullmatch(ch):
            add("word", cp)
        if decimal.fullmatch(ch):
            add("decimal", cp)
            if unicodedata.decimal(ch) != int(ch):
                raise SystemExit(f"decimal value of U+{cp:04X} disagrees")
        if space.fullmatch(ch):
            add("space", cp)
        for letter, rx in letters:
            if cp >= 0x80 and rx.fullmatch(ch):
                letter_matches.append([cp, letter])
    return dict(description="Python 3.11 re: inclusive ranges of code points that match \\w, \\d and \\s in a "
                            "str pattern, and the non-ASCII code points that an ASCII letter matches with "
                            "IGNORECASE.",
                unicode_version=unicodedata.unidata_version, **classes, ignorecase_letters=letter_matches)


def _outcome(fn, *args):
    try:
        return dict(result=fn(*args))
    except Exception as error:  # noqa: BLE001 - the error is the golden value
        return dict(error=type(error).__name__)


def _reference_texts(rng: random.Random):
    texts = []
    for _ in range(500):
        parts = []
        for _ in range(rng.randint(1, 4)):
            if rng.random() < 0.3:
                parts.append(rng.choice(_NOISE) + " ")
            if rng.random() < 0.4:
                parts.append(rng.choice(_ORDINALS))
            parts.append(rng.choice(_BOOKS))
            for _ in range(rng.randint(0, 4)):
                parts.append(rng.choice(_JOINERS))
                parts.append(rng.choice(_NUMBERS))
            if rng.random() < 0.3:
                parts.append(rng.choice(_NOISE))
            parts.append(rng.choice([" ", ". ", ", ", " and ", ";", ""]))
        texts.append("".join(parts))
    return list(dict.fromkeys(texts))


def _cue_texts(rng: random.Random):
    texts = list(_CUE_PHRASES)
    for _ in range(500):
        parts = []
        for _ in range(rng.randint(1, 5)):
            parts.append(rng.choice(_CUE_PHRASES) if rng.random() < 0.5 else rng.choice(_CUE_NOISE))
            parts.append(rng.choice([" ", "", ", ", ". ", "  "]))
        text = "".join(parts)
        if rng.random() < 0.2:
            text = text.upper() if rng.random() < 0.5 else text.title()
        texts.append(text)
    return list(dict.fromkeys(texts))


class _Service:
    """Lays out lines one after another, like a speech model's segments."""

    def __init__(self, rng: random.Random):
        self.rng, self.t, self.segments = rng, 0.0, []

    def gap(self, seconds):
        self.t += seconds

    def line(self, text, length=None):
        length = length if length is not None else self.rng.choice([4.0, 5.25, 6.0, 7.5, 8.2, 9.9, 11.5])
        self.segments.append((self.t, self.t + length, text))
        self.t += length + self.rng.choice([0.2, 0.4, 0.5, 1.0, 1.3])

    def talk(self):
        rng = self.rng
        return f"{rng.choice(TALK_OPENINGS)} {rng.choice(TALK_MIDDLES)} {rng.choice(TALK_ENDINGS)}"

    def block(self, lines, seconds, length=None):
        end = self.t + seconds
        i = 0
        while self.t < end:
            self.line(self.talk() if lines is TALK else lines[i % len(lines)], length)
            i += 1


def _segment_list(service):
    return [dict(start=s, end=e, text=t) for s, e, t in service.segments]


def _scenarios(rng: random.Random):
    """(name, duration, segments, max_candidates) for propose and analyze."""
    out = []

    def add(name, service, duration, max_candidates=3):
        out.append((name, duration, _segment_list(service) if isinstance(service, _Service) else service,
                    max_candidates))

    # The legacy unit test (tests/test_detector.py), as data.
    legacy = [(30.0, 60.0, "Announcements this week: Wednesday prayer meeting."),
              (120.0, 240.0, "♪ Singing praises to the Lord ♪"),
              (300.0, 310.0, "Let's pray. Lord, bless this message."),
              (315.0, 330.0, "Turn with me in your Bibles to Romans 8.")]
    legacy += [(float(t), float(t + 22), "Preaching the gospel of grace with faithfulness and clarity to everyone "
                "present today.") for t in range(330, 2100, 25)]
    legacy += [(2105.0, 2130.0, "In Jesus' name, Amen. As we close today, go in peace."),
               (2160.0, 2200.0, "♪ Final hymn singing ♪")]
    add("legacy test_propose_boundaries", [dict(start=s, end=e, text=t) for s, e, t in legacy], 2400.0)

    # The legacy structure tests that JSON can hold.
    add("legacy test_continuity_is_not_double_counted",
        [dict(start=0, end=90, text="ordinary words"), dict(start=0, end=90, text="other words")], 90)
    texts = ["Announcements next Sunday", "Let us pray", "Scripture reading from John 3:16", "Open your Bibles",
             "Come forward", "Go in peace", "[Music]"]
    add("legacy test_cues_all_categories",
        [dict(start=i * 30, end=(i + 1) * 30, text=t) for i, t in enumerate(texts)], 210)
    add("legacy test_overlap_and_gaps_are_honest, without the NaN line",
        [dict(start=0, end=30, text="Let us pray. [Music]"), dict(start=10, end=25, text="Heavenly Father"),
         dict(start=-1, end=10, text="announcements")], 65)

    def typical(s, talk_minutes, *, start_cue=True, end_cue=True, prayer=True, music_before=True,
                music_after=True, tail=120.0):
        s.block(OTHER, 60)
        if music_before:
            s.block(SONG, 150)
        if prayer:
            s.line(PRAYERS[0])
        if start_cue:
            s.line(rng.choice(START_CUES))
        s.block(TALK, talk_minutes * 60)
        if end_cue:
            s.line(rng.choice(END_CUES))
            s.line(PRAYERS[3])
        if music_after:
            s.block(SONG, 90)
        s.block(OTHER[:1], tail)

    s = _Service(rng)
    typical(s, 25)
    add("typical service", s, s.t + 30)

    s = _Service(rng)
    typical(s, 22, start_cue=False, end_cue=False, prayer=False, music_before=False, music_after=False)
    add("no cues at all", s, s.t + 5)

    s = _Service(rng)
    typical(s, 80)
    add("unusually long talking", s, s.t + 10)

    s = _Service(rng)
    typical(s, 11, music_after=False)
    add("short sermon, just over ten minutes", s, s.t + 10)

    s = _Service(rng)
    s.block(TALK, 9 * 60)
    add("only nine minutes of talking", s, s.t)

    # Two runs of similar length: ambiguity lowers confidence; sort ties.
    s = _Service(rng)
    s.block(SONG, 120)
    s.line(START_CUES[0])
    s.block(TALK, 20 * 60)
    s.line(END_CUES[0])
    s.block(SONG, 200)
    s.line(START_CUES[2])
    s.block(TALK, 18 * 60)
    s.line(END_CUES[4])
    s.block(SONG, 100)
    add("two similar runs", s, s.t)

    # Four long runs: only the best three are kept, or one.
    s = _Service(rng)
    for minutes in (12, 16, 14, 11):
        s.block(SONG, 150)
        s.block(TALK, minutes * 60)
    add("four runs, three candidates", s, s.t + 30)
    add("four runs, one candidate", s, s.t + 30, 1)

    # The sermon runs to the very end of the recording.
    s = _Service(rng)
    s.block(SONG, 120)
    s.line(START_CUES[1])
    s.block(TALK, 20 * 60)
    s.line(END_CUES[0])
    s.line(PRAYERS[4])
    add("sermon to the end of the recording", s, s.segments[-1][1])
    add("sermon to the end, recording a little longer", s, s.segments[-1][1] + 0.6)
    # The recogniser reports the last line ending after the recording does
    # (1.1.1 proposes an end past the recording; the rebuild clamps it).
    overshoot = _segment_list(s)
    overshoot[-1] = dict(overshoot[-1], end=overshoot[-1]["end"] + 3.0)
    add("last line ends after the recording", overshoot, s.segments[-1][1])
    late = _segment_list(s) + [dict(start=s.segments[-1][1] + 1.0, end=s.segments[-1][1] + 4.0,
                                    text="Go in peace.")]
    add("a line starts after the recording ends", late, s.segments[-1][1])

    # Song-like repeated lines in the middle of talking break the run.
    s = _Service(rng)
    s.block(TALK, 12 * 60)
    s.block(LYRICS, 120)
    s.block(TALK, 13 * 60)
    add("repeated lines like a song", s, s.t)

    # Sparse but wordy windows still count as talking; short sparse lines do not.
    s = _Service(rng)
    s.block(SONG, 60)
    for i in range(50):
        s.line(s.talk(), 2.0)
        s.gap(25.0)
    s.block(SHORT_TALK, 300, 1.0)
    add("sparse lines with many words", s, s.t)

    # Many notes inside the sermon: only six are kept as evidence.
    s = _Service(rng)
    s.block(SONG, 100)
    s.line(START_CUES[4])
    for i in range(24):
        s.block(TALK, 50)
        s.line([PRAYERS[1], OTHER[2], "As Romans 5:8 says, while we were still sinners.", "♪"][i % 4], 3.0)
    s.line(END_CUES[3])
    add("many notes inside the sermon", s, s.t + 40)

    # Several end cues in one line, and on one time: the first wins.
    s = _Service(rng)
    s.block(SONG, 100)
    s.line(START_CUES[3])
    s.block(TALK, 15 * 60)
    s.line("Amen. As we close, receive the benediction. Go in peace.")
    s.segments.append((s.t, s.t + 4, "In closing, amen."))
    s.segments.append((s.t, s.t + 6, "Let us pray."))
    s.t += 7
    add("several end cues at one time", s, s.t + 20)

    # Times with float drift and rounding ties, given out of order and overlapping.
    s = _Service(rng)
    s.block(SONG, 90)
    s.segments.append((300.005, 302.125, "Let's pray."))
    s.segments.append((302.375, 305.0, START_CUES[5]))
    s.t = 305.0
    s.block(TALK, 18 * 60)
    s.segments.append((s.t + 0.1, s.t + 3.335, END_CUES[2]))
    s.segments.append((s.t + 0.2, s.t + 3.0 + 0.1 + 0.2, "Amen."))
    drift = [dict(start=st + 0.1 + 0.2 - 0.3, end=en + 0.1 + 0.2 - 0.3, text=t) for st, en, t in s.segments]
    rng.shuffle(drift)
    add("float drift, ties and unsorted lines", drift, s.t + 30.0 / 7)

    add("no lines", [], 1800.0)
    add("tiny recording", [dict(start=0.0, end=1.5, text="Hello.")], 2.0)

    # Random services: blocks of songs, talks, prayers and notices.
    for n in range(10):
        s = _Service(rng)
        for _ in range(rng.randint(4, 9)):
            kind = rng.choice(["song", "talk", "talk", "prayer", "other", "silence", "start", "end"])
            if kind == "song":
                s.block(SONG if rng.random() < 0.7 else LYRICS, rng.choice([60, 150, 240]))
            elif kind == "talk":
                s.block(TALK, rng.choice([120, 300, 660, 900, 1500, 2400]), rng.choice([None, 12.0]))
            elif kind == "prayer":
                s.line(rng.choice(PRAYERS))
            elif kind == "other":
                s.block(OTHER, rng.choice([30, 90]))
            elif kind == "silence":
                s.gap(rng.choice([15.0, 45.0, 100.0]))
            elif kind == "start":
                s.line(rng.choice(START_CUES))
            else:
                s.line(rng.choice(END_CUES))
        duration = round(s.t + rng.choice([0.0, 0.25, 7.5, 61.0]), 3)
        add(f"random service {n + 1}", s, duration, rng.choice([1, 2, 3, 3, 3]))
    return out


def text_analysis_cases(L):
    rng = random.Random(SEED)

    def refs(text):
        return [dict(start=r.start, end=r.end, text=r.text, book=r.book, chapter=r.chapter, verse=r.verse,
                     label=r.label) for r in L.bibleref.find_references(text)]

    references = [dict(text=t, **_outcome(refs, t)) for t in _reference_texts(rng)]
    cue_texts = _cue_texts(rng)
    cue_segments = [dict(start=float(i * 7) + (0.5 if i % 3 else 0.0), end=float(i * 7 + 5), text=t)
                    for i, t in enumerate(cue_texts)]

    def cues(segments):
        found = L.detector.find_cues([L.transcriber.Segment.from_dict(s) for s in segments])
        return [c.to_dict() for c in found]

    # One line per case, so a line that makes 1.1.1 raise hides no other line.
    cue_cases = [dict(segments=[s], **_outcome(cues, [s])) for s in cue_segments]

    services = []
    for name, duration, segments, max_candidates in _scenarios(rng):
        if not all(math.isfinite(v) for s in segments for v in (s["start"], s["end"])):
            raise SystemExit(f"{name}: JSON cannot hold this case")
        segs = [L.transcriber.Segment.from_dict(s) for s in segments]
        services.append(dict(
            name=name, duration=duration, max_candidates=max_candidates, segments=segments,
            proposals=_outcome(lambda: [p.to_dict() for p in L.detector.propose(segs, duration, max_candidates)]),
            regions=_outcome(lambda: [r.to_dict() for r in L.structure.analyze(segs, duration)]),
        ))
    return dict(description="core/bibleref.py find_references, core/detector.py find_cues and propose, and "
                            "core/structure.py analyze over synthetic lines and services (seed "
                            f"{SEED}). Each outcome is {{\"result\": ...}} or {{\"error\": exception type}}. "
                            "Offsets are Python string indices (code points).",
                references=references, cues=cue_cases, services=services)
