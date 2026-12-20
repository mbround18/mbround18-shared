# Data model: spike 025

These are records and files of the spike, not types in the crate.

## Shot (`shots.toml`; fixed before any run)

| Field | Value |
|---|---|
| `id` | `tavern`, `hands`, `eyes`, `occlusion`, `motion` |
| `tests` | what it probes (below) |
| `still` | the scene description for the image→video still (Z-Image) |
| `motion` | the motion description (both modes) |
| `seed` | one per shot, shared by every model and both modes |

| id | Tests | Still (abridged) | Motion (abridged) |
|---|---|---|---|
| `tavern` | scene, faces at a distance | the 024 tiefling tavern description | the 024 motion description (sip, smile, the tavern bustles), static camera |
| `hands` | hands | close-up of a pair of hands on a wooden table beside a deck of cards | the hands shuffle the cards and fan them out; static camera |
| `eyes` | eyelids, blinks, gaze | close-up portrait of an elven woman, soft window light | she blinks slowly twice, looks to her left, then back at the camera; static camera |
| `occlusion` | object permanence | a red apple on a table, a person standing beside it | the person walks in front of the table, hiding the apple, and walks on; the apple is still there; static camera |
| `motion` | fast motion | a knight in armour in a courtyard | the knight swings a sword in a wide arc and steps forward; static camera |

The negative description is empty for every model; each model's recommended default is noted in the ledger if it has one.

## Run (`runs/<model>/<shot>-<mode>-<size>.json`, next to the MP4)

| Field | Notes |
|---|---|
| `model` | `ltx-2b`, `ltx-13b`, `wan22-ti2v-5b` (or `wan22-a14b`) |
| `form` | e.g. `bf16`, `fp8→bf16 per layer`, `q8_0 local`, `offload` |
| `shot`, `mode` (`t2v`, `i2v`), `width`, `height`, `frames`, `fps`, `seed`, `steps` | |
| `load_s` | once per model and form; repeated in every run of that form |
| `render_s` | request to MP4 bytes, models warm |
| `peak_vram_mib`, `desktop_vram_mib`, `peak_rss_mib` | |
| `outcome` | `ok`, `oom`, `error: <first line>`, `not run: <reason>` |
| `file`, `sha256` | |

## Comparison (`compare/<shot>-<mode>-<size>.mp4`)

The three clips for one shot × mode × size are tiled left to right under the labels A, B and C. The label order is a seeded shuffle per comparison. A model that did not render shows a grey tile labelled "not rendered" with no reason, so its identity stays hidden; the reason goes in the ledger.

## Key (`key.json`, outside the repository, sealed)

A map from comparison id to label to model. It is written when the tiles are made, and read only after every rating is recorded.

## Rating (the owner's)

For each comparison and label, five scores from 1 to 5: `hands`, `eyes` (eyelids, blinks), `permanence`, `motion`, `adherence`, plus an optional note. A score that doesn't apply (no hands in shot) is `-`.

## Recommendation (`recommendation.md`)

- `choice`: a model and form, or "keep the 2B".
- `evidence`: the mean scores per model (overall, and on hands, eyes and permanence), time and memory, and whether it shares the card, each linked to ledger rows.
- `licence`: terms that bind the crate's users.
- `port estimate`: the parts reused (T5 and its cache, VAE, scheduler, MP4, loop, `Scene`, GpuLock) and the parts new, each sized S, M or L, with a total in days.
- `if keep`: the prompting and settings that help the 2B most.
