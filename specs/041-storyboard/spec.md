# Feature Specification: Open prompt and storyboard

**Feature Branch**: `041-storyboard` | **Created**: 2026-12-22 | **Status**: Built

**Input**: "can I get an open prompt and storyboard to work with and play with?"

## User stories

1. **Type an idea (P1).** One box takes any idea and makes a storyboard, picture, clip, sticker, card or words from it.
2. **Plan a film (P1).** The language model splits the idea into shots. Each shot has a picture description, a movement and a length, and all of them can be edited.
3. **See it before animating (P1).** Paint every picture first, change the ones that are wrong, then make the film.
4. **Change one shot (P1).** Only shots that changed are made again.
5. **Longer moments (P2).** A shot can go on from the last frame of the one before it.
6. **Come back later (P2).** The storyboard survives a reload, and an earlier run can be opened again.

## Requirements

- **FR-001** New step kinds: `board` (idea to shots), `note` (words typed by hand) and `film` (clips joined in order).
- **FR-002** A plan is checked and asked for once more if the model's answer can't be read. At most 24 shots.
- **FR-003** `reuse` without a step keeps every result whose step, and everything it uses, is unchanged. `only` runs the named steps and what they need; the rest are marked skipped.
- **FR-004** Joining lives in `mbr-ffmpeg` (`Ffmpeg::join`): clips of any size or frame rate become one film.
- **FR-005** A planned picture describes its visible characters in full, because the picture model sees one shot at a time.
- **FR-006** Clips default to the 13B model (`final`). On the same two shots, the 2B `draft` model replaced the kobold with a person and the 13B kept it.

## Limits

- Characters stay alike through their description only; there is no reference-picture support yet.
- Films are silent. Clips are at most 5 seconds; length comes from the number of shots.
