# Feature Specification: svggen, generated images as real vector art

**Feature Branch**: `028-svggen`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner request (2026-12-21): "for our image tool i want to see if we can get svggen that focuses on building beautiful ai images through svgs is that feasible? and not just ai embedding a png".

## Context

`mbr-imagegen` makes pixels: Z-Image locally, or ComfyUI. The owner wants a tool that makes **vector** images (SVG made of shapes, paths and gradients) that look good, are editable and scale to any size. Wrapping a generated PNG in an SVG file doesn't count.

There are four known ways to get there.

| Route | How | Good at | Cost | Fit here |
|---|---|---|---|---|
| **Author** | A language model writes the SVG, a renderer draws it, a vision model critiques the drawing, and the model revises it for a few rounds | Designed graphics: illustrations, posters, icons, logos, diagrams. Clean, layered, small and editable | Seconds to a minute per image; needs a capable text and vision model, cloud or local | Good: rendering and checking SVG is pure Rust |
| **Trace** | The image model draws a picture in a flat style, and a tracer turns its colour regions into layered paths | Painterly or flat art with real image-model composition, fully local | About the still's time plus a few seconds | Good: reuses `mbr-imagegen`; pure-Rust tracers exist |
| **Native** | A model trained to emit SVG tokens directly (published examples: StarVector, OmniSVG) | Icons and simple illustrations | A port of a new model family | Unknown: needs a spike |
| **Optimise** | Fits paths to a diffusion model's guidance with a differentiable rasteriser (VectorFusion, SVGDreamer) | High-quality art | Minutes to an hour per image, research code | Poor: out of scope |

**So the feature is feasible**, along the first two routes. They complement each other: authoring gives clean, editable designs, and tracing gives an image model's composition and texture. "No embedded pictures" can be enforced: every result is checked, and any embedded raster, script or external reference is refused.

## Clarifications

### Session 2026-12-21

- Q: Which routes are in the first version? → A: Both, Author and Trace, sharing the port, the vector-only check and the in-memory generator. The Native route is left for a later spike.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A designed vector image from a description (Priority: P1)

A developer asks for "a poster of a lighthouse at dusk, flat style, three colours" and gets back an SVG made of shapes and paths. It looks finished, opens in any browser or vector editor, and its layers can be edited by hand.

**Why this priority**: This is the request: beautiful images that are genuinely vector.

**Independent Test**: Generate an image for each prompt in a fixed set of ten (poster, icon, logo, landscape, character, diagram and so on). Check that each:
- parses as valid SVG;
- contains no raster image, script or external reference;
- renders at 256 px and at 4096 px without pixelation.

**Acceptance Scenarios**:

1. **Given** a description and a size, **When** a developer generates, **Then** they get an SVG document, with a preview raster of it for convenience, and its provenance (route, models, rounds, seed where there is one).
2. **Given** a result, **When** it is inspected, **Then** it contains only vector content: no `<image>` element, no embedded data URLs, no `<foreignObject>`, no scripts, no event handlers and no external references.
3. **Given** a description asking for a style (flat, line art, isometric, gradient-heavy), **When** the image is generated, **Then** the style is followed.

---

### User Story 2 - Vector art from the image model's picture (Priority: P1)

A developer wants the composition and mood the image model gives, as vector. They generate a still with Z-Image (locally, as today) and get it as layered, coloured paths, with control over how many colours and how much detail.

**Why this priority**: It reuses the image model already shipped, runs entirely on the owner's machine, and covers art the authoring route draws poorly (organic scenes, texture).

**Independent Test**: Trace five spike stills at two detail levels each. Check that each result is vector only, that its rendering is close to the source picture, and that the file size and path count stay within the limits set for that detail level.

**Acceptance Scenarios**:

1. **Given** a description, **When** the developer asks for a traced image, **Then** the image model draws it in a style suited to tracing, and the result is its vector trace.
2. **Given** an existing picture, **When** the developer traces it, **Then** they get its vector form, with no image model involved.
3. **Given** a palette size and a detail level, **When** tracing, **Then** the result uses at most that many colours, and simplifies paths to that level.

---

### User Story 3 - Iterate on a result (Priority: P2)

A developer generated an SVG and wants it changed: "make the sky warmer", "remove the second bird", "thicker outlines". They get a revised SVG that keeps what they didn't ask to change.

**Why this priority**: Vector's advantage is that it can be edited. The authoring route can revise its own output, but the first image comes first.

**Independent Test**: Apply three revisions to one generated SVG, and check that each changes what it asked for and keeps the rest (by comparing the layers it didn't touch).

**Acceptance Scenarios**:

1. **Given** an SVG and a revision request, **When** the developer revises it, **Then** the result reflects the change and keeps the untouched shapes.

---

### User Story 4 - Swap or fake the generator in tests (Priority: P2)

A developer writes code against a vector-image port and tests it without a GPU or a model, using an in-memory generator, as with `mbr-imagegen` and `mbr-videogen`.

**Why this priority**: The crate family's convention; consumers need it to test their own code.

**Independent Test**: Run the shared test suite against the in-memory generator and against each real route.

### Edge Cases

- **The model writes invalid SVG, or SVG with forbidden content.** The result is repaired if it can be (forbidden parts removed, and the removal recorded) or the round is retried. A result that is still invalid after the retry limit fails with a clear error; forbidden content is never returned.
- **The model's SVG is huge or very deeply nested.** Size, element-count and depth limits apply; over the limit is an error, not a truncated file.
- **A trace of a photographic picture produces thousands of paths.** The detail level caps the path count. The docs say which styles trace well.
- **Text in the image.** Text is drawn as SVG text with a generic font family, or converted to paths when the caller asks for a self-contained file. External font links are forbidden.
- **The critique round makes the image worse.** The best-scoring round is returned, not the last one.
- **The author or vision model is unreachable** (when it is remote). The request fails with the existing "unreachable" error code; other routes keep working.
- **Cancellation** stops between rounds and returns nothing partial.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: There MUST be a vector-image port: describe, health and generate, with a request (description, size, style hints, seed, route options) and a result (the SVG document, a preview raster, provenance), following the conventions of the image and video ports.
- **FR-002**: Every result MUST pass a vector-only check before it is returned. The check refuses:
  - raster images in any form (`<image>`, data URLs, CSS `url()` to images);
  - `<foreignObject>`, scripts and event handlers;
  - external references of any kind (links, fonts, stylesheets).
  The checker MUST also be usable on its own, to vet SVG from elsewhere.
- **FR-003**: Results MUST be valid SVG that renders the same in the crate's own renderer and in a common browser engine, within a stated tolerance.
- **FR-004 (Author)**: An authoring route MUST write the SVG with a language model, render it, have a vision model critique the rendering against the description, and revise it, for a configurable number of rounds. It returns the best-scoring round. The language and vision models are reached through a port, so any provider (cloud or local) can be plugged in; none is hard-wired.
- **FR-005 (Trace)**: A tracing route MUST turn a picture into layered colour paths, with a palette size and a detail level. It MUST accept either an existing picture or a description, which it sends to an image generator from `mbr-imagegen` with a style suited to tracing.
- **FR-006**: Results MUST stay within limits on file size, element count and nesting depth, set per route and detail level. Over a limit is an error.
- **FR-007**: The authoring route MUST be able to revise an existing SVG from a revision request (User Story 3).
- **FR-008**: There MUST be an in-memory generator and a shared test suite, as in the image and video crates.
- **FR-009**: Errors MUST use the stable codes of the image port (invalid, unreachable, cancelled and so on), plus one for content that failed the vector-only check.
- **FR-010**: Each route MUST be opt-in behind its own feature. The port, the checker and the renderer build with no model dependencies.
- **FR-011**: A user guide MUST show both routes, which kinds of image each is good at (with examples), their limits and costs, and how to plug in a model provider.
- **FR-012**: The checker and renderer MUST be pure Rust with no unsafe code, per the constitution.

### Key Entities

- **Vector image request**: description, size (view box), style hints, palette or detail options, seed, route.
- **Vector image**: the SVG document, a preview raster, and provenance (route, models, rounds, scores, what the checker removed).
- **Vector-only policy**: what is allowed and refused in a result, and the size, count and depth limits.
- **Author/critic port**: the text and vision model behind the authoring route, supplied by the caller.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: 100 % of results over the ten-prompt set and the five traced stills contain no raster, script or external reference, as verified by an independent check.
- **SC-002**: The owner rates the authoring route's ten images at 3.5 or more out of 5 on average for "looks finished".
- **SC-003**: A traced image's rendering is close to its source picture: structural similarity of at least 0.8 at the default detail level.
- **SC-004**: An authored image arrives in under 60 s with three rounds, and a traced image from an existing picture in under 5 s at the default detail level, on the owner's machine.
- **SC-005**: Results open without errors in a common browser and in a common vector editor.
- **SC-006**: Every authored result is under 200 KB, and every traced result at the default detail level is under 1 MB.

## Assumptions

- **Beauty is judged by the owner,** in a rating round like spike 025's, on a fixed prompt set. A gallery can be reused from that spike's.
- **The authoring route's quality depends on the model plugged in.** The guide recommends the models that scored best in the rating round; the crate doesn't pick one.
- **Prompts may leave the machine** when the caller plugs in a remote model. That is the caller's choice; the trace route is fully local.
- **The Native route** (a model that emits SVG directly) is out of scope for this spec. It could be a later spike if the two routes here fall short.
- **Out of scope:** animation (SMIL or CSS), editing tools or a UI, raster-to-vector of photographs at photographic fidelity, and the optimisation route.
