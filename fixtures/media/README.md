# Fixture recordings

Small synthetic recordings for tests, and the timed lines that stand in for what a speech model would hear in them. Nothing here is a real recording, and no real church, person or transcript is used.

| File | Length | Format | Content |
| --- | --- | --- | --- |
| `service-a.flac` | 30:00 | FLAC, mono, 8 kHz, 16-bit | Tones and digital silence laid out like a service |
| `service-a.segments.json` | | JSON | 162 timed lines: songs, welcome, Scripture, prayer, a sermon, closing prayer, song, benediction |
| `service-b.flac` | 35:00 | FLAC, mono, 8 kHz, 16-bit | Tones and digital silence: songs, a teaching time, a sermon |
| `service-b.segments.json` | | JSON | 115 timed lines, with non-ASCII text and an `[inaudible]` marker |
| `short-clip.wav` | 0:06 | WAV, mono, 8 kHz, 16-bit | A tone and silence |
| `short-clip.segments.json` | | JSON | 2 timed lines |
| `speech-clip.flac` | about 0:07 | FLAC, mono, 16 kHz, 16-bit | Two spoken sentences synthesised by espeak-ng |
| `speech-clip.segments.json` | | JSON | The two sentences, timed from the generated audio |

The segment files are lists of `{start, end, text}` in seconds, with a leading space on each line as the legacy speech engine gives it.

## Where they come from

All of them are made by [`tools/capture-golden/make_inputs.py`](../../tools/capture-golden/make_inputs.py) from the timelines and text in [`tools/capture-golden/fixture_defs.py`](../../tools/capture-golden/fixture_defs.py):

```bash
python tools/capture-golden/make_inputs.py   # needs numpy, ffmpeg and espeak-ng on PATH
```

- **Tones and silence** are drawn with numpy: in a song, a 0.5 s 440 Hz tone every 5 s; in speech, a 0.5 s 220 Hz tone at the start of each line; silence elsewhere. They give the waveform and loudness steps something to measure. They are not speech, so a real recogniser hears nothing useful in `service-a`, `service-b` or `short-clip`.
- **FLAC encoding** uses FFmpeg 6.1.1 (Ubuntu 24.04) with metadata stripped and bit-exact flags.
- **Speech** in `speech-clip.flac` is synthesised offline by espeak-ng 1.51 (voice `en-us`, 150 words a minute), resampled to 16 kHz by FFmpeg, with each sentence trimmed and joined with fixed pauses.
- **Text** in the segment files is written for this project: neutral sermon-like prose with Bible references. Bible quotations follow the public-domain World English Bible or are paraphrased.

The committed files are the inputs of record. Remaking them with a different FFmpeg or espeak-ng build can change their bytes, and with them every hash in `fixtures/golden/`. Remake them only when a fixture changes on purpose, then recapture the goldens.

## Licence

The recordings and segment files are made for this repository and are released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/): use them for anything, no attribution needed.

espeak-ng is licensed GPL-3.0-or-later. That licence covers the program and its voice data; the GPL does not claim the output a program produces from your own input, so the generated speech is treated as ours to release. FFmpeg (LGPL/GPL) is used only as an encoding tool here and none of its code is in these files.
