# photocraft-cli 0.25.0 with the every-line composer and grid-fitted Sharp type

This is **not an official PhotoCraft release**. It is PhotoCraft v0.25.0 (`ce1b4ec668`) plus a patch,
built by the workflow `.github/workflows/pamo-cli-release.yml` of this fork. Unsigned, Linux, CLI only.

## What the patch adds
- The every-line paragraph composer of storytold/photocraft#33797 (by David Mann), applied onto v0.25.0.
  `type.setStyle {"layer": ID, "everyLineComposer": true}` turns it on for a text layer; the flag
  stored in a PSD (`EveryLineComposer`) is read and written.
- A line may run up to 2% past the box at its natural width when the spaces cannot tighten (text with
  a horizontal scale other than 100%), as Photoshop does. Proposed upstream in davidmann4/photocraft#7.

- Grid-fitted type, **off by default**: with the environment variable `PHOTOCRAFT_GRID_FIT_SHARP=1`, upright
  type in the Sharp mode is hinted, placed, slanted, emboldened and sampled by rules read off text set in
  Photoshop 2020 for the purpose. It also changes what goes with that: letter widths, the alignment of
  tracked lines and of spaces that end a line, capital spacing, underlines and imported bullet lists. See
  `crates/text/src/grid_fit.rs` for the rules. Some widths at which thin strokes get darker are
  measurements without a known formula.

Without `everyLineComposer` and the variable, text is laid out and drawn exactly as stock 0.25.0.

`third_party/skrifa` is a modified copy of skrifa 0.47.0 (Apache-2.0 OR MIT, licences included) with one more
hinting target, `Target::LegacyGray`. Nothing uses it while the variable is not set.

## Files
- `photocraft-cli-<version>-linux-x86_64.tar.gz`, `photocraft-cli-<version>-linux-aarch64.tar.gz`:
  the `photocraft-cli` binary (needs glibc 2.36 or newer), the licence files and this file.
- `SHA256SUMS.txt`.

PhotoCraft's licence is unchanged; see `LICENSE-APACHE`, `LICENSE-MIT` and `NOTICE`. The changes relative to v0.25.0 are the commits
of this branch.
