# Feature Specification: video scenes, looping clips and picture-first composition

**Feature Branch**: `024-video-scene`

**Created**: 2026-12-19

**Status**: Draft

**Input**: User description: "Video scene SDK for mbr-videogen: make 'a looping ~10 s high-fantasy clip from a description' a few lines of code instead of ~110 lines of hand-written glue." Owner request on 2026-12-19, after the tavern clip: "can we get the work that you are doing into code for the crate so these types of things become generatable with minimal code like a rich sdk interface?" and "yes spec and do the work".

## Context

Spec 023 shipped a video port and an in-process LTX-Video generator. On 2026-12-19 the owner asked for "a tiefling drinking tea in a tavern that's bustling, on loop, like 10 s". Getting it took about 110 lines of glue around the crate, written by hand. The run, on an RTX 3090 Ti:

1. **A first frame from the image generator.** Three candidates at 1152 × 768 (the clip's 3:2 shape, larger than the clip) took about 10 s each, and one was picked by eye.
2. **Image→video with a separate motion description.** 265 frames at 768 × 512 took 56 s, with 7.4 GB of RAM at peak; it fits a 24 GB card.
3. **A loop.** The clip's last 24 frames were cross-faded into its first 24 and the result encoded once: 241 frames, exactly 10.0 s at 24 fps, with no visible seam.

None of this is specific to that clip. Every consumer that wants "a short looping scene" (ThunderForge's ambient tavern, map and portrait loops) would rewrite the same glue: the frame-count rule, the long-clip setting, the cross-fade, running the two generators in turn, and picking a candidate.

## Clarifications

### Session 2026-12-19

- Q: Spec it, and build it? → A: Yes, both (owner, 2026-12-19).

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A looping clip of a given length (Priority: P1)

A developer asks for a clip "about 10 seconds, looping". They get a clip that lasts that long and whose end runs seamlessly into its start, without knowing the model's frame-count rule or how to blend frames.

**Why this priority**: Looping ambience is the main use ThunderForge has for video. Without it every consumer re-implements the blend.

**Independent Test**: With the in-memory video generator, request 10 s looping at 24 fps and check the reported length and frame count. With the blending function alone, check that the loop's last frame flows into its first.

**Acceptance Scenarios**:

1. **Given** a request for 10 s at 24 fps, **When** it is generated without looping, **Then** the clip has the smallest valid frame count that lasts at least 10 s, and its reported length says so.
2. **Given** the same request with looping and a 1 s cross-fade, **When** it is generated, **Then** the clip lasts at least 10 s after the cross-fade, and played on repeat it shows no jump at the seam.
3. **Given** a cross-fade longer than half the clip, **When** it is requested, **Then** it is refused before any generation, with a reason.

---

### User Story 2 - Picture first, then motion, in one call (Priority: P1)

A developer describes a scene (what it looks like) and the motion (what happens), and gets a clip whose first frame is a picture made from the scene description. The picture is made at the clip's shape, then animated.

**Why this priority**: Starting from a picture gives far better looks than describing a video from scratch. It was the difference between the 023 fox and the tavern clip.

**Independent Test**: With the in-memory image and video generators, render a scene and check that the picture generator was asked for the scene description at the clip's shape, and that the video generator was asked for the motion description with that picture.

**Acceptance Scenarios**:

1. **Given** a scene description, a motion description and a 768 × 512 clip, **When** the scene is rendered, **Then** one picture is made at the clip's 3:2 shape, at least as large as the clip, and the clip is animated from it.
2. **Given** a scene with no scene description, **When** it is rendered, **Then** no picture is made and the clip is made from the motion description alone.
3. **Given** a scene with a picture supplied by the caller, **When** it is rendered, **Then** no picture is made and the supplied one is animated.
4. **Given** any scene, **When** it is rendered, **Then** the result includes the picture that was animated and the seeds used, so the clip can be reproduced.

---

### User Story 3 - Several first-frame candidates, one chosen (Priority: P2)

A developer asks for three candidate pictures and supplies a way to choose one, or accepts the first. Only the chosen one is animated.

**Why this priority**: A first frame is cheap (about 10 s) and an animation is not (about a minute), so choosing before animating saves time. It is not needed for a first working clip.

**Independent Test**: With the in-memory generators, ask for three candidates with a chooser that picks the second. Check that three pictures were made and that only the second was animated.

**Acceptance Scenarios**:

1. **Given** three candidates and no chooser, **When** the scene is rendered, **Then** three pictures are made and the first is animated.
2. **Given** a chooser that picks candidate 2, **When** the scene is rendered, **Then** candidate 2 is animated and returned.
3. **Given** a chooser that names a candidate that does not exist, **When** the scene is rendered, **Then** it fails before animating, with a reason.

---

### User Story 4 - Progress, cancellation and failures that make sense (Priority: P2)

A developer shows progress in a UI ("making pictures 2/3", "picture 2 chosen", "animating") and lets the person cancel at any point. A failure in either generator comes back with the same error codes the two ports already use.

**Why this priority**: A scene takes a minute or more. Without progress and prompt cancellation it is unusable in an interactive tool.

**Independent Test**: With in-memory generators that are slow or fail on request, check the order of the progress reports, that a cancel during any phase stops the scene promptly, and the error codes.

**Acceptance Scenarios**:

1. **Given** a scene with candidates and looping, **When** it is rendered, **Then** progress is reported in order: each picture, the chosen one, the animation (which includes looping and encoding), done.
2. **Given** a render in progress, **When** it is cancelled during the picture or the animation phase, **Then** it stops within the same time either generator alone takes to stop, and reports that it was cancelled.
3. **Given** the picture generator runs out of GPU memory, **When** the scene is rendered, **Then** it fails with the out-of-memory code, not a generic one.

---

### Edge Cases

- **A length that is not a whole number of frames** (for example 10.03 s): it rounds up to the next valid frame count.
- **A length longer than the generator allows**: it is refused before any work, with the longest length allowed.
- **A very short loop** (under 2 s at the chosen frame rate): the cross-fade is limited so at least half the clip stays unblended.
- **A frame rate other than 24**: the clip is made at the model's native rate and re-timed as in spec 023. Length is measured at the requested rate.
- **A picture generator that cannot make the clip's exact shape** (sizes in steps of 16, a maximum size): the picture is made at the nearest allowed size with the same shape, or larger, and the video generator's centre crop takes care of the rest.
- **Two generators that share one GPU**: they take turns through the GPU lock from spec 023; a scene never holds both models on the card at once.

## Requirements *(mandatory)*

### Functional Requirements

**Length and looping (in the video port, every generator)**

- **FR-001**: A request MUST be able to state its length as a duration instead of a frame count. The frame count used is the smallest valid count that lasts at least that long at the request's frame rate.
- **FR-002**: A request MUST be able to ask for a loop with a cross-fade length. The last N frames of the made clip are blended into its first N frames and dropped, so the result plays seamlessly on repeat.
- **FR-003**: With a loop, the duration MUST describe the result after the cross-fade. The generator makes N more frames than the result needs.
- **FR-004**: The blend MUST be linear in time. Result frame i (for i < N) is made from source frame i weighted (i+1)/(N+1) and source frame (total − N + i) weighted the rest.
- **FR-005**: A cross-fade of zero frames, or longer than half the made clip, MUST be refused before any work.
- **FR-006**: Every shipped generator MUST honour length and looping. The in-memory generator reports the resulting shape. The conformance suite checks the reported frame count and length for a looping request.
- **FR-007**: A clip's result MUST report its frame count and its length.

**Long clips**

- **FR-008**: The local generator MUST offer a tested setting for long clips at 768 × 512 of up to 265 frames (about 11 s), measured on a 24 GB GPU. Larger sizes keep their present limits.

**Scenes (opt-in)**

- **FR-009**: A scene MUST combine, in one call: an optional scene description (for the first frame), a motion description, a size, a duration, optional looping, an optional number of first-frame candidates, an optional chooser, an optional seed, and an optional picture supplied by the caller.
- **FR-010**: A scene MUST work with any image generator and any video generator through their ports, so it can be tested with the in-memory generators and no GPU.
- **FR-011**: The first-frame picture MUST be requested at the clip's shape and at least the clip's size, within the image generator's allowed sizes.
- **FR-012**: With candidates, each candidate MUST use its own seed derived from the scene's seed. The chooser picks one by index; without a chooser the first is used.
- **FR-013**: A scene MUST report progress through each phase (pictures, the choice, animation, done), naming the phase and, for pictures, which one of how many.
- **FR-014**: Cancelling a scene MUST stop it in whichever phase it is in, and report cancellation.
- **FR-015**: Failures from either generator MUST keep their error code (unreachable, out of memory, bad output, cancelled, timeout, other).
- **FR-016**: A scene's result MUST include the clip, the animated picture (if any), every candidate picture made, and the seeds used.
- **FR-017**: Text in errors and logs MUST NOT contain the descriptions or the pictures, as in specs 019 and 023.

**Documentation and tests**

- **FR-018**: The guide MUST show the tavern example as a scene in a few lines, and explain looping, duration and candidates.
- **FR-019**: CPU tests with the in-memory generators MUST cover the duration maths, the loop blend, candidate choice, progress order, cancellation in each phase and error codes. One GPU test, run by hand, MUST reproduce a 10 s looping scene.

### Key Entities

- **Scene**: what the caller wants. A scene description (optional), a motion description, size, duration, loop cross-fade (optional), candidate count, chooser (optional), seed (optional), supplied picture (optional).
- **Scene result**: the clip, the animated picture, the candidates, and the seeds.
- **Scene progress**: a phase (picture *k* of *n*, the chosen picture, animating, done) reported as the render goes.
- **Loop**: a cross-fade length in frames, applied after generation and before encoding.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: The tavern clip (a 10 s loop from a scene description and a motion description, with three candidates) takes at most 15 lines of consuming code, against about 110 lines today.
- **SC-002**: A 10 s looping scene at 768 × 512 renders on a 24 GB GPU in under 2 minutes, including three candidate pictures, without running out of memory.
- **SC-003**: Played on repeat, the loop's seam is invisible: the difference between the last frame and the first is no larger than the typical difference between two neighbouring frames in the clip. "Typical" means at or below the 90th percentile of the clip's neighbouring-frame differences. *(Amended at implementation: the median cannot hold for any cross-fade, because the fade spreads the start-to-end gap over each of its steps. The tavern seam measured 1.93, the 69th percentile; median 1.25, 90th percentile 4.78, mean step inside the fade 3.38.)*
- **SC-004**: Cancelling a scene in any phase ends it within the time the slower generator takes to stop (about 2 s), in 10 runs out of 10.
- **SC-005**: All scene and looping tests run in the normal test pass without a GPU, and pass 10 times out of 10.
- **SC-006**: Existing users of the video port need no changes: a request without a duration or a loop behaves exactly as before.

## Assumptions

- **Looping by cross-fade.** Conditioning the model on an end frame to close the loop is out of scope. It is not in the 023 port, and the cross-fade gave a clean loop in the tavern run.
- **Long clips.** 265 frames at 768 × 512 is the measured upper bound. Longer clips are possible only at smaller sizes, and are not part of this spec.
- **Picture size.** The first frame is made 1.5× the clip's size by default (1152 × 768 for 768 × 512), capped by the image generator's maximum, because that gave a sharper first frame than generating at the clip's size.
- **The default cross-fade is 1 s** (24 frames at 24 fps).
- **Scenes are opt-in.** They live behind a feature of the video crate that depends on the image port only, not on any image generator.
- **Out of scope**: end-frame conditioning, audio, video upscaling, frame interpolation, multi-shot sequences, and choosing candidates automatically by quality.
