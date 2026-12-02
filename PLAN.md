# STY Viewer — project plan

A separate, standalone project for viewing GTA2 `.sty` files, with first-class
support for the frontend file `fstyle.sty`.

The repository contains **no GTA2 game data**. The user supplies the path to
their own copy of `fstyle.sty` (or another `.sty` file).

## Scope

- Native desktop application built with Rust and `eframe`/`egui`.
- Read-only STY parser, focused on the sections that `fstyle.sty` actually has.
- Font browser, glyph inspector, sprite/palette browser and text preview.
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

### Phase 1 — parser + basic viewer

- Standalone `sty` module: sections, palettes, sprites, fonts, glyph decoding.
- Load path from argv; optional drag-and-drop and path-entry field.
- Header/section summary.
- Font list and glyph grid with checkerboard background.
- Selected-glyph inspector (sprite index, dimensions, character, zoom).
- Empty glyph slots, one-glyph fonts and missing sections handled without panic.

### Phase 2 — browsing and preview

- Sprite browser for the 44 non-font sprites.
- Physical/virtual palette browser.
- Text preview using the bitmap font and a fallback for missing characters.

### Phase 3 — polish and publishing

- Optional BMP/PNG font-sheet export.
- README screenshots and usage examples.
- CI: fmt, check, tests.
- GitHub publication: code-only, no game data, no built binaries.

## Data policy and `.gitignore`

The following are ignored: `/data/`, `*.sty`, `*.gmp`, `*.scr`, `*.gxt`,
`*.sdt`, `*.raw`, `*.wav`, `*.bik`, plus `/target/` and editor state.

Never commit a file from a GTA2 installation. The viewer reads the user's own
file from an arbitrary path.

## Local run acceptance

From the project directory:

```sh
cargo fmt --check
cargo check --all-targets
cargo test
cargo build --release
./target/release/sty-viewer "/path/to/GTA2/data/fstyle.sty"
```

Also verify the installed binary works outside the repository:

```sh
cargo install --path . --locked
cd ~
sty-viewer "/path/to/GTA2/data/fstyle.sty"
```

## GitHub checklist

The machine has Homebrew and the GitHub CLI (`gh`) installed. The remaining
steps need the user's GitHub login:

```sh
# 1. Authenticate once (opens the browser / device flow).
gh auth login --hostname github.com --git-protocol https --web

# 2. Set the Git author from the authenticated account.
login=$(gh api user --jq .login)
id=$(gh api user --jq .id)
name=$(gh api user --jq '.name // .login')
git config user.name "$name"
git config user.email "${id}+${login}@users.noreply.github.com"

# 3. Commit the scaffold.
git add -A
git commit -m "Initial STY viewer scaffold"

# 4. Create the repository (private first) and push.
gh repo create sty-viewer --private --source=. --remote=origin --push
```

After that:

- [ ] `git ls-files` contains no game assets or binaries
- [ ] README explains that the user must supply their own `.sty` file
- [ ] CI passes on a clean clone
- [ ] inspect the repository in the browser
- [ ] optionally make the repository public after the audit:
      `gh repo edit --visibility public --accept-visibility-change-consequences`
