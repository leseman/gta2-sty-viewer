# GTA Style Viewer — project plan

A standalone project for viewing the style files of GTA1 and GTA2: GTA2 `.sty`
files (PC `GBST` and PlayStation, with first-class support for the frontend
`fstyle.sty`), GTA1 `.g24`/`.gry` style files, and GTA1 `.fon` fonts/image
sets.

The repository contains **no game data**. The user supplies the path to their
own files (e.g. `fstyle.sty`, `style001.g24`, `street1.fon`).

## Scope

- Native desktop application built with Rust and `eframe`/`egui`.
- Read-only STY parser, focused on the sections that `fstyle.sty` actually has.
- Tile browser, font browser, glyph inspector, sprite/palette browser and text preview.
- Graceful handling of city styles (`wil`, `ste`, `bil`) where the same parser
  applies, without requiring them.
- No game assets, no bundled fonts from the game, no network access.

## `fstyle.sty` format notes

Header: `GBST` + little-endian `u16` version (`700`).

Sections start at offset 6 and are `type[4] + size:u32 + data[size]`:

| Section | Size in `fstyle.sty` | Purpose |
|---|---:|---|
| `PPAL` | 65,536 B | 64 physical palettes, 64 KiB page, BGRA columns |
| `SPRB` | 12 B | six sprite-category counts |
| `FONB` | 30 B | 14 fonts; `u16` count followed by glyph counts |
| `PALX` | 32,768 B | 16,384 virtual→physical palette entries |
| `SPRG` | 655,360 B | sprite pixel pages, 256-byte row stride |
| `SPRX` | 14,128 B | 1,766 sprite entries × 8 bytes |
| `PALB` | 16 B | palette-category counts |

`SPRB` counts: `(0, 0, 2, 0, 42, 1722)`, bases `(0, 0, 0, 2, 2, 44)`.
Sprites 44–1765 are the font glyphs. `fstyle.sty` has no `TILE`, `SPEC`,
`CARI`, `DELX`, `DELS`, `OBJI` or `RECY`; the viewer must not require them.

`FONB` sizes: `[140, 1, 1, 140, 144, 144, 144, 144, 144, 144, 144, 144, 144, 144]`.
Fonts 1 and 2 are one-glyph placeholders. Fonts 4–13 are the 144-glyph menu
fonts; fonts with 140 slots have no glyphs 140–143.

Glyph mapping:

- glyph `0` = `!`, using `char_code - 33`
- glyph `32` = `A`
- glyph `93` = `~`
- glyph `94` is unused
- glyphs `95`–`143` use the extended character table (accented characters)

Each `SPRX` entry is `u32 data_offset`, `u8 width`, `u8 height`, then two unused
bytes. Pixels are palette indices in `SPRG`; index 0 is transparent. A glyph's
virtual palette is `sprite_base + global_sprite_index`; `PALB.sprite_base` is 0
for this file.

## Implementation phases

### Phase 1 — parser + basic viewer (done)

- [x] Standalone `sty` module: sections, palettes, sprites, fonts, glyph decoding.
- [x] Load path from argv, path-entry field and drag-and-drop.
- [x] Header/section summary.
- [x] Font list and glyph grid with checkerboard background.
- [x] Selected-glyph inspector (sprite index, dimensions, character, zoom).
- [x] Empty glyph slots, one-glyph fonts and missing sections handled without panic.
- [x] Unit tests use synthetic STY data, so no game assets are required.

### Phase 2 — browsing and preview (done)

- [x] Sprite browser for the 44 non-font sprites, with an optional font range.
- [x] Sprite inspector: category, size, source offset, palettes and zoom.
- [x] Physical/virtual palette browser with virtual-to-physical mapping.
- [x] Text preview using the bitmap font and a fallback for missing characters.
- [x] Text controls for font, scale, upper case, space advance and background.
- [x] UI smoke test renders every tab with synthetic data.

### Phase 3 — polish and publishing (done)

- [x] Native file browser and last-file persistence.
- [x] PNG font-sheet and sprite-sheet export.
- [x] BMP sheet export with transparent/white/black/magenta backgrounds.
- [x] Individual glyph and sprite PNG export.
- [x] Palette PNG export.
- [x] Sprite-to-palette cross-linking.
- [x] Text alignment.
- [x] Keyboard navigation for tabs and browsing.
- [x] CI: fmt, check, clippy, tests.
- [x] GitHub publication: public, code-only repository.

### Phase 4 — city-style tiles (done)

- [x] Decode 64×64 `TILE` graphics from 4×4 tiles per 64 KiB page.
- [x] Use each tile's own virtual/physical palette; index 0 stays transparent.
- [x] Tile browser and inspector with page, position, offset and palette links.
- [x] Parse `SPEC` surface/material groups 2–10 and build the tile-group lookup.
- [x] Show the community material names (`WATER`, `WOOD`, `METAL`, etc.).
- [x] Filter tiles by material, including ungrouped tiles.
- [x] Missing or partial `TILE` sections are safe; `fstyle.sty` still works.
- [x] Synthetic tile/UI tests, including a no-tiles UI smoke test.
- [x] All 992 tiles of `wil`, `ste` and `bil` validated pixel-for-pixel locally.
- [x] All city `SPEC` lists and tile-group lookups validated against the reference parser.

### Phase 5 — car and object links (done)

- [x] Parse variable-length `CARI` records and the game's cumulative sprite rule.
- [x] Parse `OBJI` records and compute map-object sprite ranges.
- [x] Link global sprites back to car models or object types.
- [x] Filter the sprite grid by `SPRB` category (`car` through `font`).
- [x] Show collision, rating, remap and door metadata in the sprite inspector.
- [x] Show community car codenames and traffic-rating names.
- [x] Show vehicle flags as read-only checkboxes with descriptions.
- [x] Show door positions, including walk-in markers for adjusted X values.
- [x] Move vehicle properties to a dedicated Vehicles tab.
- [x] Add vertical scrolling to long inspector panels.
- [x] Use left-aligned, full-width sidebar rows.
- [x] Show CARI entry IDs.
- [x] Parse `RECY` and mark recyclable vehicles.
- [x] Support alphabetical vehicle lookup by typed letter.
- [x] Use a multi-column overview.
- [x] Show known turret sprite IDs and overlay turrets in vehicle previews.
- [x] Toggle collision, wheel/window and door hitbox overlays.
- [x] Mark walk-in (“bus”) doors with checkboxes.
- [x] Parse `DELX`/`DELS` delta images and apply them to car sprites.
- [x] Show delta IDs and typical uses; view delta-only or overlaid on the car.
- [x] Apply the selected vehicle remap to delta previews.
- [x] Missing `CARI`/`OBJI` sections are safe; `fstyle.sty` still works.

### Phase 6 — font metrics (done)

- [x] Read the space advance from blank glyph 77.
- [x] Read the line height from glyph 32 (`A`).
- [x] Use font metrics by default in text preview, with manual override.
- [x] Match the fallback font height to the bitmap-font line height.
- [x] Draw pieces on a shared text baseline.
- [x] Missing metric glyphs fall back safely to manual spacing.

### Phase 7 — palette categories and remaps (done)

- [x] Decode sprites with their own or a shared remap palette.
- [x] Support car, ped, code-object and map-object remap categories.
- [x] Select car remaps from `CARI` metadata and preview the result.
- [x] Select available ped/code-object/map-object remaps by category count.
- [x] Colour remap buttons from the selected remap palette.
- [x] Show palette category and local number in sprite/palette inspectors.

### Phase 9 — palette inspector (done)

- [x] Select a palette item by clicking its swatch and show index, `rgba(...)`
      and hex colour below the browser.
- [x] List every physical palette of the file (64 per 64 KiB page), colour-coded
      with the average colour of the palette.
- [x] Mark physical palettes that are not referenced by `PALX` (unused slots).
- [x] List the sprites and the virtual palettes that use the selected physical
      palette, grouped by `PALB` category.
- [x] Investigate the fifth palette page: in the city styles the physical
      palettes 256-275 carry real colours and are used by the code-object,
      map-object, user and font remaps; the remaining slots are reserved and
      black.

### Phase 10 — user and font remaps, recycling filter (done)

- [x] Add the `PALB` user-remap and font-remap categories to the palette data
      and the sprite palette modes.
- [x] Offer the user and font remaps for sprites of the matching `SPRB`
      category, colour-coded like the other remap buttons.
- [x] Filter the vehicle list by recycling. The list no longer uses a green
      marker; the Show dropdown is the only recycling filter.
- [x] Keep the arrow-key navigation and the letter search inside the filtered
      vehicle list.
- [x] Offer the font remaps in the Fonts tab as well as in the sprite browser's
      `font` category.

### Phase 11 — remaps and export coverage (done)

- [x] Add colour-coded font remap buttons to the Fonts tab.
- [x] Add the same font remap buttons to the Text tab and render previews with
      the selected remap.
- [x] Export the text preview as PNG or BMP at the preview scale and alignment,
      including grey fallback blocks for characters without a glyph.
- [x] Export individual sprites as BMP as well as PNG.
- [x] Add PNG/BMP export for vehicles, including selected deltas, the
      optional turret, and an **Export deltas only** option that omits the
      vehicle body.
- [x] Add PNG/BMP export for tiles.
- [x] Reset the sprite category filter when **Show in Sprites** is used from the
      Vehicles tab.
- [x] Make car deltas multi-selectable: a dent and a door combine, while two
      states of the same door conflict and replace each other; **Default**
      clears the whole selection.
- [x] Show only the remap number on sprite remap buttons.
- [x] Add synthetic tests for delta conflicts, multi-delta decoding, font
      remaps and the text/vehicle render helpers.

### Phase 12 — PlayStation style files (done)

- [x] Detect and parse the PlayStation `BIL.STY`/`STE.STY`/`WIL.STY` layout:
      a run of tables, an end marker, then sprite pages, palette lines and
      six tile blocks, with no `GBST` header or chunks.
- [x] Locate the sprite index table through the mission font's glyph
      signature and the palette number list by scanning back from it.
- [x] Normalise PlayStation data to the PC model: sprite categories, sprite
      index records, fonts, `CARI` records, `SPEC` lists, `RECY`, palettes
      (15-bit lines converted to the physical palette layout, tile palettes
      appended) and 32×32 tiles with per-tile palettes. The palette table
      starts a fixed 7½ sprite pages after the sprite data (the video memory
      layout), not at a fixed distance from the tiles — STE's file is 96
      bytes shorter than the other two, which had shifted all its colours.
- [x] Decode 4-bit pixels (low nibble left), 8-bit car sprites (chosen by
      their palette), mirrored car halves and 1×1 glyph placeholders.
- [x] Convert image-based car delta pieces into the PC's changed-pixel runs
      on car sprites padded symmetrically so open-door pieces fit, keeping
      every delta control working unchanged.
- [x] Show the PlayStation table inventory in the overview and format-aware
      labels; keep `fstyle.sty` and the PC city styles working as before.
- [x] Test with a synthetic PlayStation file and, when the user points
      `GTA_STYLE_VIEWER_PS1_DATA` at their own files, against the real ones.

### Phase 13 — GTA1 G24/GRY styles (done)

- [x] Port the G24/GRY parser + tile decoder from the GMP viewer into
      `src/gta1.rs` (no `gta2-rs` dependency; produces `StySprite` tiles).
- [x] Detect G24 (version 336) / GRY (version 325) in `load_path` when STY
      parsing fails; `.g24`/`.gry` added to the Open dialog filters.
- [x] Tiles tab shows the decoded atlas (slots 0–255 side, 256+ lid) with
      inspector, zoom and PNG/BMP export; STY-only tabs are hidden for GTA1
      files.
- [x] Overview tab shows the G24/GRY header inventory (side/lid/aux tile
      counts, atlas slots, file size, format label).
- [x] GRY palette is 6-bit VGA DAC, scaled to 8-bit with bit replication.
- [x] Tests: synthetic G24/GRY round-trip, retail `style001-003.g24/.gry`
      via `GTA_STYLE_VIEWER_GTA1_DATA`, UI smoke test for the GTA1 Tiles/Overview
      tabs.

### Phase 14 — GTA1 FON fonts and image sets (done)

- [x] `src/fon.rs`: FON parser (u8 count, u8 height, per-entry u8 width +
      pixels, 768-byte 8-bit RGB palette), validated byte-exact against all
      67 retail `.fon` files via `GTA_STYLE_VIEWER_GTA1_DATA`.
- [x] Detection in `load_path` after STY and G24/GRY; `.fon` in the Open
      dialog filters.
- [x] Text fonts (`street1`, `pager1`, `big1`, ...): Fonts tab shows the
      glyph grid (glyph 0 = '!') with inspector, zoom, sheet/entry PNG/BMP
      export; Text tab renders a live preview with the FON font and exports
      it; Overview shows the FON inventory.
- [x] Image sets (`cut*`, `f_city*`, `c_alley0`, ...): detected as
      few-large-fixed-size entries and shown in the Tiles tab as an image
      grid with inspector and export.
- [x] UI smoke tests for FON font and image-set tabs.

### Phase 15 — rename + version bump (done)

- [x] Project renamed to **GTA Style Viewer**: package `gta-style-viewer`
      (v0.2.0), window title "GTA Style Viewer", wrapper `view-style`.
- [x] Env vars renamed to `GTA_STYLE_VIEWER_CONFIG` / `GTA_STYLE_VIEWER_PS1_DATA`
      / `GTA_STYLE_VIEWER_GTA1_DATA`, with the legacy `STY_VIEWER_*` names still
      accepted as fallbacks. Config dir is now `gta-style-viewer/last-file`.
- [x] README and PLAN rewritten for the GTA1 + GTA2 scope.

## Data policy and `.gitignore`

The following are ignored: `/data/`, `*.sty`, `*.gmp`, `*.g24`, `*.gry`,
`*.fon`, `*.scr`, `*.gxt`, `*.sdt`, `*.raw`, `*.wav`, `*.bik`, plus
`/target/` and editor state.

Never commit a file from a GTA1/GTA2 installation. The viewer reads the user's
own file from an arbitrary path.

## Local run acceptance

From the project directory:

```sh
cargo fmt --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
./target/release/gta-style-viewer "/path/to/GTA2/data/fstyle.sty"
```

Also verify the installed binary works outside the repository:

```sh
cargo install --path . --locked
cd ~
gta-style-viewer "/path/to/GTA2/data/fstyle.sty"
```

## GitHub checklist

The repository is initialized and published as a public GitHub repository
(the remote URL still uses the original `gta2-sty-viewer` name):

```text
https://github.com/leseman/gta2-sty-viewer
```

- [x] GitHub CLI authenticated as `leseman`
- [x] Git author identity configured from the GitHub account
- [x] Initial scaffold committed and pushed
- [x] `git ls-files` contains no game assets or binaries
- [x] README explains that the user must supply their own `.sty` file
- [x] CI passes on a clean clone (fmt, check, clippy, tests)
- [x] inspect the repository in the browser
- [x] make the repository public
