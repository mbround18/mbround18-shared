# Quickstart: running spike 025

These are validation steps. The commands are given in `tasks.md`.

1. **Prepare (no GPU)**:
   - the worktree on `025-spike-code`;
   - the downloads, with their SHA-256 compared to the repositories' LFS ids;
   - the Wan venv imports and lists its tasks;
   - `spike025 probe-13b` reports every expected tensor present, with the expected shape.

   **Expect**: zero mismatches.
2. **Window 1**: ask ThunderForge, and wait for its OK. Then:
   - `spike025 stills` writes 5 PNGs at 1152 × 768 and 5 at 1280 × 704;
   - `spike025 ltx 2b` and `spike025 ltx 13b` write 10 clips each, with a JSON for every clip.

   **Expect**: `ffprobe` reports 121 frames at 24 fps for every MP4. Tell ThunderForge "done".
3. **Windows 2–3**: the Wan runs, in the same order and on the same terms. **Expect**: as above, or a recorded `not run` reason.
4. **Compare**: `compare.sh` tiles about 20 comparisons and writes `key.json`. **Expect**: every tile is 3 × the clip width, the labels are visible, and `key.json` is not opened.
5. **Rate**: send the comparisons; the owner rates them. **Expect**: every sheet is complete.
6. **Decide**: reveal, fill `ledger.md`, write `recommendation.md`, archive the spike branch as a patch, and remove the worktree. **Expect**: `git status` shows only the spec documents, and the list of leftovers under `~/development/spikes/025/` is in the ledger.
