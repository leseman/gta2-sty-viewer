# GTA2 STY Viewer

A small, standalone viewer for GTA2 `.sty` style files. It is aimed at
`fstyle.sty`, the frontend style file that generic STY viewers reject because
it has no tiles, cars or map sections and uses a different font layout.

> **No game data is included in this repository.** You must own a copy of GTA2
> and point the viewer at your own `.sty` file. The `.gitignore` deliberately
> excludes `.sty`, `.gmp`, `.scr`, `.gxt`, audio, movie and other game assets.

## Status

Phase 2 is implemented. The viewer can:

- load a `.sty` file from the command line, a path field, or drag-and-drop;
- show the file header, section inventory, sprite ranges, fonts and palette
  summary;
- list the fonts in a file, including `fstyle.sty`'s 14 fonts;
- display a font's glyph grid over a transparency checkerboard;
- inspect a selected glyph's character, sprite index, dimensions, source
  offset, palette and a zoomed preview;
- browse the non-font sprites in a file, with a category, dimensions, source
  offset, palette and zoomed preview for each sprite;
- browse virtual and physical palettes as 256-colour swatch grids, including
  the virtual-to-physical mapping and the list of used physical palettes;
- preview text with the original bitmap fonts, with font, scale, upper-case,
  space-advance and checkerboard controls;
- hide empty glyph slots and handle one-glyph fonts, empty slots or styles
  without tiles without failing.

Planned next:

1. Add font-sheet and sprite-sheet export.
2. Add palette export and sprite-to-palette cross-linking.
3. Add text alignment and multi-line spacing options.
4. Polish the UI and add screenshots to the README.

## Requirements

- Rust (stable)
- macOS, Linux or Windows with a working `eframe`/`egui` backend

The project is being developed and tested on macOS.

## Build and run

From this directory:

```sh
cargo run --release -- "/path/to/GTA2/data/fstyle.sty"

# or use the convenience wrapper
./view-sty "/path/to/GTA2/data/fstyle.sty"
```

Or build the binary and run it directly:

```sh
cargo build --release
./target/release/sty-viewer "/path/to/GTA2/data/fstyle.sty"
```

Install it once into `~/.cargo/bin`:

```sh
cargo install --path . --locked
sty-viewer "/path/to/GTA2/data/fstyle.sty"
```

If `~/.cargo/bin` is not on your `PATH` (as on the development Mac), use the
full path or add Cargo's bin directory to the shell:

```sh
~/.cargo/bin/sty-viewer "/path/to/GTA2/data/fstyle.sty"

# or, for the current shell:
export PATH="$HOME/.cargo/bin:$PATH"
```

You can also launch it without an argument, type a path into the field at the
top, or drag a `.sty` file onto the window. If a local `data/fstyle.sty` exists,
the viewer loads it automatically when no argument is given.

## Data policy

This is a code-only project. Game files are never committed:

- `data/` is ignored.
- STY, GMP, SCR, GXT, SDT/RAW, WAV and BIK files are ignored by extension.
- Put your own game files anywhere outside this repository.
- The viewer only reads the file you point it at.

## Credits

The STY format research and the original parser prototype were developed in the
author's separate GTA2 reverse-engineering project. This repository contains
only the standalone viewer. See `PLAN.md` for the format notes and phases.

GTA2 is a trademark of Take-Two Interactive. This is an unofficial
reverse-engineering and preservation tool and is not affiliated with Rockstar
Games or DMA Design.

## License

MIT. See `LICENSE`.
