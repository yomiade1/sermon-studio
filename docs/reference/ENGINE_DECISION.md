# Speech engine decision (P1-06)

**Decision: whisper.cpp through `whisper-rs`, with the "small" model at 8 bits (`ggml-small-q8_0`), behind the `Recognizer` trait in `crates/ss-speech`. Chunks are joined by word times, not by 1.1.1's segment rule.** CTranslate2 is not kept.

**Accepted by the owner, 2026-11-29** (phase 1 gate, item 4). The Windows rerun (section 6) is deferred to Phase 2. It will measure the speed on the owner's own computers and the graphics-card numbers, and it will be done once the shipped build is portable.

## 1. Why

On 189 minutes of freely licensed sermon recordings, measured here on the processor:

- **Accuracy is the same or better.** whisper.cpp heard 2.5% of words wrong. CTranslate2 (1.1.1's engine and settings) heard 3.3% wrong. With the join fixed for both, CTranslate2 got 3.0%. Leaving out the one recording where CTranslate2 skipped passages, the two are within 0.7 of a point of each other on every recording (table 2).
- **It does not skip whole passages.** CTranslate2 (through faster-whisper) left out 11 runs of speech away from any chunk join, 169 words in all. The worst was on the echo-and-noise recording: two passages of 58 and 34 words gone. whisper.cpp had 3 such runs, 21 words.
- **The chunk-join bug is in the join rule, not in the engine.** With 1.1.1's rule (`core/chunks.py:37`), both engines drop or double words where 5-minute chunks meet. Near joins, 7.3% to 7.7% of words were wrong, against 2.4% to 3.0% elsewhere. There were 11 to 12 runs of 3 or more words lost or repeated; the worst was 19 words heard twice, at 10 minutes into the service. With the word-time join, those runs drop to 0 to 2, and the error rate near joins falls to 2.1% to 3.2%.
- **It uses about half the memory and half the disk.** The peak working set was 0.9 to 1.1 GB, against 1.4 to 1.8 GB. The model is 264 MB, against 486 MB. The engine adds about 2 MB to the program. CTranslate2 needs a Python stack of about 400 MB (section 4.4).
- **It fits the plan.** It is native code in the Rust core, with no Python, no helper process and no second runtime to sign, update or audit. It runs on a graphics card through Vulkan (any maker) or CUDA, chosen at build time.

**The cost is speed on the processor.** whisper.cpp took 0.30 of the recording's length, and CTranslate2 took 0.21. For a 90-minute service on this 4-core test machine, that is about 27 minutes against 19. PLAN section 8 sets one pass over the service and no second pass for the sermon. 1.1.1 makes two passes, so the rebuild is still quicker overall than 1.1.1 is today, even on the processor alone. The graphics-card build and the owner's rerun (section 6) decide how much faster it gets.

## 2. Numbers

Measured on 2026-11-29 on a Linux cloud machine: Intel Xeon at 2.1 GHz, 4 cores (AVX-512 with VNNI), 15 GB of memory, and no graphics card. Both engines used 4 threads, beam search with 5 beams, English, and voice-activity detection on. The models were "small" (1.1.1's size) and "base" (one size down). RTF is recognition time divided by recording length; lower is faster.

### Table 1. All recordings (9 recordings, 189 minutes, 29,757 reference words)

| Configuration | WER | vs 1.1.1 output | WER near joins | WER elsewhere | 3+ word drops or doubles near joins (words) | elsewhere (words) | RTF | Load s | Peak MiB | Model MB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1.1.1 as it is**: CTranslate2 small int8, 1.1.1's join | 3.3% | — | 7.7% | 3.0% | 12 (94) | 9 (124) | 0.209 | 0.9 | 1663 | 486 |
| CTranslate2 small int8, word-time join | 3.0% | 1.3% | 2.1% | 3.1% | 0 (0) | 11 (169) | 0.213 | 0.9 | 1834 | 486 |
| **whisper.cpp small q8_0, word-time join (chosen)** | **2.5%** | 1.9% | 3.2% | 2.4% | 2 (6) | 3 (21) | 0.297 | 0.6 | 1115 | 264 |
| whisper.cpp small q8_0, 1.1.1's join | 2.7% | 1.8% | 7.3% | 2.4% | 11 (90) | 3 (21) | 0.297 | 0.6 | 1115 | 264 |
| CTranslate2 base int8, 1.1.1's join (one size down) | 4.7% | 4.0% | 9.6% | 4.4% | 14 (100) | 4 (28) | 0.094 | 0.4 | 996 | 148 |
| whisper.cpp base q8_0, word-time join (one size down) | 4.4% | 3.9% | 5.6% | 4.3% | 3 (9) | 5 (41) | 0.103 | 0.6 | 757 | 82 |

- **WER** is the word error rate against the reference text: substitutions, deletions and insertions, divided by the number of reference words.
- **vs 1.1.1 output** is the same measure with 1.1.1's own output as the reference: how far the words move from what volunteers get today.
- **Near joins** means within 10 seconds of a 5-minute chunk join. The corpus has 33 joins.
- **Peak MiB** is the whole process's peak memory, measured from outside (`wait4` on Linux, `PeakWorkingSetSize` on Windows). For whisper.cpp it includes a brief second copy of the model while it is checked and loaded (section 5).
- **Load s** includes checking the model's SHA-256.

### Table 2. Word error rate by recording

| Recording | Minutes | 1.1.1 (CT2 small) | CT2 small, word join | whisper.cpp small q8_0, word join | CT2 base | whisper.cpp base q8_0 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| wesley-omnipresence | 14.9 | 2.7% | 2.4% | 2.8% | 4.2% | 3.8% |
| wesley-knowing-christ | 13.5 | 4.4% | 4.6% | 3.9% | 8.0% | 7.8% |
| wesley-worldly-folly | 15.0 | 4.0% | 4.3% | 3.6% | 8.2% | 7.7% |
| wesley-living-without-god | 17.2 | 2.8% | 2.1% | 2.5% | 4.0% | 3.5% |
| wesley-mourning | 15.7 | 1.8% | 1.0% | 1.0% | 2.3% | 2.0% |
| wesley-corrupting | 15.9 | 2.1% | 1.1% | 1.0% | 2.6% | 1.9% |
| wesley-reproving | 17.1 | 3.6% | 3.0% | 3.4% | 5.5% | 5.8% |
| moody-adoration | 9.9 | 9.2% | 8.8% | 2.3% | 4.7% | 4.2% |
| service-70min | 69.7 | 2.7% | 2.7% | 2.2% | 4.2% | 3.8% |
| RTF (all) | | 0.209 | 0.213 | 0.297 | 0.094 | 0.103 |

### Table 3. One size up, and full precision (two recordings only)

| Configuration | WER wesley-knowing-christ | WER moody-adoration | RTF | Peak MiB | Model MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| whisper.cpp small q8_0 | 3.9% | 2.3% | 0.297 | 889 | 264 |
| whisper.cpp small f16 | 3.9% | 2.3% | 0.411 | 1102 | 488 |
| whisper.cpp medium q5_0 | 2.7% | 2.1% | 1.015 | 1519 | 539 |
| CTranslate2 small int8 (1.1.1) | 4.4% | 9.2% | 0.217 | 1450 | 486 |

RTF here is the mean of the two recordings. Full precision heard exactly the same words as 8-bit and was 40% slower, so 8-bit is kept. Medium was better on the Filipino-English reader (2.7% against 3.9%) but about 3.4 times slower; it is worth offering as "Most accurate" where a graphics card is present, once the owner's rerun shows its speed there.

## 3. The corpus

The owner decided on 2026-11-29 to use freely licensed public recordings, not real services. The corpus has 9 recordings, 189 minutes in all, by 9 readers, with 4 kinds of sound. The readings are LibriVox recordings of 18th- and 19th-century sermons. LibriVox puts all its recordings in the public domain. Each reading was checked against the edition it was read from. The audio is trimmed to the read text: the LibriVox announcements and the "end of section" lines are cut off.

| Recording | Reader | Minutes | Sound | Reference text |
| --- | --- | ---: | --- | --- |
| Wesley, *On the Omnipresence of God* | Andrea Rovny (female, US) | 14.9 | as recorded | CCEL, Wesley's *Sermons* (the text LibriVox read) |
| Wesley, *On Knowing Christ after the Flesh* | Avielh Tolentino (male, Filipino English) | 13.5 | as recorded | CCEL |
| Wesley, *On Worldly Folly* | laurencetrask (male, US) | 15.0 | **hall echo added** | CCEL |
| Wesley, *On Living Without God* | AlvinJPrice (male, US) | 17.2 | as recorded | CCEL |
| Wesley, *On Mourning for the Dead* | TriciaG (female, US) | 15.7 | **organ music underneath**, about 16 dB below | CCEL |
| Wesley, *On Corrupting the Word of God* | Bob Scott (male, US) | 15.9 | **room noise and mains hum added**, about 13 dB below | CCEL |
| Wesley, *The Duty of Reproving Our Neighbour* | KHand (female) | 17.1 | as recorded | CCEL |
| Moody, *Prevailing Prayer*, ch. 2, "Adoration" | MaryAnn (female, US) | 9.9 | **room echo and light noise added** | Project Gutenberg #61883 |
| **Made-up 70-minute service** | MaryAnn, then dexter (male) | 69.7 | organ prelude, a teaching (Moody ch. 1), organ, a sermon in two parts (Edwards, *Sinners in the Hands of an Angry God*), organ postlude; room echo and light noise throughout | Gutenberg #61883 and CCEL, Edwards's *Select Sermons* |

The long service tests chunk joins: 13 joins, with music, and with a change of reader. The organ is *3 hymn improvisations live in recital*, by Anthony Mark LaMort, under CC0 1.0. The noise and hum are made by FFmpeg's own noise and sine sources with a fixed seed, so we own them and they are CC0. The echo is FFmpeg's `aecho` filter. All of this is mixed in on purpose, to sound like a service, and `corpus.json` records every step.

Every source URL, licence, size and SHA-256 is in [`tools/bench/speech/corpus.json`](../../tools/bench/speech/corpus.json), along with the trim times, the text markers and the mixing. The fetch script refuses any file whose hash does not match. Recordings, texts and models are kept outside the repository. Licences:

- **LibriVox audio** (archive.org items `sermons3to5series_1511_librivox`, `sermonssecondseries_1503_librivox`, `prevailingprayer_2011_librivox`, `select_sermons_edwards_0911_librivox`): public domain. archive.org marks them CC0 1.0, Public Domain Mark 1.0, or "public domain".
- **Wesley and Edwards texts**: CCEL electronic editions of public-domain works. The CCEL metadata says `DC.Rights: Public Domain`. These are the texts LibriVox names as its source.
- **Moody text**: Project Gutenberg eBook #61883, which is public domain in the USA. It was fetched from the PGLAF mirror (`gutenberg.pglaf.org`), because www.gutenberg.org answered "down for maintenance" (HTTP 503) that day. It was not blocked; the site was down.
- **Organ**: CC0 1.0.
- **Models**: MIT. The ggml files are from `huggingface.co/ggerganov/whisper.cpp` at a pinned revision, and Systran's faster-whisper conversions are from `huggingface.co/Systran/*` at pinned revisions.

The reference texts are not perfect transcripts. Readers skip footnotes, read headings and sometimes change a word, and the 18th-century spelling and punctuation differ from what an engine writes. Both engines are scored against the same text with the same normaliser, so the comparison between them is fair. The absolute error rates are a little higher than true errors.

## 4. Method

### 4.1 What ran

- **CTranslate2, as 1.1.1 runs it.** faster-whisper 1.2.1 and CTranslate2 4.8.4, in a fresh Python 3.11 environment made from 1.1.1's pins. The runner is [`tools/bench/speech/ct2_helper.py`](../../tools/bench/speech/ct2_helper.py). In the 1.1.1 configuration it imports 1.1.1's own `transcribe_chunks` and `transcribe_samples` (`core/chunks.py`, `core/transcriber.py`, read-only), so the output is what 1.1.1 produces: model small, int8, English, beam 5, VAD on, 300-second chunks each read with 5 seconds either side, joined by 1.1.1's midpoint rule.
- **CTranslate2 with word times**: the same engine and settings with `word_timestamps=True`, each chunk recognised on its own, joined by word times.
- **whisper.cpp**: whisper.cpp 1.8.3 through `whisper-rs` 0.16.0, through the real adapter in `crates/ss-speech` (`WhisperRecognizer`, run by the `whisper_bench` example). It uses the same chunks, beam 5, English, no carried context between chunks (as 1.1.1), and voice-activity detection with Silero 6.2.0 (ggml), using faster-whisper's default settings (threshold 0.5, 2 s of silence ends speech, 0.4 s padding).
- **One size down** ("base") for both engines. **Small at full precision** and **one size up** ("medium", 5-bit) for whisper.cpp only, on two recordings.

### 4.2 The word-time join

The rule is in `bench.py`, `merge_words`. Each 5-minute chunk is recognised with 5 seconds of overlap either side. In each 10-second overlap, the join is cut at the longest pause between the earlier chunk's words. Words before the cut come from the earlier chunk, and words after it from the later one, each word placed by its own midpoint. Nothing is merged by text, so a phrase the preacher really repeats is kept. This is what REVIEW.md asks for ("cut at silences and merge by word times"). The pipeline package (Phase 2) will implement it in Rust; the benchmark shows the rule works with both engines.

### 4.3 Normaliser and scoring

The normaliser is the same for the references and for every engine (`bench.py`, `normalise`):

1. Lower case, with curly quotes straightened.
2. Apostrophes removed (god's becomes gods).
3. Hyphens, dashes, slashes and colons split words. All other punctuation is removed.
4. Digits read out: years as pairs (1741 becomes seventeen forty one), ordinals (19th becomes nineteenth), and other numbers as cardinals (23:24 becomes twenty three twenty four).
5. A short list of British-to-American spellings (neighbour becomes neighbor) and split compounds (cannot becomes can not, every one).

Nothing else changes.

Alignment is word-level Levenshtein distance. It is anchored on exact matching runs (`difflib`, no junk heuristic) and solved exactly between them. Errors near joins are found by giving every aligned word the time of the recognised word next to it.

### 4.4 Sizes

- whisper.cpp and ggml compiled into the `whisper_bench` program: **2.0 MB** in total (release, stripped).
- CTranslate2 as 1.1.1 ships it: **about 398 MB** of Python packages (ctranslate2, onnxruntime, PyAV, numpy, tokenizers and huggingface-hub, measured from the Linux wheels), plus Python itself.
- A Rust binding to CTranslate2 would avoid Python but would still bring CTranslate2's own native libraries. That was not measured.

## 5. What the adapter does and what was found on the way

The [`Recognizer`](../../crates/ss-speech/src/recognizer.rs) trait has four parts:

- `load`: check the model's hash, then load it.
- `transcribe`: recognise a sample range and return segments with every word's start, end and probability.
- cancellation, through a `CancelFlag` that another thread sets.
- `device`: report whether recognition runs on the processor (with the thread count) or on a graphics card (with the backend and index).

`WhisperRecognizer` is the whisper.cpp engine behind it (feature `whisper`).

- **Models are trust anchors.** The SHA-256 and size of every accepted model are compiled into [`models.rs`](../../crates/ss-speech/src/models.rs). The file is read once, hashed, and loaded from those same bytes, so it cannot change between the check and the load. A changed or missing file is refused with a message a volunteer can act on. The voice-activity model can only be loaded from a path, so it is hashed just before it is loaded.
- **whisper-rs 0.16.0 has a bug in `set_abort_callback_safe`.** The closure is stored as `Box<dyn FnMut() -> bool>`, but the trampoline reads it as the closure's own type. With an ordinary closure, whisper.cpp aborts at random ("failed to encode", `GenericError(-6)`). Before this was found it cost 3 to 30 times the speed in early tests. The adapter passes a closure that already is a `Box<dyn FnMut() -> bool>`, which makes the types match, without `unsafe`. Cancelling in the middle of a run is covered by the smoke test. This should be reported upstream.
- **whisper.cpp's own voice-activity option maps segment times but not word times** (`whisper_full_get_token_data_from_state` returns times in the shortened audio). The adapter runs the voice-activity model itself, joins the speech, and maps every word time back ([`speech_map.rs`](../../crates/ss-speech/src/speech_map.rs)). The smoke test checks that times stay in recording time.
- **Flash attention** made no difference on this processor (36 s against 41 s on the same 2 minutes; within noise). It stays off by default and can be switched on per load. It may help on a graphics card.
- **OpenMP** (`whisper-rs/openmp`) was no faster here and broke voice-activity detection. It stays off.

## 6. What was measured here, and what the owner must rerun on Windows

| | Measured here | Owner's rerun |
| --- | --- | --- |
| Accuracy, joins, memory, sizes | Yes, Linux on a processor | Optional; the result should not change |
| Speed on the processor | Yes, on an AVX-512 server core with `-march=native` | **Yes**: on a real church laptop, with the shipping build (see risks) |
| Speed on a graphics card | **No**: there is none here | **Yes** |
| Windows build of whisper.cpp | Through CI only (MSVC, smoke test) | Yes, as part of the rerun |

**The rerun is one command,** from the repository root in Git Bash or PowerShell, with Rust, Python 3, `uv` and FFmpeg on `PATH`, the 1.1.1 repository checked out, and about 10 GB free:

```bash
python tools/bench/speech/bench.py all --dir C:\speech-bench --legacy-repo C:\path\to\sermon-project --gpu
```

This fetches and checks everything, makes the 1.1.1 venv, builds the whisper.cpp runner for the processor and with Vulkan, runs every configuration, and writes `results.md` and `results.json`. On a computer without a graphics card, leave out `--gpu`.

`--gpu` adds two configurations:

- **CTranslate2 on CUDA (float16).** This needs an NVIDIA card. CTranslate2's Windows wheel also needs cuBLAS and cuDNN for CUDA 12 on `PATH` (for example `uv pip install nvidia-cublas-cu12 nvidia-cudnn-cu12` in the venv).
- **whisper.cpp with Vulkan.** This needs the Vulkan SDK at build time (`VULKAN_SDK` set). It runs on NVIDIA, AMD and Intel cards.

The program for each configuration reports which device it used. A run of every configuration takes about 3 to 4 hours on a 4-core laptop's processor; `--configs ct2-small-legacy,wcpp-small-q8` takes about half that.

## 7. Risks

1. **Processor speed is about 45% slower than CTranslate2.** The mitigations are the graphics card, one pass instead of two (PLAN section 8), and keeping the model loaded. If the owner's rerun shows that a typical church laptop with no usable graphics card is too slow, the fallbacks are base q8_0 or greedy decoding. Base q8_0 runs at 0.10 of real time here, as fast as CTranslate2 base, but hears 4.4% of words wrong instead of 2.5% (table 1). Each would need its own accuracy check. CTranslate2 would come back only as a last resort, as a separate helper.
2. **The CPU build here used `-march=native`** (the whisper-rs-sys default, `GGML_NATIVE=ON`). The shipped build must run on any x86-64 processor. Phase 2 must build with `GGML_NATIVE=OFF` and ggml's per-processor variants (`GGML_CPU_ALL_VARIANTS` with dynamic backends), or with a fixed AVX2 baseline, and time it again. The owner's rerun builds with the same default, so it measures the best case on that laptop.
3. **Bindings quality.** whisper-rs is a small project; the abort bug above shows it. Its `WhisperVadContext::new` and `set_initial_prompt` panic on a NUL character (the adapter removes NULs first) and leak a few bytes per call. All `unsafe` stays inside whisper-rs; `ss-speech` keeps `#![forbid(unsafe_code)]`. The fallback is to fork or vendor the bindings.
4. **Licence.** `whisper-rs` and `whisper-rs-sys` are under the Unlicense (a public-domain dedication), and whisper.cpp is MIT. `deny.toml` allows the Unlicense for those two crates only.
5. **Word times from token timestamps are rough** (whisper.cpp's `token_timestamps`, not cross-attention alignment). They were good enough for the join, but the word-highlight feature may want DTW timestamps (`DtwParameters`), which whisper-rs marks experimental and which cannot be used with flash attention. Measure this before the editor relies on word times.
6. **Words move a little for volunteers.** 1.9% of words differ from 1.1.1's output (CTranslate2 with the new join: 1.3%). That is about the same as either engine's own error rate, so it is mostly noise. The words as first recognised are always kept, so nothing a person edited is replaced. Old projects keep their recognised text; only new recognition uses the new engine.
7. **Model memory at load.** The model's bytes are held in memory while it is checked and loaded (264 MB for small q8_0), then released. This is within the budget (PLAN section 8 excludes the speech model).
8. **The corpus is read aloud, not preached.** Read speech is cleaner than a live sermon: there is no congregation, no microphone handling and no wandering off the text, and the added noise is only an imitation. The owner's own services may show larger gaps either way. If the owner can run the benchmark privately on a few real services (kept off the repository), `bench.py` takes any recording with a reference text.
9. **CCEL's text files can be regenerated.** If their hash changes, `fetch.py` stops with a clear error. Then the text needs checking and re-pinning with `--pin`.

## 8. Files

- [`crates/ss-speech/`](../../crates/ss-speech/): the `Recognizer` trait, pinned models, the speech-joining map, the word builder, and `WhisperRecognizer` (feature `whisper`). Also the smoke test (`tests/smoke.rs`, run in CI by `tests/smoke.sh` on Linux and Windows) and the benchmark runner (`examples/whisper_bench.rs`).
- [`tools/bench/speech/`](../../tools/bench/speech/): `corpus.json` (sources, licences, hashes, trims), `fetch.py`, `bench.py` (run and score) and `ct2_helper.py`.
