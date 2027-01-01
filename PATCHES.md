# photocraft-cli 0.25.0 with the every-line composer

This is **not an official PhotoCraft release**. It is PhotoCraft v0.25.0 (`ce1b4ec668`) plus a patch,
built by the workflow `.github/workflows/pamo-cli-release.yml` of this fork. Unsigned, Linux, CLI only.

## What the patch adds
- The every-line paragraph composer of storytold/photocraft#33797 (by David Mann), applied onto v0.25.0.
  `type.setStyle {"layer": ID, "everyLineComposer": true}` turns it on for a text layer; the flag
  stored in a PSD (`EveryLineComposer`) is read and written.
- A line may run up to 2% past the box at its natural width when the spaces cannot tighten (text with
  a horizontal scale other than 100%), as Photoshop does. Proposed upstream in davidmann4/photocraft#7.

Without `everyLineComposer`, text is laid out exactly as stock 0.25.0.

## Files
- `photocraft-cli-<version>-linux-x86_64.tar.gz`, `photocraft-cli-<version>-linux-aarch64.tar.gz`:
  the `photocraft-cli` binary (needs glibc 2.36 or newer), the licence files and this file.
- `SHA256SUMS.txt`.

PhotoCraft's licence is unchanged; see `LICENSE-APACHE`, `LICENSE-MIT` and `NOTICE`. The changes relative to v0.25.0 are the commits
of this branch.
