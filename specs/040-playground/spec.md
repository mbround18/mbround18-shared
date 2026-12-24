# Feature Specification: Generation playground

**Feature Branch**: `040-playground` | **Created**: 2026-12-22 | **Status**: Built

**Input**: "get an interface under ./apps/ that I can test each generation type under a pipeline app … see if I can create some cute dnd stuff"

## User stories

1. **Try one generator (P1).** Add a text, picture, vector, clip or card step, press *Run*, and see the result in the page.
2. **Chain them (P1).** A step can quote an earlier step's words with `{{step}}` and use an earlier step's picture. One run makes a creature's description, portrait, token, clip and printable card.
3. **Iterate on one step (P2).** *Run from here* keeps the results before that step, so a new clip doesn't need a new picture.
4. **Start from something cute (P2).** D&D starters fill in the whole pipeline.
5. **Keep results (P2).** Every run is a folder of ordinary files that is still listed after a restart.

## Requirements

- **FR-001** Five step kinds: `text`, `image`, `svg` (trace or drawn), `video`, `card`. Each one calls the shared crate; the app holds no generation code.
- **FR-002** A pipeline is checked before it starts: ids unique, references only to earlier steps that make the thing asked for, sizes and lengths the models accept. The answer names the step.
- **FR-003** One run at a time; others queue. A run can be cancelled. A failed step fails the run and keeps earlier results.
- **FR-004** Without the `gpu` feature the app starts with the crates' in-memory generators and says, in the page, that pictures and clips are samples. It never passes a sample off as a generated result.
- **FR-005** Text needs a local chat-completions server. When it isn't answering, the page says so and how to start it; other steps still work.
- **FR-006** Pictures, clips and the language model take turns on one 24 GB card.
- **FR-007** It listens on `127.0.0.1` by default. It has no sign-in and is a development tool, not a service to deploy.
- **FR-008** CI builds and tests the app without CUDA.

## Decisions

- **Text**: no shared crate writes text. The app uses `mbr-svggen`'s `LanguageModel` port and `ChatCompletions` client. If a second project needs plain text generation, the port should move to its own crate.
- **REST, not GraphQL**: six small routes, mostly files and polling. A GraphQL contract would add a WASM package for no gain here.
- **Not published, no container image.**
