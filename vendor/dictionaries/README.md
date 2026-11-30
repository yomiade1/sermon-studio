# Spelling dictionaries

The Transcript's spelling check (`crates/ss-transcript/src/spelling.rs`) uses these two Hunspell dictionaries. They are compiled into the app, so nothing is read from disk or the network to check spelling. A word counts as spelled right when either dictionary knows it, as 1.1.1's `pyspellchecker` accepted both American and British spellings.

| Folder | Dictionary | From | SHA-256 of the `.dic` |
| --- | --- | --- | --- |
| `en_US` | SCOWL en_US, size 60, version 2020.12.07 | npm `dictionary-en` 4.0.0 (wooorm/dictionaries), `index.aff` and `index.dic` renamed | `f0b1a234bd178bdd01875b2a392a9647f888b8fe879f79c52aae62c2759b3647` |
| `en_GB` | SCOWL en_GB-ise, size 60, version 2020.12.07 | npm `dictionary-en-gb` 3.0.0 (wooorm/dictionaries), `index.aff` and `index.dic` renamed | `869fe17ba4ee4b5401c60a666ee2d6a3dcc237f460b7294435df1cc6a799aa57` |

Both `.aff` files are the same (`8ae1f19d4840d957728ad90555d5a8dff6cc5c046279c95ff0c00fc0a0136c7b`).

**Licence.** SCOWL and the dictionaries made from it are under permissive MIT-like and BSD-like terms; each folder's `LICENSE` has the full text (npm licence field: `(MIT AND BSD)`). They may ship inside the MIT OR Apache-2.0 app with that notice kept.

To update: download the packages with `npm pack`, copy `index.aff` and `index.dic` under these names, update the table, and run `cargo nextest run -p ss-transcript spelling`.
