# GTA2 STY Viewer

A small, standalone viewer for GTA2 `.sty` style files. It is aimed at
`fstyle.sty`, the frontend style file that generic STY viewers reject because
it has no tiles, cars or map sections and uses a different font layout.

> **No game data is included in this repository.** You must own a copy of GTA2
> and point the viewer at your own `.sty` file. The `.gitignore` deliberately
> excludes `.sty`, `.gmp`, `.scr`, `.gxt`, audio, movie and other game assets.

## Status

Scaffold only at the moment. The viewer will be built in phases:

1. Load a `.sty` file and show its section inventory.
2. Browse the fonts and their glyphs, including `fstyle.sty`'s 14 fonts.
3. Inspect sprites and palettes.
4. Preview text with the original bitmap fonts.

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

You can also launch it without an argument and choose a file in the app once
the file-picker support is added.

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
