# GTA Style Viewer

A standalone viewer for the style files of **Grand Theft Auto 1** and
**Grand Theft Auto 2**:

- **GTA2 `.sty`** PC files, including the infamous `fstyle.sty` frontend file
  that generic STY viewers reject because it has no tiles, cars or map
  sections and uses a different font layout;
- **GTA2 PlayStation city styles** (`BIL.STY`, `STE.STY`, `WIL.STY` from the
  PS1 discs), whose table layout, 4-bit pixels, mirrored car sprites and
  image-based car deltas differ from the PC files;
- **GTA1 `.g24`** (24-bit) and **`.gry`** (8-bit) style files
  (`style001-003.g24` / `.gry`), showing the decoded 64×64 side and lid
  tiles;
- **GTA1 `.fon`** font files (`street1.fon`, `pager1.fon`, `big1.fon`, ...),
  with glyph grid, live text preview and export — and the `cut*` / `f_city*`
  `.fon` image sets (cutscene frames, city-select icons), shown as an image
  grid.

> **No game data is included in this repository.** You must own a copy of
> GTA1 and/or GTA2 and point the viewer at your own style files. The
> `.gitignore` deliberately excludes `.sty`, `.g24`, `.gry`, `.fon`, `.gmp`,
> `.scr`, `.gxt`, audio, movie and other game assets.

## Features

### GTA2 `.sty` files

- load a `.sty` file from the command line, a path field, a native file
  browser, or drag-and-drop;
- reopen the last successfully loaded file automatically;
- show the file header, section inventory, sprite ranges, fonts and palette
  summary;
- list the fonts in a file;
- display a font's glyph grid over a transparency checkerboard;
- inspect a selected glyph's character, sprite index, dimensions, source
  offset, palette and a zoomed preview;
- browse the non-font sprites in a file, with a category, dimensions, source
  offset, palette and zoomed preview for each sprite;
- browse the 992 city-style tiles in `wil.sty`, `ste.sty` and `bil.sty`, with
  the correct paged tile decoding, per-tile palettes and a zoomed inspector;
- open the PlayStation city styles (`BIL.STY`, `STE.STY`, `WIL.STY`) as well:
  their tables, 4-bit pixels, 8-bit mirrored car sprites, 32×32 tiles with
  their own palettes, per-sprite palettes and image-based car deltas are
  normalised to the same model as the PC files, so every tab works unchanged;
- filter tiles by their `SPEC` material, including ungrouped tiles and the
  community material names (`WATER`, `WOOD`, `METAL`, etc.), and see the
  material in the inspector;
- filter sprites by their `SPRB` category (`car`, `ped`, `code_obj`,
  `map_obj`, `user` or `font`);
- browse vehicles in a dedicated tab with a scrollable model list, preview and
  a scrollable inspector for all `CARI` properties, including community car
  codenames, traffic ratings, vehicle flags, door positions, sprite ranges and
  shared remap palettes;
- filter the vehicle list by recycling (`RECY`), so the models that appear in
  singleplayer traffic can be shown on their own;
- overlay vehicle turrets and hitboxes in the preview, and mark walk-in
  (“bus”) doors;
- select one or more car deltas by ID and typical use, with automatic conflict
  handling (for example a dent and a door combine, while two states of the same
  door replace each other) and a **Default** button to clear the selection;
  view them alone or overlaid on the vehicle, and recolour both with the
  selected remap palette;
- preview a selected sprite with its own palette or a shared car, ped,
  code-object, map-object, user or font remap palette, using colour-coded
  remap buttons;
- preview fonts and text with the shared font remap palettes, using the same
  bare-number remap buttons as the sprite tabs;
- browse virtual and physical palettes as 256-colour swatch grids, including
  the virtual-to-physical mapping and palette category;
- click a palette swatch to inspect it and show its index, `rgba(...)` value and
  hex colour below the grid;
- browse every physical palette of the file (64 per 64 KiB page), colour-coded
  with the average colour of the palette and marked when it is not referenced
  by `PALX`;
- see which sprites and virtual palettes use the selected physical palette;
- jump from a glyph, sprite or tile directly to its palette;
- preview text with the original bitmap fonts, with font, scale, alignment,
  upper-case, space-advance and checkerboard controls; by default it derives
  the space advance and line height from the font’s own metric glyphs;
- export font sheets, sprite sheets, individual glyphs, sprites, vehicles
  (including only the selected deltas), tiles and the text preview as PNG or
  BMP, with transparent, white, black or magenta sheet backgrounds; export
  palettes as PNG.

A `.sty` file is detected by its layout: PC files start with the `GBST`
header, PlayStation files are recognised by their end-of-tables marker. The
tabs, exports, filters and delta controls behave the same for both.

### GTA1 `.g24` / `.gry` style files

- browse the decoded 64×64 side and lid tiles (slots 0–255 side, 256+ lid),
  with a zoomed inspector and PNG/BMP export;
- `.g24` (24-bit CLUTs) and `.gry` (8-bit palette with 6-bit VGA colours,
  scaled to 8-bit) are both supported; the overview shows the style header
  inventory.

### GTA1 `.fon` font / image files

- browse the glyph grid (glyph 0 = `'!'` = 0x21), inspect and export
  individual glyphs or a whole sheet;
- render a live text preview with the original bitmap font and export it;
- the `cut*` / `f_city*` / `c_alley*` `.fon` image sets are detected and shown
  as an image grid in the Tiles tab.

## Requirements

- Rust (stable)
- macOS, Linux or Windows with a working `eframe`/`egui` backend

The project is being developed and tested on macOS.

## Build and run

From this directory:

```sh
cargo run --release -- "/path/to/GTA2/data/fstyle.sty"

# GTA1 examples:
cargo run --release -- "/path/to/GTA1/Game/gtadata/style001.g24"
cargo run --release -- "/path/to/GTA1/Game/gtadata/street1.fon"

# or use the convenience wrapper
./view-style "/path/to/GTA2/data/fstyle.sty"
```

Or build the binary and run it directly:

```sh
cargo build --release
./target/release/gta-style-viewer "/path/to/GTA2/data/fstyle.sty"
```

Install it once into `~/.cargo/bin`:

```sh
cargo install --path . --locked
gta-style-viewer "/path/to/GTA2/data/fstyle.sty"
```

If `~/.cargo/bin` is not on your `PATH` (as on the development Mac), use the
full path or add Cargo's bin directory to the shell:

```sh
~/.cargo/bin/gta-style-viewer "/path/to/GTA2/data/fstyle.sty"

# or, for the current shell:
export PATH="$HOME/.cargo/bin:$PATH"
```

You can also launch it without an argument, type a path into the field at the
top, choose **Browse…**, or drag a style file onto the window. If a local
`data/fstyle.sty` exists, the viewer loads it automatically when no argument is
given.

The viewer remembers the last file it loaded successfully and opens it again on
the next launch. The remembered path is stored in the platform configuration
directory:

- macOS: `~/Library/Application Support/gta-style-viewer/last-file`
- Linux: `$XDG_CONFIG_HOME/gta-style-viewer/last-file`, or `~/.config/...`
- Windows: `%APPDATA%\gta-style-viewer\last-file`

Set `GTA_STYLE_VIEWER_CONFIG` to a file path to override that location (the
legacy `STY_VIEWER_CONFIG` name is still accepted). A command-line argument
always takes priority over the remembered file.

## Exporting images

The Fonts, Sprites, Vehicles, Tiles and Text tabs can export their current
sheet, image or preview as PNG or BMP. Font and sprite sheets also offer
transparent, white, black or magenta backgrounds. Individual glyphs, sprites,
vehicles, tiles and FON entries can be saved from their inspectors, and the
Palettes tab exports the current virtual or physical palette as a PNG swatch
image. Use **Show palette** in an inspector to jump straight to the palette
used by that glyph, sprite or tile.

Exports go wherever you choose in the save dialog. They are not part of the
repository and never modify the source file.

## Data policy

This is a code-only project. Game files are never committed:

- `data/` is ignored.
- STY, G24, GRY, FON, GMP, SCR, GXT, SDT/RAW, WAV and BIK files are ignored by
  extension.
- Put your own game files anywhere outside this repository.
- The viewer only reads the file you point it at.

## Credits

The STY format parser was purely developed for research purposes. Most current
STY viewers cannot handle the fstyle.sty file format, this one does. The GTA1
G24/GRY/FON parsers follow the DMA CityScape Data Structure spec and the
Carnage3D reference implementation.

GTA1 and GTA2 are trademarks of Take-Two Interactive. This is an unofficial
reverse-engineering and preservation tool and is not affiliated with Rockstar
Games or DMA Design.

## License

MIT. See `LICENSE`.
