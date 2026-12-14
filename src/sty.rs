//! GTA2 STY style-file parser.
//!
//! This is a deliberately small, read-only parser for the parts of the format
//! that the viewer needs: sections, palettes, tiles, sprites, fonts and glyph
//! decoding. It supports the city-style `TILE` graphics, but does not require
//! them or the other city-only sections (`SPEC`, `CARI`, ...) to be present,
//! so the frontend file `fstyle.sty` remains fully supported.
//!
//! Two file layouts are supported:
//!
//! PC files (`StyKind::Pc`):
//!
//! ```text
//! header:  "GBST" (4 bytes) + version (u16 little-endian)
//! section: type (4 bytes) + size (u32 little-endian) + data (size bytes)
//! ```
//!
//! PlayStation files (`StyKind::PlayStation`, `BIL.STY`/`STE.STY`/`WIL.STY` on
//! the PS1 discs) have no header and no chunks: a run of tables, an end
//! marker, then the pixel data, all little-endian. The tables are normalised
//! into the same model the PC parser derives from its sections, so the rest
//! of the viewer is format-agnostic. Sprite pixels are 4-bit (two pixels per
//! byte, low nibble left) except 8-bit car sprites; cars normally store only
//! their left half and are mirrored, and their deltas are small images that
//! are converted to the PC's changed-pixel runs on a padded car sprite.
//!
//! Sprite pixels are indices into a palette. On PC, `PALB` stores palette
//! counts, `PALX` maps virtual palettes to physical palettes and `PPAL`
//! stores the physical palettes as BGRA columns in 64 KiB pages. On
//! PlayStation, every sprite names its palette directly and the palette
//! lines (256-entry 15-bit colours) start a fixed 7½ sprite pages after the
//! sprite data — the video memory layout — and run to the tile data.

const TILE_WIDTH: usize = 64;
const TILE_HEIGHT: usize = 64;
const TILE_PAGE_SIZE: usize = 256 * 256;
const TILES_PER_PAGE: usize = 16;
const MAX_TILE_COUNT: usize = 992;
const TILE_ID_COUNT: usize = 1024;

/// PlayStation sprite pages are 64 KiB, 256 bytes by 256 rows.
const PSX_PAGE_SIZE: usize = 0x10000;
/// The sprite pages span seven full pages and half an eighth; the palette
/// lines are uploaded right after them in video memory, in every city.
const PSX_SPRITE_REGION_SIZE: usize = 7 * PSX_PAGE_SIZE + PSX_PAGE_SIZE / 2;
/// PlayStation tile blocks: 6 blocks of 0x8800 bytes end every PS1 file.
const PSX_TILE_BLOCKS: usize = 6;
const PSX_TILE_BLOCK_SIZE: usize = 0x8800;
const PSX_TILES_PER_BLOCK: usize = 64;
const PSX_TILE_SIZE: usize = 32;
/// Each PlayStation palette line holds 256 15-bit colours (512 bytes).
const PSX_PALETTE_SIZE: usize = 0x200;
/// The car-remap count declared by the PlayStation car info header.
const PSX_CAR_REMAP_COUNT: usize = 37;
/// The '!', '"' and '$' records of the mission font (bytes `w`, `h`,
/// `w_pixels`, `flags`), which are identical in all three cities and anchor
/// the sprite index table.
const PSX_FONT1_SIGNATURE: [[u8; 4]; 3] = [[2, 16, 3, 0], [3, 16, 5, 0], [3, 16, 6, 0]];

/// Which file layout a parsed STY file uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyKind {
    /// PC `GBST` chunked file.
    Pc,
    /// PlayStation table file (`BIL.STY`, `STE.STY` or `WIL.STY`).
    PlayStation,
}

/// The blank glyph whose sprite width is used as the space advance.
pub const FONT_SPACE_GLYPH: usize = 77;
/// The glyph whose sprite height is used as the line height.
pub const FONT_LINE_HEIGHT_GLYPH: usize = 32;

/// The first surface group stored in `SPEC`.
pub const SPEC_FIRST_GROUP: u8 = 2;
/// The number of surface groups stored in `SPEC` (groups 2 through 10).
pub const SPEC_GROUP_COUNT: usize = 9;
/// Community names for the `SPEC` surface/material groups 2 through 10.
pub const SPEC_MATERIALS: [&str; SPEC_GROUP_COUNT] = [
    "GRASS_DIRT",
    "ROAD_SPECIAL",
    "WATER",
    "ELECTRIFIED",
    "ELECTRIFIED_PLATFORM",
    "WOOD",
    "METAL",
    "METAL_WALL",
    "GRASS_DIRT_WALL",
];

/// The community material name of a `SPEC` group, or `None` when ungrouped.
pub fn spec_material_name(group: u8) -> Option<&'static str> {
    let index = group.checked_sub(SPEC_FIRST_GROUP)?;
    SPEC_MATERIALS.get(usize::from(index)).copied()
}

/// One section of a STY file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StySection {
    pub section_type: [u8; 4],
    pub data: Vec<u8>,
}

impl StySection {
    /// The section name as text, e.g. `PPAL` or `FONB`.
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.section_type).into_owned()
    }
}

/// One font of the `FONB` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyFontInfo {
    /// First glyph sprite of the font, relative to the font sprite range.
    pub base: u16,
    /// Number of glyph sprites in the font.
    pub size: u16,
}

/// One `SPRX` sprite-table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteEntry {
    /// Offset of the first pixel row in `SPRG`.
    pub data_ptr: usize,
    pub width: u16,
    pub height: u16,
}

impl SpriteEntry {
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// A decoded sprite: RGBA8 pixels, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StySprite {
    pub width: u16,
    pub height: u16,
    /// `width * height * 4` bytes in RGBA order.
    pub pixels: Vec<u8>,
}

impl StySprite {
    /// An empty sprite with the given dimensions.
    pub fn blank(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    /// Whether the decoded sprite contains at least one opaque pixel.
    pub fn has_visible_pixels(&self) -> bool {
        self.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] != 0)
    }

    /// Apply a delta's palette indices, replacing pixels in place.
    pub(crate) fn apply_delta(
        mut self,
        palettes: &PaletteData,
        virtual_palette: u16,
        delta: &StyCarDelta,
    ) -> Self {
        let colours = palettes.rgb_palette(virtual_palette);
        let mut position = 0usize;
        for instruction in &delta.instructions {
            position += instruction.offset as usize;
            for &colour_index in &instruction.data {
                let x = position % 256;
                let y = position / 256;
                position += 1;
                if x >= self.width as usize || y >= self.height as usize {
                    continue;
                }

                let destination = (y * self.width as usize + x) * 4;
                if colour_index == 0 {
                    self.pixels[destination..destination + 4].fill(0);
                } else {
                    let [red, green, blue] = colours[colour_index as usize];
                    self.pixels[destination] = red;
                    self.pixels[destination + 1] = green;
                    self.pixels[destination + 2] = blue;
                    self.pixels[destination + 3] = 255;
                }
            }
        }
        self
    }

    /// Crop to a rectangle, returning `None` for an empty intersection.
    pub(crate) fn cropped(&self, x: usize, y: usize, width: usize, height: usize) -> Option<Self> {
        let sprite_width = self.width as usize;
        let sprite_height = self.height as usize;
        let x = x.min(sprite_width);
        let y = y.min(sprite_height);
        let width = width.min(sprite_width.saturating_sub(x));
        let height = height.min(sprite_height.saturating_sub(y));
        if width == 0 || height == 0 {
            return None;
        }

        let mut pixels = Vec::with_capacity(width * height * 4);
        for line in y..y + height {
            let source = (line * sprite_width + x) * 4;
            let length = width * 4;
            pixels.extend_from_slice(&self.pixels[source..source + length]);
        }

        Some(Self {
            width: width as u16,
            height: height as u16,
            pixels,
        })
    }
}

/// Community labels for the six `SPRB` sprite categories.
pub const SPRITE_CATEGORY_LABELS: [&str; 6] = ["car", "ped", "code_obj", "map_obj", "user", "font"];

/// Which palette should be used to decode a sprite.
///
/// Normal sprites use their own palette. Remapped sprites share one of the
/// palette categories declared by `PALB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpritePalette {
    Own,
    CarRemap(u8),
    PedRemap(u8),
    CodeObjectRemap(u8),
    MapObjectRemap(u8),
    UserRemap(u8),
    FontRemap(u8),
}

/// The `PALB` palette categories, in file order.
pub const PALETTE_CATEGORY_NAMES: [&str; 8] = [
    "Tile",
    "Sprite",
    "Car remap",
    "Ped remap",
    "Code-object remap",
    "Map-object remap",
    "User remap",
    "Font remap",
];

/// Palette lookup data extracted from `PALB`, `PALX` and `PPAL`.
#[derive(Debug, Clone)]
pub struct PaletteData {
    /// Palette counts from `PALB`, in file order.
    pub counts: [u16; 8],
    /// Cumulative palette bases computed from `counts`.
    pub bases: [u16; 8],
    /// `PALX`: virtual palette -> physical palette number.
    pub phys_palette: Vec<u16>,
    /// `PPAL`: physical palette page data.
    pub ppal: Vec<u8>,
}

impl PaletteData {
    /// The virtual palette base used by tiles (zero in the shipped styles).
    pub fn tile_base(&self) -> u16 {
        self.bases[0]
    }

    /// The virtual palette base used by ordinary sprites.
    pub fn sprite_base(&self) -> u16 {
        self.bases[1]
    }

    /// The virtual palette used by a tile index.
    pub fn tile_virtual_palette(&self, index: usize) -> u16 {
        self.tile_base().wrapping_add(index as u16)
    }

    /// The physical palette for a virtual palette number.
    pub fn physical_palette(&self, virtual_palette: u16) -> Option<u16> {
        self.phys_palette.get(virtual_palette as usize).copied()
    }

    /// The virtual palette base used by shared car-remap palettes.
    pub fn car_remap_base(&self) -> u16 {
        self.bases[2]
    }

    /// The virtual palette base used by shared ped-remap palettes.
    pub fn ped_remap_base(&self) -> u16 {
        self.bases[3]
    }

    /// The virtual palette base used by shared code-object-remap palettes.
    pub fn code_object_remap_base(&self) -> u16 {
        self.bases[4]
    }

    /// The virtual palette base used by shared map-object-remap palettes.
    pub fn map_object_remap_base(&self) -> u16 {
        self.bases[5]
    }

    /// The virtual palette base used by shared user remap palettes.
    pub fn user_remap_base(&self) -> u16 {
        self.bases[6]
    }

    /// The virtual palette base used by shared font remap palettes.
    pub fn font_remap_base(&self) -> u16 {
        self.bases[7]
    }

    /// The virtual palette used by a shared car-remap palette number.
    pub fn car_remap_virtual_palette(&self, remap: u8) -> u16 {
        self.car_remap_base().wrapping_add(remap as u16)
    }

    /// The virtual palette used by a shared ped-remap palette number.
    pub fn ped_remap_virtual_palette(&self, remap: u8) -> u16 {
        self.ped_remap_base().wrapping_add(remap as u16)
    }

    /// The virtual palette used by a shared code-object-remap palette number.
    pub fn code_object_remap_virtual_palette(&self, remap: u8) -> u16 {
        self.code_object_remap_base().wrapping_add(remap as u16)
    }

    /// The virtual palette used by a shared map-object-remap palette number.
    pub fn map_object_remap_virtual_palette(&self, remap: u8) -> u16 {
        self.map_object_remap_base().wrapping_add(remap as u16)
    }

    /// The virtual palette used by a shared user remap palette number.
    pub fn user_remap_virtual_palette(&self, remap: u8) -> u16 {
        self.user_remap_base().wrapping_add(remap as u16)
    }

    /// The virtual palette used by a shared font remap palette number.
    pub fn font_remap_virtual_palette(&self, remap: u8) -> u16 {
        self.font_remap_base().wrapping_add(remap as u16)
    }

    /// The category and local palette number of a virtual palette.
    ///
    /// The labels follow the `PALB` category order: tiles, sprites and the
    /// car, ped, code-object, map-object, user and font remap groups.
    pub fn palette_category(&self, virtual_palette: u16) -> Option<(&'static str, u16)> {
        let mut start = 0u32;
        for (index, count) in self.counts.iter().enumerate() {
            let end = start + u32::from(*count);
            let virtual_palette = u32::from(virtual_palette);
            if virtual_palette >= start && virtual_palette < end {
                return Some((
                    PALETTE_CATEGORY_NAMES[index],
                    (virtual_palette - start) as u16,
                ));
            }
            start = end;
        }
        None
    }

    /// The virtual palette used by a sprite index.
    pub fn sprite_virtual_palette(&self, index: usize) -> u16 {
        self.sprite_base().wrapping_add(index as u16)
    }

    /// Virtual palette numbers that map to `physical`, grouped by `PALB`
    /// category.
    ///
    /// The numbers are relative to their category, so the `Sprite` category
    /// lists global sprite indices, the `Tile` category lists tile indices and
    /// the remap categories list remap indices.
    pub fn virtual_palettes_using_physical(&self, physical: u16) -> Vec<(&'static str, Vec<u16>)> {
        let mut usage = Vec::new();
        for (category, count) in self.counts.iter().enumerate() {
            let base = self.bases[category];
            let ids: Vec<u16> = (0..*count)
                .filter(|local| self.physical_palette(base.wrapping_add(*local)) == Some(physical))
                .collect();
            if !ids.is_empty() {
                usage.push((PALETTE_CATEGORY_NAMES[category], ids));
            }
        }
        usage
    }

    /// Whether any virtual palette refers to `physical`.
    pub fn physical_palette_is_used(&self, physical: u16) -> bool {
        self.phys_palette.contains(&physical)
    }

    /// Number of physical palettes in `PPAL` (64 palettes per 64 KiB page).
    pub fn physical_palette_count(&self) -> usize {
        self.ppal.len() / 1024
    }

    /// Read one RGB colour from a physical palette.
    pub fn colour(&self, physical_palette: u16, colour: usize) -> [u8; 3] {
        physical_colour(&self.ppal, physical_palette as usize, colour)
    }

    /// Build all 256 RGB colours of a virtual palette.
    pub fn rgb_palette(&self, virtual_palette: u16) -> [[u8; 3]; 256] {
        let mut palette = [[0u8; 3]; 256];
        let Some(physical) = self.physical_palette(virtual_palette) else {
            return palette;
        };
        for (index, colour) in palette.iter_mut().enumerate() {
            *colour = self.colour(physical, index);
        }
        palette
    }
}

/// The characters of the game's extended character set and their glyph index.
///
/// Glyphs 0-93 are printable ASCII from `!` (0) to `~` (93). Glyph 94 is
/// unused. Glyphs 95-143 are the extended characters below.
pub const FONT_CHARSET: &[(char, u16)] = &[
    ('À', 95),
    ('Á', 96),
    ('Â', 97),
    ('Ä', 98),
    ('Æ', 99),
    ('Ç', 100),
    ('È', 101),
    ('É', 102),
    ('Ê', 103),
    ('Ë', 104),
    ('Ì', 105),
    ('Í', 106),
    ('Î', 107),
    ('Ï', 108),
    ('Ò', 109),
    ('Ó', 110),
    ('Ô', 111),
    ('Ö', 112),
    ('Ù', 113),
    ('Ú', 114),
    ('Û', 115),
    ('Ü', 116),
    ('ß', 117),
    ('à', 118),
    ('á', 119),
    ('â', 120),
    ('ä', 121),
    ('æ', 122),
    ('ç', 123),
    ('è', 124),
    ('é', 125),
    ('ê', 126),
    ('ë', 127),
    ('ì', 128),
    ('í', 129),
    ('î', 130),
    ('ï', 131),
    ('ò', 132),
    ('ó', 133),
    ('ô', 134),
    ('ö', 135),
    ('ù', 136),
    ('ú', 137),
    ('û', 138),
    ('ü', 139),
    ('Ñ', 140),
    ('ñ', 141),
    ('¿', 142),
    ('¡', 143),
];

/// The character displayed in a glyph slot, when there is one.
pub fn char_for_glyph(glyph: usize) -> Option<char> {
    match glyph {
        0..=93 => char::from_u32(glyph as u32 + 33),
        94 => None,
        _ => FONT_CHARSET
            .iter()
            .find(|(_, index)| *index as usize == glyph)
            .map(|(ch, _)| *ch),
    }
}

/// The glyph index of a character in the game character set.
pub fn glyph_for_char(ch: char) -> Option<usize> {
    if ch.is_ascii() {
        (ch as u32).checked_sub(33).map(|glyph| glyph as usize)
    } else {
        FONT_CHARSET
            .iter()
            .find(|(candidate, _)| *candidate == ch)
            .map(|(_, glyph)| *glyph as usize)
    }
}

/// One door entry of a `CARI` record: the entry position relative to the car.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyCarDoor {
    pub x: i8,
    pub y: i8,
}

impl StyCarDoor {
    /// Whether this door uses the special "walk-in"/bus representation.
    ///
    /// The style file marks these doors by storing an X outside ±64. The
    /// game adjusts that X by ±64 before using it.
    pub fn bus(&self) -> bool {
        self.x > 64 || self.x < -64
    }

    /// The X position after the walk-in adjustment.
    pub fn adjusted_x(&self) -> i8 {
        if self.x > 64 {
            self.x - 64
        } else if self.x < -64 {
            self.x + 64
        } else {
            self.x
        }
    }
}

/// One run of changed pixels stored in `DELS`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyDeltaInstruction {
    /// Offset from the previous changed pixel.
    pub offset: u16,
    /// Palette indices to write, one byte per pixel.
    pub data: Vec<u8>,
}

/// One delta image stored for a car sprite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyCarDelta {
    /// Local sprite number within the car sprite range.
    pub sprite: u16,
    pub instructions: Vec<StyDeltaInstruction>,
}

impl StyCarDelta {
    /// The bounding box of all changed pixels.
    ///
    /// Delta positions use the game's 256-byte row stride. The result is
    /// `(x, y, width, height)` and covers every pixel written by the delta,
    /// even when that pixel is written with palette index zero.
    pub fn bounds(&self) -> Option<(usize, usize, usize, usize)> {
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0;
        let mut max_y = 0;
        let mut any = false;

        let mut position = 0usize;
        for instruction in &self.instructions {
            position += instruction.offset as usize;
            for _ in &instruction.data {
                let x = position % 256;
                let y = position / 256;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                any = true;
                position += 1;
            }
        }

        any.then(|| (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
    }
}

/// Combine two pixel bounding boxes into their union.
fn union_bounds(
    a: (usize, usize, usize, usize),
    b: (usize, usize, usize, usize),
) -> (usize, usize, usize, usize) {
    let x = a.0.min(b.0);
    let y = a.1.min(b.1);
    let right = (a.0 + a.2).max(b.0 + b.2);
    let bottom = (a.1 + a.3).max(b.1 + b.3);
    (x, y, right - x, bottom - y)
}

/// Typical use of the first delta IDs, as documented by the game/community.
pub fn car_delta_use(id: usize) -> &'static str {
    match id {
        0 => "rear right dent",
        1 => "rear left dent",
        2 => "front left dent",
        3 => "front right dent",
        4 => "windscreen damage",
        5 => "left brake light",
        6 => "left headlight",
        7 => "left front door #1",
        8 => "left front door #2",
        9 => "left front door #3",
        10 => "left front door #4",
        11 => "left back door #1",
        12 => "left back door #2",
        13 => "left back door #3",
        14 => "left back door #4",
        15 => "emergency lights #1 / roof decal",
        16 => "emergency lights #2",
        17 => "right rear emergency light",
        18 => "left rear emergency light",
        22 => "right brake light (mirror)",
        23 => "right headlight (mirror)",
        24 => "right front door #1",
        25 => "right front door #2",
        26 => "right front door #3",
        27 => "right front door #4",
        28 => "right back door #1",
        29 => "right back door #2",
        30 => "right back door #3",
        31 => "right back door #4",
        _ => "unknown",
    }
}

/// Delta IDs that change the same part of a car and cannot be combined.
///
/// A car can only show one state per part, so for example the four left front
/// door deltas exclude each other while a dent and a door can be combined.
pub const DELTA_CONFLICT_GROUPS: &[&[usize]] = &[
    &[7, 8, 9, 10],    // left front doors
    &[11, 12, 13, 14], // left back doors
    &[24, 25, 26, 27], // right front doors
    &[28, 29, 30, 31], // right back doors
];

/// Whether two delta IDs change the same part and cannot be combined.
pub fn car_deltas_conflict(first: usize, second: usize) -> bool {
    DELTA_CONFLICT_GROUPS
        .iter()
        .any(|group| group.contains(&first) && group.contains(&second))
}

/// One variable-length record of the `CARI` section.
///
/// `sprite` is the sprite number *within the car sprite range*, computed with
/// the game's running-counter rule. It is not the raw byte stored in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyCarInfo {
    pub model: u8,
    pub sprite: u8,
    pub collision_width: u8,
    pub collision_height: u8,
    pub num_remaps: u8,
    pub passengers: u8,
    pub wreck: u8,
    pub rating: u8,
    pub front_wheel_offset: i8,
    pub rear_wheel_offset: i8,
    pub front_window_offset: i8,
    pub rear_window_offset: i8,
    pub info_flags: u8,
    pub info_flags_2: u8,
    /// Shared car-remap palette numbers, in file order.
    pub remaps: Vec<u8>,
    pub doors: Vec<StyCarDoor>,
}

/// Community codenames for car model IDs.
///
/// Empty entries are model IDs that have no known codename.
pub const CAR_MODEL_NAMES: [&str; 87] = [
    "ALFA",
    "ALLARD",
    "AMDB4",
    "APC",
    "BANKVAN",
    "BMW",
    "BOXCAR",
    "BOXTRUCK",
    "BUG",
    "",
    "BUICK",
    "BUS",
    "COPCAR",
    "DART",
    "EDSEL",
    "",
    "FIAT",
    "FIRETRUK",
    "GRAHAM",
    "GT24640",
    "",
    "GTRUCK",
    "GUNJEEP",
    "HOTDOG",
    "HOTDOG_D1",
    "HOTDOG_D2",
    "HOTDOG_D3",
    "ICECREAM",
    "ISETLIMO",
    "ISETTA",
    "JEEP",
    "JEFFREY",
    "LIMO",
    "LIMO2",
    "MEDICAR",
    "MERC",
    "MESSER",
    "MIURA",
    "MONSTER",
    "MORGAN",
    "MORRIS",
    "PICKUP",
    "RTYPE",
    "",
    "SPIDER",
    "SPRITE",
    "STINGRAY",
    "STRATOS",
    "STRATOSB",
    "STRIPETB",
    "STYPE",
    "STYPECAB",
    "SWATVAN",
    "T2000GT",
    "TANK",
    "TANKER",
    "TAXI",
    "TBIRD",
    "TOWTRUCK",
    "TRAIN",
    "TRAINCAB",
    "TRAINFB",
    "TRANCEAM",
    "TRUKCAB1",
    "TRUKCAB2",
    "TRUKCONT",
    "TRUKTRNS",
    "TVVAN",
    "VAN",
    "VESPA",
    "VTYPE",
    "WBTWIN",
    "WRECK0",
    "WRECK1",
    "WRECK2",
    "WRECK3",
    "WRECK4",
    "WRECK5",
    "WRECK6",
    "WRECK7",
    "WRECK8",
    "WRECK9",
    "XK120",
    "ZCX5",
    "EDSELFBI",
    "HOTDOG_D4",
    "KRSNABUS",
];

/// The community codename of a car model, if one is known.
pub fn car_model_name(model: u8) -> Option<&'static str> {
    CAR_MODEL_NAMES
        .get(usize::from(model))
        .filter(|name| !name.is_empty())
        .copied()
}

/// The traffic-rating name of a `CARI` rating byte.
pub fn car_rating_name(rating: u8) -> Option<&'static str> {
    match rating {
        1 => Some("bad"),
        2 => Some("bad ×2"),
        3 => Some("bad ×3"),
        11 => Some("average"),
        12 => Some("average ×2"),
        13 => Some("average ×3"),
        21 => Some("good"),
        22 => Some("good ×2"),
        23 => Some("good ×3"),
        99 => Some("doesn't appear"),
        _ => None,
    }
}

/// Flag names and descriptions for the `CARI` `info_flags` byte.
pub const CAR_INFO_FLAGS: [(u8, &str, &str); 8] = [
    (0x01, "ped_jump", "too high for a ped to jump"),
    (
        0x02,
        "emerg_lights",
        "has emergency lights (e.g. police car)",
    ),
    (
        0x04,
        "roof_lights",
        "has roof lights (come on with headlights)",
    ),
    (0x08, "cab", "can be used as an artic cab"),
    (0x10, "trailer", "can be used as an artic trailer"),
    (0x20, "forhire_lights", "has for-hire lights (e.g. taxi)"),
    (0x40, "roof_decal", "has a roof decal (e.g. TV van)"),
    (0x80, "rear_emerg_lights", "has rear emergency lights"),
];

/// Flag names and descriptions for the `CARI` `info_flags_2` byte.
pub const CAR_INFO_FLAGS_2: [(u8, &str, &str); 2] = [
    (0x01, "collide_over", "can drive over other cars"),
    (0x02, "popup", "has popup headlights"),
];

/// Community-known turret sprite for a car model.
#[derive(Debug, Clone, Copy)]
pub struct StyCarTurret {
    pub model: u8,
    /// Local sprite ID within the code-object sprite range.
    pub object_id: u16,
    /// Offset from the centre of the car sprite, in sprite pixels.
    pub x_offset: i8,
    pub y_offset: i8,
    /// Rotation in radians; positive is clockwise in egui.
    pub rotation: f32,
}

/// Turret sprites used by the shipped vehicles.
///
/// This is community metadata rather than part of `CARI`; it matches the
/// known turret overlays used by viewers and the game.
pub const CAR_TURRETS: [StyCarTurret; 3] = [
    StyCarTurret {
        model: 17,
        object_id: 278,
        x_offset: 0,
        y_offset: 8,
        rotation: std::f32::consts::PI,
    },
    StyCarTurret {
        model: 22,
        object_id: 285,
        x_offset: 0,
        y_offset: -17,
        rotation: 0.0,
    },
    StyCarTurret {
        model: 54,
        object_id: 546,
        x_offset: 0,
        y_offset: 8,
        rotation: 0.0,
    },
];

/// The known turret for a car model, if any.
pub fn car_turret(model: u8) -> Option<&'static StyCarTurret> {
    CAR_TURRETS.iter().find(|turret| turret.model == model)
}

/// One two-byte record of the `OBJI` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyObjectInfo {
    pub object_type: u8,
    /// Number of sprites used by this object type.
    pub sprites: u8,
}

/// Geometry of one PlayStation sprite record.
///
/// Sprite and car-delta-piece records share the same 8-byte format: a `u32`
/// address (`page << 16 | y << 8 | x`, in bytes), the row width in bytes, the
/// height, the pixel width for odd 4-bit sprites (`0` means twice the byte
/// width) and flags (bit 0: only the left half is stored, mirrored).
#[derive(Debug, Clone, Copy)]
struct PsxSource {
    /// Offset of the first stored pixel row within the page data.
    data_ptr: usize,
    /// Stored bytes per row.
    row_bytes: u16,
    /// Stored pixels per row, before mirroring and padding.
    stored_width: u16,
    /// Final width in pixels, including mirroring and delta padding.
    width: u16,
    height: u16,
    /// Leading transparent padding added around car sprites for deltas.
    pad_x: u16,
    pad_y: u16,
    /// Two 4-bit pixels per byte, low nibble left.
    four_bit: bool,
    /// The stored image is the left half; the right half mirrors it.
    mirror: bool,
}

/// The parsed tables of a PlayStation STY file.
#[derive(Debug, Clone)]
struct PsxTables {
    sprite_counts: [u16; 6],
    /// One record per global sprite, in file order.
    sources: Vec<PsxSource>,
    /// The palette number of every sprite, then of every remap (car, ped,
    /// ...), as listed in the file.
    palette_numbers: Vec<u16>,
    /// Palette numbers of the shared car remaps (the first 37 remap entries).
    car_remaps: Vec<u16>,
    /// Palette numbers of the shared ped remaps (up to where the car remaps
    /// repeat).
    ped_remaps: Vec<u16>,
    /// Raw 15-bit colours of every palette line, 256 entries each.
    palettes: Vec<Vec<u16>>,
    fonts: Vec<StyFontInfo>,
    /// Car info records, byte-identical to the PC `CARI` chunk.
    car_info: Vec<u8>,
    /// Car deltas converted to PC-style changed-pixel runs on the padded car
    /// sprites.
    deltas: Vec<StyCarDelta>,
    recycled: Vec<u8>,
    /// The nine zero-terminated tile material lists (`SPEC`).
    material_groups: Vec<Vec<u16>>,
    /// The six raw tile blocks (tile pixels plus per-tile palettes).
    tiles: Vec<u8>,
    /// The sprite page bytes, from the end-of-tables marker to the tiles.
    pixel: Vec<u8>,
    /// The number of car delta piece records.
    delta_pieces: usize,
}

impl PsxTables {
    /// Number of palette lines stored in the file.
    fn palette_count(&self) -> usize {
        self.palettes.len()
    }
}

/// A parsed STY file.
#[derive(Debug, Clone)]
pub struct StyFile {
    pub version: u16,
    pub kind: StyKind,
    pub sections: Vec<StySection>,
    psx: Option<PsxTables>,
}

impl StyFile {
    /// Parse a STY file, either the PC chunked layout or the PlayStation
    /// table layout.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() >= 6 && &data[0..4] == b"GBST" {
            Self::parse_pc(data)
        } else if psx_find_pixel_base(data).is_some() {
            Self::parse_ps1(data)
        } else {
            Err("Not a valid STY file (missing GBST magic)".to_string())
        }
    }

    /// The file layout of this STY file.
    pub fn kind(&self) -> StyKind {
        self.kind
    }

    /// The pixel dimensions of one tile.
    pub fn tile_size(&self) -> (u16, u16) {
        if self.psx.is_some() {
            (PSX_TILE_SIZE as u16, PSX_TILE_SIZE as u16)
        } else {
            (TILE_WIDTH as u16, TILE_HEIGHT as u16)
        }
    }

    /// The number of car delta piece records (PlayStation files only).
    pub fn delta_piece_count(&self) -> Option<usize> {
        self.psx.as_ref().map(|psx| psx.delta_pieces)
    }

    /// A compact one-line inventory of the PlayStation table layout, or the
    /// PC section count.
    pub fn table_summary(&self) -> String {
        match &self.psx {
            Some(psx) => format!(
                "{} sprites, {} fonts, {} palettes, {} tiles",
                psx.sources.len(),
                psx.fonts.len(),
                psx.palette_count(),
                psx.tiles.len() / PSX_TILE_BLOCK_SIZE * PSX_TILES_PER_BLOCK,
            ),
            None => self.sections.len().to_string(),
        }
    }

    /// Parse the PC `GBST` sections from raw file data.
    fn parse_pc(data: &[u8]) -> Result<Self, String> {
        let version = u16::from_le_bytes([data[4], data[5]]);
        let mut sections = Vec::new();
        let mut offset = 6;

        while offset + 8 <= data.len() {
            let section_type = [
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ];
            let size = u32::from_le_bytes([
                data[offset + 4],
                data[offset + 5],
                data[offset + 6],
                data[offset + 7],
            ]) as usize;

            // A zero-sized section normally marks the end of the section list.
            if size == 0 {
                break;
            }

            offset += 8;
            let end = offset
                .checked_add(size)
                .ok_or_else(|| "STY section size overflow".to_string())?;
            if end > data.len() {
                return Err(format!(
                    "Section {} exceeds the file size",
                    String::from_utf8_lossy(&section_type)
                ));
            }

            sections.push(StySection {
                section_type,
                data: data[offset..end].to_vec(),
            });
            offset = end;
        }

        Ok(Self {
            version,
            kind: StyKind::Pc,
            sections,
            psx: None,
        })
    }

    /// Parse a PlayStation STY file: a run of tables, an end marker, then the
    /// pixel data.
    fn parse_ps1(data: &[u8]) -> Result<Self, String> {
        let psx = parse_psx_tables(data)?;
        Ok(Self {
            version: 0,
            kind: StyKind::PlayStation,
            sections: Vec::new(),
            psx: Some(psx),
        })
    }

    /// Get the first section of a given type.
    pub fn section(&self, section_type: &[u8; 4]) -> Option<&StySection> {
        self.sections
            .iter()
            .find(|section| &section.section_type == section_type)
    }

    /// The palette counts from `PALB`, or the PlayStation equivalents.
    pub fn palette_counts(&self) -> Option<[u16; 8]> {
        if let Some(psx) = &self.psx {
            let sprite_total: u16 = psx.sprite_counts.iter().sum();
            return Some([
                (PSX_TILE_BLOCKS * PSX_TILES_PER_BLOCK) as u16,
                sprite_total,
                PSX_CAR_REMAP_COUNT as u16,
                psx.ped_remaps.len() as u16,
                0,
                0,
                0,
                0,
            ]);
        }

        let section = self.section(b"PALB")?;
        let mut counts = [0u16; 8];
        for (index, count) in counts.iter_mut().enumerate() {
            let offset = index * 2;
            if offset + 2 > section.data.len() {
                return None;
            }
            *count = u16::from_le_bytes([section.data[offset], section.data[offset + 1]]);
        }
        Some(counts)
    }

    /// Extract `PALB`/`PALX`/`PPAL` palette data, or the PlayStation palette
    /// tables converted to the same shape.
    pub fn extract_palette_data(&self) -> Option<PaletteData> {
        if let Some(psx) = &self.psx {
            return Some(psx_palette_data(psx));
        }

        let counts = self.palette_counts()?;
        let palx = self.section(b"PALX")?;
        let ppal = self.section(b"PPAL")?;

        let mut bases = [0u16; 8];
        let mut cumulative = 0u16;
        for (base, count) in bases.iter_mut().zip(counts) {
            *base = cumulative;
            cumulative = cumulative.saturating_add(count);
        }

        let mut phys_palette = Vec::with_capacity(16384);
        for entry in palx.data.as_chunks::<2>().0 {
            phys_palette.push(u16::from_le_bytes([entry[0], entry[1]]));
        }

        Some(PaletteData {
            counts,
            bases,
            phys_palette,
            ppal: ppal.data.clone(),
        })
    }

    /// The cumulative sprite category bases from `SPRB`.
    ///
    /// The categories are car, ped, code object, map object, user and font.
    pub fn sprite_graphic_bases(&self) -> Option<[u16; 6]> {
        if let Some(psx) = &self.psx {
            let mut bases = [0u16; 6];
            let mut cumulative = 0u16;
            for (base, count) in bases.iter_mut().zip(psx.sprite_counts) {
                *base = cumulative;
                cumulative = cumulative.saturating_add(count);
            }
            return Some(bases);
        }

        let section = self.section(b"SPRB")?;
        let mut counts = [0u16; 6];
        for (index, count) in counts.iter_mut().enumerate() {
            let offset = index * 2;
            if offset + 2 > section.data.len() {
                return None;
            }
            *count = u16::from_le_bytes([section.data[offset], section.data[offset + 1]]);
        }

        let mut bases = [0u16; 6];
        let mut cumulative = 0u16;
        for (base, count) in bases.iter_mut().zip(counts) {
            *base = cumulative;
            cumulative = cumulative.saturating_add(count);
        }
        Some(bases)
    }

    /// The six sprite category counts from `SPRB`.
    pub fn sprite_graphic_counts(&self) -> Option<[u16; 6]> {
        if let Some(psx) = &self.psx {
            return Some(psx.sprite_counts);
        }

        let section = self.section(b"SPRB")?;
        let mut counts = [0u16; 6];
        for (index, count) in counts.iter_mut().enumerate() {
            let offset = index * 2;
            if offset + 2 > section.data.len() {
                return None;
            }
            *count = u16::from_le_bytes([section.data[offset], section.data[offset + 1]]);
        }
        Some(counts)
    }

    /// The global `SPRX` index range used by one sprite category.
    ///
    /// Categories follow the `SPRB` order: car, ped, code object, map object,
    /// user and font. An empty range means the category has no sprites.
    pub fn sprite_category_range(&self, category: usize) -> Option<std::ops::Range<usize>> {
        let bases = self.sprite_graphic_bases()?;
        let counts = self.sprite_graphic_counts()?;
        let base = bases.get(category).copied()? as usize;
        let count = counts.get(category).copied()? as usize;
        Some(base..base + count)
    }

    /// The variable-length car records of the `CARI` section, or the
    /// byte-identical PlayStation records.
    ///
    /// A record is 14 fixed bytes, followed by `num_remaps` remap bytes, a
    /// door-count byte and that many two-byte door records. Truncated trailing
    /// data is ignored rather than treated as a malformed file.
    ///
    /// The raw sprite byte is converted with the game's cumulative rule: a
    /// non-zero byte starts a new car sprite, while zero reuses the sprite of
    /// the previous record. The resulting value is local to the car sprite
    /// range of `SPRB`.
    pub fn car_infos(&self) -> Vec<StyCarInfo> {
        if let Some(psx) = &self.psx {
            return parse_cari_records(&psx.car_info);
        }
        self.section(b"CARI")
            .map(|section| parse_cari_records(&section.data))
            .unwrap_or_default()
    }

    /// The car model(s) that use a global sprite index.
    ///
    /// Several models may share one sprite, so this returns every matching
    /// model in `CARI` order. It returns no models when the index is not in
    /// the car sprite range or the file has no `CARI` section.
    pub fn car_models_for_sprite(&self, index: usize) -> Vec<u8> {
        let Some(bases) = self.sprite_graphic_bases() else {
            return Vec::new();
        };
        let Some(counts) = self.sprite_graphic_counts() else {
            return Vec::new();
        };
        let base = bases[0] as usize;
        let Some(local_sprite) = index.checked_sub(base) else {
            return Vec::new();
        };
        if local_sprite >= counts[0] as usize {
            return Vec::new();
        }

        self.car_infos()
            .iter()
            .filter(|info| info.sprite as usize == local_sprite)
            .map(|info| info.model)
            .collect()
    }

    /// The global sprite index used by a car model.
    pub fn car_sprite_index(&self, model: u8) -> Option<usize> {
        let base = self.sprite_graphic_bases()?[0] as usize;
        let info = self
            .car_infos()
            .into_iter()
            .find(|info| info.model == model)?;
        Some(base + info.sprite as usize)
    }

    /// The global sprite index of a code-object sprite.
    ///
    /// Turret sprites are referred to by their local code-object IDs, so
    /// `code_obj/546` is `sprite_graphic_bases()[2] + 546`.
    pub fn code_object_sprite_index(&self, object_id: u16) -> Option<usize> {
        Some(self.sprite_graphic_bases()?[2] as usize + object_id as usize)
    }

    /// The delta sets stored for one local car sprite.
    ///
    /// `DELX` groups delta streams by car sprite and `DELS` stores each
    /// stream as `(offset, length, data)` records. On PlayStation files the
    /// delta images have already been converted to the same run format.
    /// Truncated trailing data is ignored rather than treated as a malformed
    /// file.
    pub fn car_deltas(&self, sprite: u16) -> Vec<StyCarDelta> {
        if let Some(psx) = &self.psx {
            return psx
                .deltas
                .iter()
                .filter(|delta| delta.sprite == sprite)
                .cloned()
                .collect();
        }

        let (Some(delta_index), Some(delta_store)) = (self.section(b"DELX"), self.section(b"DELS"))
        else {
            return Vec::new();
        };

        let index_data = &delta_index.data;
        let store_data = &delta_store.data;
        let mut sets = Vec::new();
        let mut index_offset = 0;
        let mut store_offset = 0;

        while index_offset + 4 <= index_data.len() {
            let sprite =
                u16::from_le_bytes([index_data[index_offset], index_data[index_offset + 1]]);
            let count = index_data[index_offset + 2] as usize;
            let sizes_offset = index_offset + 4;
            let sizes_end = sizes_offset + count * 2;
            if sizes_end > index_data.len() {
                break;
            }

            for size_bytes in index_data[sizes_offset..sizes_end].as_chunks::<2>().0 {
                let delta_size = u16::from_le_bytes([size_bytes[0], size_bytes[1]]) as usize;
                let delta_end = store_offset + delta_size;
                if delta_end > store_data.len() {
                    break;
                }

                let mut instructions = Vec::new();
                while store_offset < delta_end {
                    if store_offset + 3 > delta_end {
                        break;
                    }
                    let offset = u16::from_le_bytes([
                        store_data[store_offset],
                        store_data[store_offset + 1],
                    ]);
                    let data_length = store_data[store_offset + 2] as usize;
                    let data_end = store_offset + 3 + data_length;
                    if data_end > delta_end {
                        break;
                    }
                    instructions.push(StyDeltaInstruction {
                        offset,
                        data: store_data[store_offset + 3..data_end].to_vec(),
                    });
                    store_offset = data_end;
                }
                store_offset = delta_end;

                sets.push(StyCarDelta {
                    sprite,
                    instructions,
                });
            }
            index_offset = sizes_end;
        }

        sets.into_iter()
            .filter(|set| set.sprite == sprite)
            .collect()
    }

    /// The number of deltas stored for one local car sprite.
    pub fn car_delta_count(&self, sprite: u16) -> usize {
        self.car_deltas(sprite).len()
    }

    /// Decode a car sprite with one or more deltas applied.
    ///
    /// The deltas are applied in the given order. With `overlay` the result is
    /// the whole vehicle, otherwise only the pixels changed by the deltas are
    /// kept and the image is cropped to their combined bounding box.
    pub fn parse_sprite_with_deltas(
        &self,
        palettes: &PaletteData,
        sprite_index: usize,
        palette: SpritePalette,
        delta_ids: &[usize],
        overlay: bool,
    ) -> Option<StySprite> {
        let bases = self.sprite_graphic_bases()?;
        let counts = self.sprite_graphic_counts()?;
        let base = bases[0] as usize;
        let local_sprite = sprite_index.checked_sub(base)?;
        if local_sprite >= counts[0] as usize {
            return None;
        }
        let deltas = self.car_deltas(local_sprite as u16);
        let selected: Vec<&StyCarDelta> = delta_ids
            .iter()
            .filter_map(|delta_id| deltas.get(*delta_id))
            .collect();
        if selected.is_empty() {
            return self.parse_sprite_with_palette(palettes, sprite_index, palette);
        }
        let entry = self.sprite_entry(sprite_index)?;
        let virtual_palette = match palette {
            SpritePalette::Own => palettes.sprite_virtual_palette(sprite_index),
            SpritePalette::CarRemap(remap) => palettes.car_remap_virtual_palette(remap),
            _ => return None,
        };

        let mut result = if overlay {
            self.parse_sprite_with_palette(palettes, sprite_index, palette)?
        } else {
            StySprite::blank(entry.width, entry.height)
        };
        for delta in &selected {
            result = result.apply_delta(palettes, virtual_palette, delta);
        }

        if overlay {
            Some(result)
        } else {
            let bounds = selected
                .iter()
                .filter_map(|delta| delta.bounds())
                .reduce(union_bounds)?;
            let (x, y, width, height) = bounds;
            result.cropped(x, y, width, height)
        }
    }

    /// The car model IDs listed by the `RECY` recycling section.
    ///
    /// Entries are single bytes, expected in ascending order, and terminated
    /// by `255`. A missing or malformed section returns the valid prefix.
    pub fn recycled_car_models(&self) -> Vec<u8> {
        if let Some(psx) = &self.psx {
            return psx.recycled.clone();
        }

        let Some(section) = self.section(b"RECY") else {
            return Vec::new();
        };
        section
            .data
            .iter()
            .copied()
            .take_while(|model| *model != 255)
            .collect()
    }

    /// Whether a car model is listed for recycling.
    pub fn is_car_recycled(&self, model: u8) -> bool {
        self.recycled_car_models().contains(&model)
    }

    /// The two-byte map-object records of the `OBJI` section. PlayStation
    /// files have no `OBJI` table and return no records.
    pub fn object_infos(&self) -> Vec<StyObjectInfo> {
        self.section(b"OBJI")
            .map(|section| {
                section
                    .data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|record| StyObjectInfo {
                        object_type: record[0],
                        sprites: record[1],
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The global start index and sprite count of a map-object type.
    ///
    /// The local map-object sprite number is the sum of the sprite counts of
    /// all preceding `OBJI` records. The returned start is in global `SPRX`
    /// indices.
    pub fn object_sprite_range(&self, object_type: u8) -> Option<(usize, usize)> {
        let bases = self.sprite_graphic_bases()?;
        let base = bases[3] as usize;
        let mut local_start = 0;
        for info in self.object_infos() {
            if info.object_type == object_type {
                return Some((base + local_start, info.sprites as usize));
            }
            local_start = local_start.saturating_add(info.sprites as usize);
        }
        None
    }

    /// The map-object type that owns a global sprite index, if any.
    pub fn object_type_for_sprite(&self, index: usize) -> Option<u8> {
        let bases = self.sprite_graphic_bases()?;
        let counts = self.sprite_graphic_counts()?;
        let base = bases[3] as usize;
        let local_sprite = index.checked_sub(base)?;
        if local_sprite >= counts[3] as usize {
            return None;
        }

        let mut start = 0;
        for info in self.object_infos() {
            let count = info.sprites as usize;
            if count > 0 && local_sprite >= start && local_sprite < start + count {
                return Some(info.object_type);
            }
            start = start.saturating_add(count);
        }
        None
    }

    /// Number of entries in the `SPRX` sprite index table, or the
    /// PlayStation sprite index table.
    pub fn sprite_index_count(&self) -> usize {
        if let Some(psx) = &self.psx {
            return psx.sources.len();
        }
        self.section(b"SPRX")
            .map(|section| section.data.len() / 8)
            .unwrap_or(0)
    }

    /// Number of tiles in complete pages of the `TILE` section, or the 384
    /// PlayStation tiles.
    ///
    /// The shipped PC city styles contain 992 tiles of 64×64. A missing
    /// section, as in `fstyle.sty`, or a trailing partial page contributes no
    /// entries.
    pub fn tile_count(&self) -> usize {
        if let Some(psx) = &self.psx {
            return psx.tiles.len() / PSX_TILE_BLOCK_SIZE * PSX_TILES_PER_BLOCK;
        }
        self.section(b"TILE")
            .map(|section| {
                (section.data.len() / TILE_PAGE_SIZE * TILES_PER_PAGE).min(MAX_TILE_COUNT)
            })
            .unwrap_or(0)
    }

    /// The tile lists of the `SPEC` section, in surface-group order.
    ///
    /// The first list is group 2 and the last is group 10. Every list is a
    /// sequence of little-endian `u16` tile IDs terminated by zero. A file
    /// without `SPEC`, such as `fstyle.sty`, returns no groups.
    pub fn spec_groups(&self) -> Vec<Vec<u16>> {
        if let Some(psx) = &self.psx {
            return psx.material_groups.clone();
        }

        let Some(section) = self.section(b"SPEC") else {
            return Vec::new();
        };
        let mut groups = Vec::new();
        let mut tiles = Vec::new();
        for chunk in section.data.as_chunks::<2>().0 {
            let tile = u16::from_le_bytes([chunk[0], chunk[1]]);
            if tile == 0 {
                groups.push(std::mem::take(&mut tiles));
            } else {
                tiles.push(tile);
            }
        }
        groups
    }

    /// The surface group of every possible 10-bit tile ID.
    ///
    /// Indexing the result with a tile ID gives its group, or zero when the
    /// tile is ungrouped or outside the table. At most the nine documented
    /// groups are read, even from a malformed section.
    pub fn tile_groups(&self) -> Vec<u8> {
        let mut table = vec![0u8; TILE_ID_COUNT];
        for (offset, tiles) in self.spec_groups().iter().take(SPEC_GROUP_COUNT).enumerate() {
            let group = SPEC_FIRST_GROUP + offset as u8;
            for tile in tiles {
                if let Some(slot) = table.get_mut(*tile as usize) {
                    *slot = group;
                }
            }
        }
        table
    }

    /// The fonts declared by `FONB`, or the PlayStation font table.
    pub fn fonts(&self) -> Vec<StyFontInfo> {
        if let Some(psx) = &self.psx {
            return psx.fonts.clone();
        }

        let Some(section) = self.section(b"FONB") else {
            return Vec::new();
        };
        if section.data.len() < 2 {
            return Vec::new();
        }

        let count = u16::from_le_bytes([section.data[0], section.data[1]]) as usize;
        let mut fonts = Vec::with_capacity(count);
        let mut base = 0u16;
        for index in 0..count {
            let offset = 2 + index * 2;
            if offset + 2 > section.data.len() {
                break;
            }
            let size = u16::from_le_bytes([section.data[offset], section.data[offset + 1]]);
            fonts.push(StyFontInfo { base, size });
            base = base.saturating_add(size);
        }
        fonts
    }

    /// The width and height recorded for one glyph of a font.
    ///
    /// These sizes come from `SPRX`, so they are available even for blank
    /// glyph slots. The engine uses glyph 77 as the space advance and glyph
    /// 32 (`A`) as the line height.
    pub fn font_glyph_size(&self, font: usize, glyph: usize) -> Option<(u16, u16)> {
        let index = self.font_glyph_sprite_index(font, glyph)?;
        let entry = self.sprite_entry(index)?;
        Some((entry.width, entry.height))
    }

    /// The fixed advance of a space, in unscaled font pixels.
    pub fn font_space_advance(&self, font: usize) -> Option<f32> {
        self.font_glyph_size(font, FONT_SPACE_GLYPH)
            .map(|(width, _)| width as f32)
    }

    /// The height of a line of text, in unscaled font pixels.
    pub fn font_line_height(&self, font: usize) -> Option<f32> {
        self.font_glyph_size(font, FONT_LINE_HEIGHT_GLYPH)
            .map(|(_, height)| height as f32)
    }

    /// The `SPRX` entry of a global sprite index, or the PlayStation sprite
    /// index record.
    pub fn sprite_entry(&self, index: usize) -> Option<SpriteEntry> {
        if let Some(psx) = &self.psx {
            let source = psx.sources.get(index)?;
            return Some(SpriteEntry {
                data_ptr: source.data_ptr,
                width: source.width,
                height: source.height,
            });
        }

        let sprx = self.section(b"SPRX")?;
        let offset = index.checked_mul(8)?;
        if offset + 8 > sprx.data.len() {
            return None;
        }
        let data_ptr = u32::from_le_bytes([
            sprx.data[offset],
            sprx.data[offset + 1],
            sprx.data[offset + 2],
            sprx.data[offset + 3],
        ]) as usize;
        Some(SpriteEntry {
            data_ptr,
            width: sprx.data[offset + 4] as u16,
            height: sprx.data[offset + 5] as u16,
        })
    }

    /// The global sprite index of a glyph in a font.
    pub fn font_glyph_sprite_index(&self, font: usize, glyph: usize) -> Option<usize> {
        let info = *self.fonts().get(font)?;
        if glyph >= info.size as usize {
            return None;
        }
        let font_base = self.sprite_graphic_bases()?[5] as usize;
        Some(font_base + info.base as usize + glyph)
    }

    /// The glyph index of a character in a font.
    pub fn font_char_glyph(&self, font: usize, ch: char) -> Option<usize> {
        let glyph = glyph_for_char(ch)?;
        if glyph >= self.fonts().get(font)?.size as usize {
            return None;
        }
        Some(glyph)
    }

    /// Decode one glyph sprite using its own sprite palette.
    pub fn parse_font_glyph(
        &self,
        palettes: &PaletteData,
        font: usize,
        glyph: usize,
    ) -> Option<StySprite> {
        let sprite = self.font_glyph_sprite_index(font, glyph)?;
        self.parse_sprite(palettes, sprite)
    }

    /// Decode one glyph sprite using a shared remap palette.
    pub fn parse_font_glyph_with_palette(
        &self,
        palettes: &PaletteData,
        font: usize,
        glyph: usize,
        palette: SpritePalette,
    ) -> Option<StySprite> {
        let sprite = self.font_glyph_sprite_index(font, glyph)?;
        self.parse_sprite_with_palette(palettes, sprite, palette)
    }

    /// Decode one 64×64 tile from the `TILE` section using its own palette.
    ///
    /// Tiles are 8-bit palette indices in 64 KiB pages. Each page is a
    /// 256×256 image containing a 4×4 grid of tiles, so a tile's rows are
    /// 256 bytes apart rather than 64. Palette index 0 is transparent.
    pub fn parse_tile(&self, palettes: &PaletteData, index: usize) -> Option<StySprite> {
        if index >= self.tile_count() {
            return None;
        }

        // PlayStation tiles: 64 blocks of 32×32 4-bit tiles per block, each
        // with its own 16-colour palette stored after the block's pixels.
        if let Some(psx) = &self.psx {
            let colours = palettes.rgb_palette(palettes.tile_virtual_palette(index));
            let block = index / PSX_TILES_PER_BLOCK;
            let in_block = index % PSX_TILES_PER_BLOCK;
            let tile_x = in_block % 8;
            let tile_y = in_block / 8;
            let block_base = block * PSX_TILE_BLOCK_SIZE;
            let mut pixels = vec![0u8; PSX_TILE_SIZE * PSX_TILE_SIZE * 4];
            for y in 0..PSX_TILE_SIZE {
                for x in 0..PSX_TILE_SIZE {
                    let row = block_base + (tile_y * PSX_TILE_SIZE + y) * 128 + tile_x * 16;
                    let byte = *psx.tiles.get(row + x / 2)?;
                    let colour_index = usize::from((byte >> ((x & 1) * 4)) & 0x0F);
                    if colour_index == 0 {
                        continue;
                    }
                    let [red, green, blue] = colours[colour_index];
                    let destination = (y * PSX_TILE_SIZE + x) * 4;
                    pixels[destination] = red;
                    pixels[destination + 1] = green;
                    pixels[destination + 2] = blue;
                    pixels[destination + 3] = 255;
                }
            }
            return Some(StySprite {
                width: PSX_TILE_SIZE as u16,
                height: PSX_TILE_SIZE as u16,
                pixels,
            });
        }

        let data = &self.section(b"TILE")?.data;
        let page = index / TILES_PER_PAGE;
        let in_page = index % TILES_PER_PAGE;
        let tile_x = in_page % 4;
        let tile_y = in_page / 4;
        let page_offset = page.checked_mul(TILE_PAGE_SIZE)?;
        let colours = palettes.rgb_palette(palettes.tile_virtual_palette(index));

        let mut pixels = vec![0u8; TILE_WIDTH * TILE_HEIGHT * 4];
        for y in 0..TILE_HEIGHT {
            let page_y = tile_y.checked_mul(TILE_HEIGHT)?.checked_add(y)?;
            let row = page_offset
                .checked_add(page_y.checked_mul(256)?)?
                .checked_add(tile_x.checked_mul(TILE_WIDTH)?)?;
            if row.checked_add(TILE_WIDTH)? > data.len() {
                return None;
            }
            for x in 0..TILE_WIDTH {
                let colour_index = data[row + x] as usize;
                if colour_index == 0 {
                    continue;
                }
                let [red, green, blue] = colours[colour_index];
                let destination = (y * TILE_WIDTH + x) * 4;
                pixels[destination] = red;
                pixels[destination + 1] = green;
                pixels[destination + 2] = blue;
                pixels[destination + 3] = 255;
            }
        }

        Some(StySprite {
            width: TILE_WIDTH as u16,
            height: TILE_HEIGHT as u16,
            pixels,
        })
    }

    /// Decode one global `SPRX` sprite using its own sprite palette.
    ///
    /// Pixels are palette indices stored in `SPRG` with a 256-byte row stride.
    /// Palette index 0 is transparent.
    pub fn parse_sprite(&self, palettes: &PaletteData, index: usize) -> Option<StySprite> {
        self.parse_sprite_with_palette(palettes, index, SpritePalette::Own)
    }

    /// Decode one global `SPRX` sprite using the requested palette category.
    ///
    /// Remapped sprites share a palette from the relevant `PALB` category
    /// instead of using their own sprite palette.
    pub fn parse_sprite_with_palette(
        &self,
        palettes: &PaletteData,
        index: usize,
        palette: SpritePalette,
    ) -> Option<StySprite> {
        let entry = self.sprite_entry(index)?;
        if entry.is_empty() {
            return None;
        }

        let virtual_palette = sprite_palette_index(palettes, index, palette);

        // PlayStation sprites: 4-bit pixels (two per byte, low nibble left),
        // 8-bit cars, optionally mirrored, placed at their padding offset.
        if let Some(psx) = &self.psx {
            let source = psx.sources.get(index)?;
            let colours = palettes.rgb_palette(virtual_palette);
            return psx_decode_sprite(&psx.pixel, source, &colours);
        }

        let sprg = self.section(b"SPRG")?;
        let colours = palettes.rgb_palette(virtual_palette);

        let width = entry.width as usize;
        let height = entry.height as usize;
        let mut pixels = vec![0u8; width * height * 4];
        for y in 0..height {
            let row = entry.data_ptr.checked_add(y.checked_mul(256)?)?;
            if row.checked_add(width)? > sprg.data.len() {
                return None;
            }
            for x in 0..width {
                let colour_index = sprg.data[row + x] as usize;
                if colour_index == 0 {
                    continue;
                }
                let [red, green, blue] = colours[colour_index];
                let destination = (y * width + x) * 4;
                pixels[destination] = red;
                pixels[destination + 1] = green;
                pixels[destination + 2] = blue;
                pixels[destination + 3] = 255;
            }
        }

        Some(StySprite {
            width: entry.width,
            height: entry.height,
            pixels,
        })
    }
}

/// Read one colour from a physical palette.
///
/// Physical palettes are 64 KiB pages of 64 palettes × 256 colours, stored
/// colour-major: `page * 65536 + colour * 256 + palette_in_page * 4`.
fn physical_colour(ppal: &[u8], physical_palette: usize, colour: usize) -> [u8; 3] {
    let page = physical_palette / 64;
    let in_page = physical_palette % 64;
    let offset = page * 65536 + colour * 256 + in_page * 4;
    if offset + 4 > ppal.len() {
        return [0, 0, 0];
    }
    // BGRA order: byte 0 = B, byte 1 = G, byte 2 = R, byte 3 = A.
    [ppal[offset + 2], ppal[offset + 1], ppal[offset]]
}

/// Parse the variable-length car records of a `CARI` chunk.
///
/// A record is 14 fixed bytes, followed by `num_remaps` remap bytes, a
/// door-count byte and that many two-byte door records. Truncated trailing
/// data is ignored rather than treated as a malformed file.
///
/// The raw sprite byte is converted with the game's cumulative rule: a
/// non-zero byte starts a new car sprite, while zero reuses the sprite of
/// the previous record. The resulting value is local to the car sprite range.
fn parse_cari_records(data: &[u8]) -> Vec<StyCarInfo> {
    let mut infos = Vec::new();
    let mut offset = 0;
    let mut total_sprite: u8 = 0;
    let mut last_car_sprite: u8 = 0;

    while offset + 14 <= data.len() {
        let model = data[offset];
        let raw_sprite = data[offset + 1];
        let collision_width = data[offset + 2];
        let collision_height = data[offset + 3];
        let num_remaps = data[offset + 4];
        let passengers = data[offset + 5];
        let wreck = data[offset + 6];
        let rating = data[offset + 7];
        let front_wheel_offset = data[offset + 8] as i8;
        let rear_wheel_offset = data[offset + 9] as i8;
        let front_window_offset = data[offset + 10] as i8;
        let rear_window_offset = data[offset + 11] as i8;
        let info_flags = data[offset + 12];
        let info_flags_2 = data[offset + 13];
        let remaps_offset = offset + 14;
        let remaps_end = remaps_offset + num_remaps as usize;
        if remaps_end >= data.len() {
            break;
        }
        let remaps = data[remaps_offset..remaps_end].to_vec();
        let num_doors = data[remaps_end];
        let doors_offset = remaps_end + 1;
        let doors_end = doors_offset + num_doors as usize * 2;
        if doors_end > data.len() {
            break;
        }
        let doors = data[doors_offset..doors_end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|door| StyCarDoor {
                x: door[0] as i8,
                y: door[1] as i8,
            })
            .collect();

        if raw_sprite != 0 {
            total_sprite = total_sprite.wrapping_add(last_car_sprite);
            last_car_sprite = raw_sprite;
        }

        infos.push(StyCarInfo {
            model,
            sprite: total_sprite,
            collision_width,
            collision_height,
            num_remaps,
            passengers,
            wreck,
            rating,
            front_wheel_offset,
            rear_wheel_offset,
            front_window_offset,
            rear_window_offset,
            info_flags,
            info_flags_2,
            remaps,
            doors,
        });
        offset = doors_end;
    }

    infos
}

/// Read a little-endian `u16` from `data`, or `None` past the end.
fn psx_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Read a little-endian `u32` from `data`, or `None` past the end.
fn psx_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Read a little-endian `i16` from `data`, or `None` past the end.
fn psx_i16(data: &[u8], offset: usize) -> Option<i16> {
    psx_u16(data, offset).map(|value| value as i16)
}

/// Locate the start of the PlayStation pixel data.
///
/// The tables end with a `0x0000FFFF` marker, and the pixel data begins right
/// after it. The marker sits `file length - 0xD0000 - 32*k` bytes into the
/// file for exactly one small `k` in every shipped city.
fn psx_find_pixel_base(data: &[u8]) -> Option<usize> {
    for k in 0..256u32 {
        let offset = data.len().checked_sub(0xD0000 + 32 * k as usize)?;
        if offset > 4 && data[offset - 4..offset] == [0xFF, 0xFF, 0x00, 0x00] {
            return Some(offset);
        }
    }
    None
}

/// Whether a palette line holds 256 real colours instead of 16 plus one
/// filler value repeated across entries 16-255.
fn psx_palette_is_8bpp(colours: &[u16]) -> bool {
    let Some(filler) = colours.get(16).copied() else {
        return false;
    };
    colours.iter().skip(17).any(|colour| *colour != filler)
}

/// Expand a 15-bit PlayStation colour (bits 0-4 red, 5-9 green, 10-14 blue)
/// into 8-bit channels.
fn psx_rgb15(value: u16) -> [u8; 3] {
    let channel = |bits: u16| ((u32::from(bits) * 510 + 31) / 62) as u8;
    [
        channel(value & 0x1F),
        channel((value >> 5) & 0x1F),
        channel((value >> 10) & 0x1F),
    ]
}

/// Build the geometry of one 8-byte PlayStation sprite record.
///
/// `data_ptr` is relative to the start of the sprite page data.
fn psx_record_source(data: &[u8], record: usize, four_bit: bool) -> Result<PsxSource, String> {
    let address = psx_u32(data, record).ok_or("PlayStation STY sprite record is truncated")?;
    let row_bytes = u16::from(
        *data
            .get(record + 4)
            .ok_or("PlayStation STY sprite record is truncated")?,
    );
    let height = u16::from(
        *data
            .get(record + 5)
            .ok_or("PlayStation STY sprite record is truncated")?,
    );
    let width_pixels = u16::from(
        *data
            .get(record + 6)
            .ok_or("PlayStation STY sprite record is truncated")?,
    );
    let flags = *data
        .get(record + 7)
        .ok_or("PlayStation STY sprite record is truncated")?;

    let page = (address >> 16) as usize;
    let y = ((address >> 8) & 0xFF) as usize;
    let x = (address & 0xFF) as usize;
    let data_ptr = page
        .checked_mul(PSX_PAGE_SIZE)
        .and_then(|offset| offset.checked_add(y.checked_mul(256)?))
        .and_then(|offset| offset.checked_add(x))
        .ok_or("PlayStation STY sprite address is out of range")?;

    let stored_width = if four_bit {
        if width_pixels != 0 {
            width_pixels
        } else {
            row_bytes * 2
        }
    } else {
        row_bytes
    };
    let mirror = (flags & 1) != 0 && row_bytes > 1;
    let width = if mirror {
        stored_width * 2
    } else {
        stored_width
    };

    Ok(PsxSource {
        data_ptr,
        row_bytes,
        stored_width,
        width,
        height,
        pad_x: 0,
        pad_y: 0,
        four_bit,
        mirror,
    })
}

/// Whether every record of a candidate sprite index table looks sane.
fn psx_sprite_table_is_plausible(
    data: &[u8],
    sprite_table: usize,
    sprite_count: usize,
    pixel_base: usize,
) -> bool {
    let end = sprite_table + sprite_count * 8;
    if end >= pixel_base {
        return false;
    }
    for index in 0..sprite_count {
        let record = sprite_table + index * 8;
        let Some(address) = psx_u32(data, record) else {
            return false;
        };
        let Some(row_bytes) = data.get(record + 4).copied() else {
            return false;
        };
        let Some(height) = data.get(record + 5).copied() else {
            return false;
        };
        let Some(flags) = data.get(record + 7).copied() else {
            return false;
        };
        if address >> 16 > 16 || row_bytes > 128 || height > 250 || flags > 1 {
            return false;
        }
    }
    true
}

/// Locate the sprite index table through the mission font's glyph records.
///
/// The '!', '"' and '$' records of font 1 (bytes 4-8 of each record) are
/// identical in all three cities; the table starts a fixed number of records
/// before the first one. Candidate signatures are tried in order until one
/// yields a plausible table.
fn psx_find_sprite_table(
    data: &[u8],
    pixel_base: usize,
    first_font: usize,
    mission_font_glyphs: u16,
    sprite_count: usize,
) -> Result<usize, String> {
    let signature_offset = (first_font + usize::from(mission_font_glyphs)) * 8;
    let mut offset = 0usize;
    while offset + 32 <= pixel_base {
        // The '!', '"' and '$' records sit at offsets 0, 8 and 24: the '#'
        // record between '"' and '$' is skipped by the signature.
        let matches = PSX_FONT1_SIGNATURE.iter().enumerate().all(|(index, sig)| {
            let record = match index {
                0 => offset + 4,
                1 => offset + 12,
                _ => offset + 28,
            };
            data.get(record..record + 4) == Some(sig.as_slice())
        });
        if matches {
            if let Some(table) = offset
                .checked_sub(signature_offset)
                .filter(|table| *table >= 0x20)
            {
                if psx_sprite_table_is_plausible(data, table, sprite_count, pixel_base) {
                    return Ok(table);
                }
            }
        }
        offset += 4;
    }
    Err("PlayStation STY sprite index table not found".to_string())
}

/// Validate the car delta position table that follows the car info records.
///
/// Each car sprite has one entry: a `u16` count, a `u16` first-piece index
/// (the entries chain without gaps) and `count` centre offsets. The table
/// must run exactly to the end-of-tables marker. Returns the aligned start.
fn psx_validate_delta_table(
    data: &[u8],
    offset: usize,
    pixel_base: usize,
    car_sprites: u16,
    delta_count: usize,
) -> Option<usize> {
    let start = (offset + 3) & !3;
    let mut position = start;
    let mut next = 0usize;
    for _ in 0..usize::from(car_sprites) {
        if position + 4 > pixel_base {
            return None;
        }
        let count = usize::from(psx_u16(data, position)?);
        let first = usize::from(psx_u16(data, position + 2)?);
        if first != next {
            return None;
        }
        next += count;
        position = position
            .checked_add(4)?
            .checked_add(count.checked_mul(4)?)?;
        if position > pixel_base {
            return None;
        }
    }
    (next == delta_count && position == pixel_base - 4).then_some(start)
}

/// Raw palette indices of one stored PlayStation sprite, with mirroring
/// applied but not padding.
fn psx_sprite_indices(pixel: &[u8], source: &PsxSource) -> Option<Vec<u8>> {
    let stored_width = usize::from(source.stored_width);
    let full_width = usize::from(if source.mirror {
        source.stored_width * 2
    } else {
        source.stored_width
    });
    let height = usize::from(source.height);
    let mut indices = vec![0u8; full_width * height];
    for row in 0..height {
        let base = source.data_ptr.checked_add(row.checked_mul(256)?)?;
        if base.checked_add(usize::from(source.row_bytes))? > pixel.len() {
            return None;
        }
        for column in 0..stored_width {
            let value = if source.four_bit {
                (pixel[base + column / 2] >> ((column & 1) * 4)) & 0x0F
            } else {
                pixel[base + column]
            };
            indices[row * full_width + column] = value;
            if source.mirror {
                indices[row * full_width + full_width - 1 - column] = value;
            }
        }
    }
    Some(indices)
}

/// Decode one PlayStation sprite into RGBA pixels, placing the stored image
/// at its padding offset (used to make room for car delta pieces).
fn psx_decode_sprite(
    pixel: &[u8],
    source: &PsxSource,
    colours: &[[u8; 3]; 256],
) -> Option<StySprite> {
    let indices = psx_sprite_indices(pixel, source)?;
    let height = usize::from(source.height);
    let full_width = indices.len().checked_div(height).unwrap_or(0);
    let mut sprite = StySprite::blank(source.width, source.height);
    for row in 0..height {
        for column in 0..full_width {
            let value = usize::from(indices[row * full_width + column]);
            if value == 0 {
                continue;
            }
            let [red, green, blue] = colours[value];
            let x = usize::from(source.pad_x) + column;
            let y = usize::from(source.pad_y) + row;
            if x >= usize::from(source.width) || y >= usize::from(source.height) {
                continue;
            }
            let destination = (y * usize::from(source.width) + x) * 4;
            sprite.pixels[destination] = red;
            sprite.pixels[destination + 1] = green;
            sprite.pixels[destination + 2] = blue;
            sprite.pixels[destination + 3] = 255;
        }
    }
    Some(sprite)
}

/// The virtual palette number a sprite should be decoded with.
fn sprite_palette_index(palettes: &PaletteData, index: usize, palette: SpritePalette) -> u16 {
    match palette {
        SpritePalette::Own => palettes.sprite_virtual_palette(index),
        SpritePalette::CarRemap(remap) => palettes.car_remap_virtual_palette(remap),
        SpritePalette::PedRemap(remap) => palettes.ped_remap_virtual_palette(remap),
        SpritePalette::CodeObjectRemap(remap) => palettes.code_object_remap_virtual_palette(remap),
        SpritePalette::MapObjectRemap(remap) => palettes.map_object_remap_virtual_palette(remap),
        SpritePalette::UserRemap(remap) => palettes.user_remap_virtual_palette(remap),
        SpritePalette::FontRemap(remap) => palettes.font_remap_virtual_palette(remap),
    }
}

/// Convert the PlayStation palette tables into the PC palette model.
///
/// The sprite palettes become physical palettes numbered as in the file, the
/// 384 tile palettes are appended after them, and the per-sprite and remap
/// palette numbers become the virtual-to-physical mapping.
fn psx_palette_data(psx: &PsxTables) -> PaletteData {
    let tile_palettes = PSX_TILE_BLOCKS * PSX_TILES_PER_BLOCK;
    let sprite_total: u16 = psx.sprite_counts.iter().sum();
    let mut counts = [0u16; 8];
    counts[0] = tile_palettes as u16;
    counts[1] = sprite_total;
    counts[2] = PSX_CAR_REMAP_COUNT as u16;
    counts[3] = psx.ped_remaps.len() as u16;

    let mut bases = [0u16; 8];
    let mut cumulative = 0u16;
    for (base, count) in bases.iter_mut().zip(counts) {
        *base = cumulative;
        cumulative = cumulative.saturating_add(count);
    }

    let sprite_palette_count = psx.palette_count();
    let total_physical = sprite_palette_count + tile_palettes;

    // Virtual palettes: tiles use the appended tile palettes, sprites and
    // remaps use their listed palette numbers.
    let mut phys_palette = Vec::with_capacity(usize::from(cumulative));
    for tile in 0..tile_palettes {
        phys_palette.push((sprite_palette_count + tile) as u16);
    }
    for number in &psx.palette_numbers[..usize::from(sprite_total)] {
        phys_palette.push(*number);
    }
    for number in &psx.car_remaps {
        phys_palette.push(*number);
    }
    for number in &psx.ped_remaps {
        phys_palette.push(*number);
    }

    // Convert every palette into the PC physical palette byte layout:
    // colour-major BGRA in 64 KiB pages of 64 palettes.
    let mut ppal = vec![0u8; total_physical * 1024];
    let mut push = |physical: usize, colour: usize, rgb: [u8; 3]| {
        let offset = (physical / 64) * 65536 + colour * 256 + (physical % 64) * 4;
        ppal[offset] = rgb[2];
        ppal[offset + 1] = rgb[1];
        ppal[offset + 2] = rgb[0];
    };
    for (physical, colours) in psx.palettes.iter().enumerate() {
        for (colour, value) in colours.iter().enumerate() {
            push(physical, colour, psx_rgb15(*value));
        }
    }
    for tile in 0..tile_palettes {
        let clut_base = tile / PSX_TILES_PER_BLOCK * PSX_TILE_BLOCK_SIZE
            + 0x8000
            + (tile % PSX_TILES_PER_BLOCK) * 32;
        for colour in 0..16 {
            let bytes = &psx.tiles[clut_base + colour * 2..clut_base + colour * 2 + 2];
            push(
                sprite_palette_count + tile,
                colour,
                psx_rgb15(u16::from_le_bytes([bytes[0], bytes[1]])),
            );
        }
    }

    PaletteData {
        counts,
        bases,
        phys_palette,
        ppal,
    }
}

/// Parse the tables of a PlayStation STY file.
fn parse_psx_tables(data: &[u8]) -> Result<PsxTables, String> {
    let pixel_base =
        psx_find_pixel_base(data).ok_or("PlayStation STY end-of-tables marker not found")?;

    let mut sprite_counts = [0u16; 6];
    for (index, count) in sprite_counts.iter_mut().enumerate() {
        *count = psx_u16(data, index * 2)
            .ok_or_else(|| "PlayStation STY file is too small".to_string())?;
    }
    let sprite_count: usize = sprite_counts.iter().map(|count| usize::from(*count)).sum();
    if sprite_count == 0 {
        return Err("PlayStation STY file declares no sprites".to_string());
    }

    let font_count = usize::from(
        psx_u16(data, 0x10).ok_or_else(|| "PlayStation STY file is too small".to_string())?,
    );
    if font_count == 0 || font_count > 64 {
        return Err("PlayStation STY file has an invalid font count".to_string());
    }
    let mut font_sizes = Vec::with_capacity(font_count);
    for index in 0..font_count {
        font_sizes.push(
            psx_u16(data, 0x12 + index * 2)
                .ok_or_else(|| "PlayStation STY file is too small".to_string())?,
        );
    }
    let first_font: usize = sprite_counts[..5]
        .iter()
        .map(|count| usize::from(*count))
        .sum();

    let sprite_table =
        psx_find_sprite_table(data, pixel_base, first_font, font_sizes[0], sprite_count)?;

    let delta_count = usize::from(
        psx_u16(data, 0x0C).ok_or_else(|| "PlayStation STY file is too small".to_string())?,
    );
    let delta_records = sprite_table + sprite_count * 8;

    // The palette number list sits between the per-tile flag list (which ends
    // with 0xFFFF) and the sprite index table.
    let mut scan = sprite_table;
    while scan > 0x20 && psx_u16(data, scan - 2) != Some(0xFFFF) {
        scan -= 2;
    }
    if scan <= 0x20 {
        return Err("PlayStation STY palette number table not found".to_string());
    }
    let palette_list_start = scan;
    let mut palette_numbers = Vec::new();
    let mut index = 0usize;
    while palette_list_start + index * 2 + 2 <= sprite_table {
        let value = psx_u16(data, palette_list_start + index * 2)
            .ok_or("PlayStation STY palette number table is truncated")?;
        if index >= sprite_count && value == 0 {
            break;
        }
        palette_numbers.push(value);
        index += 1;
    }
    if palette_numbers.len() < sprite_count {
        return Err("PlayStation STY palette number table is too short".to_string());
    }
    let palette_count = palette_numbers.iter().copied().max().unwrap_or(0) as usize + 1;

    let tile_base = data
        .len()
        .checked_sub(PSX_TILE_BLOCKS * PSX_TILE_BLOCK_SIZE)
        .ok_or_else(|| "PlayStation STY file is too small for its tile data".to_string())?;
    if tile_base <= pixel_base {
        return Err("PlayStation STY file is too small".to_string());
    }
    // The palettes sit at a fixed point of the video memory layout, 7½ pages
    // after the sprite data, not at a fixed distance from the tiles: the
    // shipped STE file is 96 bytes shorter than 298 palette lines plus the
    // sprite pages would need, so anchoring them at the tile data shifted
    // every palette by 96 bytes.
    let palette_base = pixel_base + PSX_SPRITE_REGION_SIZE;
    if palette_base >= tile_base {
        return Err("PlayStation STY palette table overlaps the tile data".to_string());
    }

    // The palette lines themselves. The file may end before the last line
    // does (STE clips the final line with the tile data); missing entries
    // read as transparent black.
    let mut palettes = Vec::with_capacity(palette_count);
    for palette in 0..palette_count {
        let base = palette_base + palette * PSX_PALETTE_SIZE;
        let mut colours = Vec::with_capacity(256);
        for colour in 0..256 {
            let offset = base + colour * 2;
            let value = if offset + 2 <= tile_base {
                psx_u16(data, offset).ok_or("PlayStation STY palette data is truncated")?
            } else {
                0
            };
            colours.push(value);
        }
        palettes.push(colours);
    }

    // Material lists and the recycled car list. The car flag bytes start
    // right after the font table (0x20 in the shipped files).
    let font_table_end = 0x10 + 2 + font_count * 2;
    let list_start = (font_table_end + usize::from(sprite_counts[0]) + 3) & !3;
    let mut position = list_start;
    let mut material_groups = Vec::with_capacity(9);
    for _ in 0..9 {
        let mut tiles = Vec::new();
        loop {
            if position + 2 > palette_list_start {
                return Err("PlayStation STY material lists are malformed".to_string());
            }
            let value =
                psx_u16(data, position).ok_or("PlayStation STY material lists are truncated")?;
            position += 2;
            if value == 0 {
                break;
            }
            tiles.push(value);
        }
        material_groups.push(tiles);
    }
    let mut recycled = Vec::new();
    while position < pixel_base {
        let value = *data
            .get(position)
            .ok_or("PlayStation STY recycled car list is truncated")?;
        position += 1;
        if value == 0xFF {
            break;
        }
        recycled.push(value);
    }

    // Sprite index records. Car sprites are 8-bit unless their palette only
    // holds 16 colours (the wrecks); everything else is 4-bit.
    let mut sources = Vec::with_capacity(sprite_count);
    for (index, number) in palette_numbers.iter().enumerate().take(sprite_count) {
        let four_bit = !(index < usize::from(sprite_counts[0])
            && psx_palette_is_8bpp(
                palettes
                    .get(usize::from(*number))
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
            ));
        sources.push(psx_record_source(data, sprite_table + index * 8, four_bit)?);
    }

    // The 16-byte car info header: sprite count, car remap count, unknowns.
    let mut car_header = None;
    let mut scan = (delta_records + delta_count * 8 + 1) & !1;
    while scan + 20 <= pixel_base {
        if psx_u16(data, scan) == Some(sprite_count as u16)
            && psx_u16(data, scan + 2) == Some(PSX_CAR_REMAP_COUNT as u16)
        {
            car_header = Some(scan);
            break;
        }
        scan += 2;
    }
    let car_header =
        car_header.ok_or_else(|| "PlayStation STY car info header not found".to_string())?;

    let remaps = &palette_numbers[sprite_count..];
    if remaps.len() < PSX_CAR_REMAP_COUNT {
        return Err("PlayStation STY remap palette list is too short".to_string());
    }
    let car_remaps: Vec<u16> = remaps[..PSX_CAR_REMAP_COUNT].to_vec();
    let first_car_remap = car_remaps[0];
    let ped_end = remaps
        .iter()
        .skip(PSX_CAR_REMAP_COUNT)
        .position(|value| *value == first_car_remap)
        .map(|position| PSX_CAR_REMAP_COUNT + position)
        .unwrap_or(remaps.len());
    let ped_remaps: Vec<u16> = remaps[PSX_CAR_REMAP_COUNT..ped_end].to_vec();

    // The car info records end where the validated delta position table
    // begins.
    let mut offset = car_header + 16;
    let mut last_sprite: i64 = -1;
    let mut cari_end = None;
    let mut delta_table = None;
    while offset + 15 <= pixel_base {
        if last_sprite + 1 >= i64::from(sprite_counts[0]) {
            if let Some(table) =
                psx_validate_delta_table(data, offset, pixel_base, sprite_counts[0], delta_count)
            {
                delta_table = Some(table);
                cari_end = Some(offset);
                break;
            }
        }
        let remaps_count = usize::from(
            *data
                .get(offset + 4)
                .ok_or("PlayStation STY car info is truncated")?,
        );
        let doors_count = usize::from(
            *data
                .get(offset + 14 + remaps_count)
                .ok_or("PlayStation STY car info is truncated")?,
        );
        if data[offset + 1] > 1 || remaps_count > PSX_CAR_REMAP_COUNT || doors_count > 8 {
            break;
        }
        if data[offset + 1] != 0 {
            last_sprite += 1;
        }
        offset += 15 + remaps_count + doors_count * 2;
    }
    let (cari_end, delta_table) = match (cari_end, delta_table) {
        (Some(end), Some(table)) => (end, table),
        _ => return Err("PlayStation STY car info is malformed".to_string()),
    };
    let car_info = data[car_header + 16..cari_end].to_vec();

    // Sprite pages: everything between the end marker and the tile data.
    let pixel = data[pixel_base..tile_base].to_vec();

    // Convert each car delta piece into PC-style changed-pixel runs. The
    // open-door pieces reach past the car sprite's sides, so each car sprite
    // with deltas gets a copy padded evenly (keeping the centre) to fit them.
    let mut deltas = Vec::new();
    let mut position = delta_table;
    let car_sprite_count = usize::from(sprite_counts[0]);
    for (car_sprite, source) in sources.iter_mut().enumerate().take(car_sprite_count) {
        let count =
            usize::from(psx_u16(data, position).ok_or("PlayStation STY delta table is truncated")?);
        let first = usize::from(
            psx_u16(data, position + 2).ok_or("PlayStation STY delta table is truncated")?,
        );
        position += 4;
        if count == 0 {
            continue;
        }

        let car = *source;
        let car_width = i64::from(car.width);
        let car_height = i64::from(car.height);
        let mut pieces = Vec::with_capacity(count);
        let mut pad_x: i64 = 0;
        let mut pad_y: i64 = 0;
        for piece in 0..count {
            let x = psx_i16(data, position).ok_or("PlayStation STY delta table is truncated")?;
            let y =
                psx_i16(data, position + 2).ok_or("PlayStation STY delta table is truncated")?;
            position += 4;
            let source =
                psx_record_source(data, delta_records + (first + piece) * 8, car.four_bit)?;
            let left = car_width / 2 + i64::from(x) - i64::from(source.width) / 2;
            let top = car_height / 2 + i64::from(y) - i64::from(source.height) / 2;
            pad_x = pad_x
                .max(-left)
                .max(left + i64::from(source.width) - car_width);
            pad_y = pad_y
                .max(-top)
                .max(top + i64::from(source.height) - car_height);
            pieces.push((source, left, top));
        }

        // The delta runs address rows 256 pixels apart, so stay narrower.
        let max_pad_x = (255 - car_width).max(0) / 2;
        let max_pad_y = (255 - car_height).max(0) / 2;
        let (pad_x, pad_y) = (pad_x.min(max_pad_x) as u16, pad_y.min(max_pad_y) as u16);
        source.width = car_width as u16 + pad_x * 2;
        source.height = car_height as u16 + pad_y * 2;
        source.pad_x = pad_x;
        source.pad_y = pad_y;
        let padded_width = i64::from(source.width);
        let padded_height = i64::from(source.height);

        for (source, left, top) in pieces {
            let left = left + i64::from(pad_x);
            let top = top + i64::from(pad_y);
            let indices = psx_sprite_indices(&pixel, &source)
                .ok_or("PlayStation STY delta piece is out of range")?;
            let piece_width = usize::from(source.width);
            let piece_height = usize::from(source.height);
            let mut instructions = Vec::new();
            let mut run_position = 0usize;
            for row in 0..piece_height {
                let y = top + row as i64;
                if y < 0 || y >= padded_height {
                    continue;
                }
                let mut column = 0usize;
                while column < piece_width {
                    let x = left + column as i64;
                    if x < 0 || x >= padded_width || indices[row * piece_width + column] == 0 {
                        column += 1;
                        continue;
                    }
                    let run_start_x = x;
                    let mut run = Vec::new();
                    while column < piece_width {
                        let x = left + column as i64;
                        if x < 0 || x >= padded_width {
                            break;
                        }
                        let value = indices[row * piece_width + column];
                        if value == 0 {
                            break;
                        }
                        run.push(value);
                        column += 1;
                    }
                    let start = y as usize * 256 + run_start_x as usize;
                    let run_length = run.len();
                    instructions.push(StyDeltaInstruction {
                        offset: (start - run_position) as u16,
                        data: run,
                    });
                    run_position = start + run_length;
                }
            }
            deltas.push(StyCarDelta {
                sprite: car_sprite as u16,
                instructions,
            });
        }
    }

    let mut fonts = Vec::with_capacity(font_count);
    let mut base = 0u16;
    for size in font_sizes {
        fonts.push(StyFontInfo { base, size });
        base = base.saturating_add(size);
    }

    Ok(PsxTables {
        sprite_counts,
        sources,
        palette_numbers,
        car_remaps,
        ped_remaps,
        palettes,
        fonts,
        car_info,
        deltas,
        recycled,
        material_groups,
        tiles: data[tile_base..].to_vec(),
        pixel,
        delta_pieces: delta_count,
    })
}

/// Build a small but complete PlayStation STY file for testing.
///
/// Layout: tables, end marker, 8 sprite pages, 232 palette lines and 6 tile
/// blocks. The sprite table holds one mirrored 8-bit car with two delta
/// pieces, two 4-bit peds and the mission font's signature glyphs. The file
/// length is chosen so the end marker sits exactly `0xD0000` bytes before
/// the end.
#[cfg(test)]
pub(crate) fn synthetic_ps1() -> Vec<u8> {
    let mut data = Vec::new();
    // Sprite counts: car, ped, code object, map object, user, font.
    for count in [1u16, 2, 0, 0, 0, 5] {
        data.extend_from_slice(&count.to_le_bytes());
    }
    // Delta piece count, then zero.
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    // Font count and glyph counts.
    data.extend_from_slice(&2u16.to_le_bytes());
    for size in [1u16, 4] {
        data.extend_from_slice(&size.to_le_bytes());
    }
    // One flag byte per car sprite, padded to the next 4-byte boundary.
    data.extend_from_slice(&[1]);
    while data.len() % 4 != 0 {
        data.push(0);
    }
    // Nine zero-terminated material lists.
    for group in [&[1u16][..], &[2u16][..], &[], &[], &[], &[], &[], &[], &[]] {
        for tile in group {
            data.extend_from_slice(&tile.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
    }
    // Recycled car models ending in 255.
    data.extend_from_slice(&[1u8, 255]);
    // Per-tile flags ending in 0xFFFF.
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&0xFFFFu16.to_le_bytes());
    // Palette numbers: one per sprite, then remaps, ending in zero. The car
    // uses 8-bit palette 294, the peds 16-colour palette 293, the glyphs
    // 16-colour palette 295; 37 car remaps (palette 292), one ped remap, then
    // the car remaps again. The file stores 296 palette lines after the 7½
    // sprite pages, so the highest number must be 295.
    for palette in [294u16, 293, 293, 295, 295, 295, 295, 295] {
        data.extend_from_slice(&palette.to_le_bytes());
    }
    for _ in 0..37 {
        data.extend_from_slice(&292u16.to_le_bytes());
    }
    data.extend_from_slice(&293u16.to_le_bytes());
    for _ in 0..37 {
        data.extend_from_slice(&292u16.to_le_bytes());
    }
    data.extend_from_slice(&0u16.to_le_bytes());

    // The sprite index table is located through a 4-aligned glyph signature.
    while data.len() % 4 != 0 {
        data.push(0);
    }

    let record = |page: u16, y: u16, x: u16, w: u8, h: u8, width_pixels: u8, flags: u8| {
        let address = (u32::from(page) << 16) | (u32::from(y) << 8) | u32::from(x);
        let mut record = [0u8; 8];
        record[..4].copy_from_slice(&address.to_le_bytes());
        record[4] = w;
        record[5] = h;
        record[6] = width_pixels;
        record[7] = flags;
        record
    };

    // Car: mirrored 8-bit, two stored bytes (four full pixels), two rows.
    data.extend_from_slice(&record(0, 10, 0, 2, 2, 0, 1));
    // Peds: 4-bit, two bytes (four pixels), two rows.
    data.extend_from_slice(&record(0, 20, 10, 2, 2, 0, 0));
    data.extend_from_slice(&record(0, 20, 12, 2, 2, 0, 0));
    // Font 0: one 1×1 glyph.
    data.extend_from_slice(&record(0, 50, 0, 1, 1, 1, 0));
    // Font 1: '!', '"', '#' and '$' — glyphs 0, 1 and 3 carry the signature.
    data.extend_from_slice(&record(0, 60, 0, 2, 16, 3, 0));
    data.extend_from_slice(&record(0, 80, 0, 3, 16, 5, 0));
    data.extend_from_slice(&record(0, 100, 0, 1, 1, 1, 0));
    data.extend_from_slice(&record(0, 120, 0, 3, 16, 6, 0));
    // Delta pieces: two 2×2 8-bit images.
    data.extend_from_slice(&record(0, 140, 0, 2, 2, 0, 0));
    data.extend_from_slice(&record(0, 142, 0, 2, 2, 0, 0));

    // Car info header: sprite count, car remap count, six unknowns.
    data.extend_from_slice(&8u16.to_le_bytes());
    data.extend_from_slice(&37u16.to_le_bytes());
    for value in [1u16, 2, 3, 4, 5, 6] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    // Car info records: two cars sharing sprite 0.
    let car_record = |model: u8, raw_sprite: u8, remaps: &[u8], doors: &[(i8, i8)]| {
        let mut record = vec![
            model,
            raw_sprite,
            10,
            5,
            remaps.len() as u8,
            2,
            0,
            11,
            1,
            1,
            1,
            1,
            0,
            0,
        ];
        record.extend_from_slice(remaps);
        record.push(doors.len() as u8);
        for (x, y) in doors {
            record.push(*x as u8);
            record.push(*y as u8);
        }
        record
    };
    data.extend_from_slice(&car_record(1, 1, &[0], &[(2, 3)]));
    data.extend_from_slice(&car_record(2, 0, &[], &[]));
    // Delta positions, 4-aligned: one entry for the car sprite. The second
    // piece sticks out past the car's right side.
    while data.len() % 4 != 0 {
        data.push(0);
    }
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    for (x, y) in [(0i16, 0i16), (4, 0)] {
        data.extend_from_slice(&x.to_le_bytes());
        data.extend_from_slice(&y.to_le_bytes());
    }
    // End of the tables.
    data.extend_from_slice(&0xFFFFu32.to_le_bytes());

    // Sprite pages: seven full pages and half an eighth.
    let mut pixel = vec![0u8; PSX_SPRITE_REGION_SIZE];
    let set = |pixel: &mut Vec<u8>, y: usize, x: usize, value: u8| {
        pixel[y * 256 + x] = value;
    };
    // Car (mirrored): stored rows [1, 2] and [3, 0].
    set(&mut pixel, 10, 0, 1);
    set(&mut pixel, 10, 1, 2);
    set(&mut pixel, 11, 0, 3);
    // Peds (4-bit): the left pixel is the low nibble, so bytes 0x21 and 0x43
    // decode as pixels 1, 2, 3, 4.
    set(&mut pixel, 20, 10, 0x21);
    set(&mut pixel, 20, 11, 0x43);
    set(&mut pixel, 21, 10, 0x65);
    set(&mut pixel, 21, 11, 0x87);
    // Font 0's glyph and the mission font's glyphs.
    set(&mut pixel, 50, 0, 1);
    for row in 0..16usize {
        set(&mut pixel, 60 + row, 0, 0x01);
        set(&mut pixel, 120 + row, 0, 0x11);
    }
    // Delta pieces: [5, 5] / [0, 5] and solid 6.
    set(&mut pixel, 140, 0, 5);
    set(&mut pixel, 140, 1, 5);
    set(&mut pixel, 141, 0, 0);
    set(&mut pixel, 141, 1, 5);
    for row in 0..2usize {
        set(&mut pixel, 142 + row, 0, 6);
        set(&mut pixel, 142 + row, 1, 6);
    }
    data.extend_from_slice(&pixel);

    // Palette lines: 296 lines of 256 15-bit colours. Palettes 293 and 295
    // hold 16 distinct colours plus one filler; 292 and 294 hold 256 distinct
    // colours (8-bit), with the remap palette inverted so remaps are visible.
    let mut palettes = vec![0u16; 296 * 256];
    for palette in [293usize, 295] {
        for (colour, value) in palettes[palette * 256..(palette + 1) * 256]
            .iter_mut()
            .enumerate()
        {
            *value = if colour < 16 { colour as u16 } else { 0x7FFF };
        }
    }
    for (palette, invert) in [(294usize, false), (292usize, true)] {
        for (colour, value) in palettes[palette * 256..(palette + 1) * 256]
            .iter_mut()
            .enumerate()
        {
            let colour = colour as u16;
            let red = if invert {
                31 - (colour & 31)
            } else {
                colour & 31
            };
            *value = red | ((colour >> 3) & 31) << 5 | ((colour >> 6) & 31) << 10;
        }
    }
    for value in palettes {
        data.extend_from_slice(&value.to_le_bytes());
    }

    // Tiles: six blocks of 64 32×32 4-bit tiles plus their palettes.
    let mut tiles = vec![0u8; 6 * PSX_TILE_BLOCK_SIZE];
    for y in 0..PSX_TILE_SIZE {
        for x in 0..PSX_TILE_SIZE {
            let value = (((x + y) % 15) + 1) as u8;
            let index = y * 128 + x / 2;
            tiles[index] |= if x % 2 == 0 { value } else { value << 4 };
        }
    }
    // Tile 0's palette: identity map, so pixel value v shows rgb15(v).
    for colour in 0..16u16 {
        let offset = 0x8000 + colour as usize * 2;
        tiles[offset] = colour as u8;
        tiles[offset + 1] = (colour >> 8) as u8;
    }
    data.extend_from_slice(&tiles);
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse the PlayStation files from `GTA_STYLE_VIEWER_PS1_DATA` (or the
    /// legacy `STY_VIEWER_PS1_DATA`) when the variable points at a directory
    /// with PS1 city style files. The repository never contains game data, so
    /// the test passes when the variable is unset or the directory holds no
    /// `.sty` files.
    #[test]
    fn parses_local_playstation_files_when_available() {
        let Some(directory) = crate::env_var("GTA_STYLE_VIEWER_PS1_DATA", "STY_VIEWER_PS1_DATA")
        else {
            return;
        };
        let Ok(directory) = directory.into_string() else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&directory) else {
            return;
        };
        let mut first_car_palettes = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .and_then(|name| name.to_str())
                .map(|name| name.eq_ignore_ascii_case("sty"))
                != Some(true)
            {
                continue;
            }
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let sty = StyFile::parse(&data).expect("PlayStation file parses");
            assert_eq!(sty.kind(), StyKind::PlayStation);
            assert_eq!(sty.tile_size(), (32, 32));
            assert_eq!(sty.sprite_index_count(), 2088);
            assert_eq!(
                sty.sprite_graphic_counts().unwrap(),
                [77, 474, 548, 90, 180, 719]
            );
            assert_eq!(sty.tile_count(), 384);
            assert_eq!(sty.fonts().len(), 7);
            assert_eq!(sty.car_infos().len(), 83);
            assert!(!sty.recycled_car_models().is_empty());
            assert_eq!(sty.spec_groups().len(), 9);
            eprintln!(
                "{name}: 2088 sprites, {} cars, {} palettes, 384 tiles",
                sty.car_infos().len(),
                sty.extract_palette_data().unwrap().physical_palette_count()
                    - (PSX_TILE_BLOCKS * PSX_TILES_PER_BLOCK)
            );
            // The cities share their palette table, so every file must decode
            // the same palette 1 (an early car palette). This guards against
            // a file whose palette table start was located wrongly.
            let palettes = sty.extract_palette_data().expect("palette data");
            first_car_palettes.push((
                name.clone(),
                palettes.rgb_palette(palettes.sprite_virtual_palette(3)),
            ));

            let palettes = sty.extract_palette_data().expect("palette data");
            assert_eq!(palettes.physical_palette_count(), 298 + 384);

            // Every sprite and tile decodes without panicking.
            for index in 0..sty.sprite_index_count() {
                let _ = sty.parse_sprite(&palettes, index);
            }
            for index in 0..sty.tile_count() {
                let _ = sty.parse_tile(&palettes, index);
            }
            // Every glyph of every font decodes.
            for (font_index, font) in sty.fonts().iter().enumerate() {
                for glyph in 0..usize::from(font.size) {
                    let _ = sty.parse_font_glyph(&palettes, font_index, glyph);
                }
            }
            // Every car decodes, alone and with its first two deltas.
            for info in sty.car_infos() {
                let Some(sprite_index) = sty.car_sprite_index(info.model) else {
                    continue;
                };
                let deltas = sty.car_deltas(u16::from(info.sprite));
                if deltas.is_empty() {
                    continue;
                }
                let ids: Vec<usize> = (0..deltas.len().min(2)).collect();
                let _ = sty.parse_sprite_with_deltas(
                    &palettes,
                    sprite_index,
                    SpritePalette::Own,
                    &ids,
                    true,
                );
                let _ = sty.parse_sprite_with_deltas(
                    &palettes,
                    sprite_index,
                    SpritePalette::Own,
                    &ids,
                    false,
                );
            }
        }

        // All files must have decoded the same shared palette table.
        if first_car_palettes.len() > 1 {
            let (_, reference) = &first_car_palettes[0];
            for (name, palette) in &first_car_palettes {
                assert_eq!(
                    palette, reference,
                    "{name} decodes a different palette table"
                );
            }
        }
    }

    fn push_section(data: &mut Vec<u8>, kind: &[u8; 4], section_data: &[u8]) {
        data.extend_from_slice(kind);
        data.extend_from_slice(&(section_data.len() as u32).to_le_bytes());
        data.extend_from_slice(section_data);
    }

    fn psx_pixel(sprite: &StySprite, x: usize, y: usize) -> [u8; 4] {
        let offset = (y * sprite.width as usize + x) * 4;
        sprite.pixels[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn parses_synthetic_playstation_tables() {
        let data = synthetic_ps1();
        let sty = StyFile::parse(&data).unwrap();
        assert_eq!(sty.kind(), StyKind::PlayStation);
        assert_eq!(sty.version, 0);
        assert_eq!(sty.tile_size(), (32, 32));
        assert_eq!(sty.sprite_graphic_counts(), Some([1, 2, 0, 0, 0, 5]));
        assert_eq!(sty.sprite_graphic_bases(), Some([0, 1, 3, 3, 3, 3]));
        assert_eq!(sty.sprite_index_count(), 8);
        assert_eq!(sty.fonts().len(), 2);
        assert_eq!(sty.fonts()[1].base, 1);
        assert_eq!(sty.tile_count(), 384);
        assert_eq!(sty.car_infos().len(), 2);
        assert_eq!(sty.car_infos()[0].sprite, 0);
        assert_eq!(sty.car_infos()[1].sprite, 0);
        assert_eq!(sty.recycled_car_models(), vec![1]);
        assert_eq!(sty.spec_groups().len(), 9);
        assert_eq!(sty.delta_piece_count(), Some(2));
        assert_eq!(sty.object_infos(), Vec::new());
        assert_eq!(
            sty.table_summary(),
            "8 sprites, 2 fonts, 296 palettes, 384 tiles"
        );

        let palettes = sty.extract_palette_data().unwrap();
        assert_eq!(palettes.counts, [384, 8, 37, 1, 0, 0, 0, 0]);
        assert_eq!(palettes.bases[..4], [0, 384, 392, 429]);
        assert_eq!(palettes.physical_palette_count(), 296 + 384);
        assert_eq!(palettes.physical_palette(0), Some(296));
        assert_eq!(palettes.physical_palette(384), Some(294));
        assert_eq!(palettes.physical_palette(385), Some(293));
        assert_eq!(palettes.physical_palette(384 + 8), Some(292));
    }

    #[test]
    fn decodes_synthetic_playstation_sprites() {
        let data = synthetic_ps1();
        let sty = StyFile::parse(&data).unwrap();
        let palettes = sty.extract_palette_data().unwrap();

        // The car palette holds 256 distinct 15-bit colours; the ped palette
        // the first 16.
        let car_colour = |index: u8| psx_rgb15(u16::from(index));
        let ped_colour = |index: usize| psx_rgb15(index as u16);

        // Ped: 4-bit pixels, two per byte, low nibble left.
        let ped = sty.parse_sprite(&palettes, 1).unwrap();
        assert_eq!((ped.width, ped.height), (4, 2));
        assert_eq!(psx_pixel(&ped, 0, 0)[..3], ped_colour(1));
        assert_eq!(psx_pixel(&ped, 1, 0)[..3], ped_colour(2));
        assert_eq!(psx_pixel(&ped, 3, 1)[..3], ped_colour(8));
        assert_eq!(psx_pixel(&ped, 0, 0)[3], 255);

        // Car: mirrored 8-bit, stored two bytes wide, padded for its deltas.
        let car = sty.parse_sprite(&palettes, 0).unwrap();
        assert_eq!((car.width, car.height), (10, 2));
        assert_eq!(psx_pixel(&car, 3, 0)[..3], car_colour(1));
        assert_eq!(psx_pixel(&car, 6, 0)[..3], car_colour(1));
        assert_eq!(psx_pixel(&car, 5, 1), [0, 0, 0, 0]);

        // The mission font's '!' matches the signature and decodes 4-bit.
        let bang = sty.parse_font_glyph(&palettes, 1, 0).unwrap();
        assert_eq!((bang.width, bang.height), (3, 16));
        assert_eq!(psx_pixel(&bang, 0, 0)[..3], ped_colour(1));
        assert_eq!(psx_pixel(&bang, 1, 0), [0, 0, 0, 0]);

        // Font remaps are not part of PlayStation files.
        assert_eq!(palettes.counts[7], 0);
    }

    #[test]
    fn applies_synthetic_playstation_deltas() {
        let data = synthetic_ps1();
        let sty = StyFile::parse(&data).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        let car_colour = |index: u8| psx_rgb15(u16::from(index));

        // Two pieces: the first lands on the car, the second sticks out past
        // its right side.
        assert_eq!(sty.car_deltas(0).len(), 2);
        assert_eq!(sty.car_delta_count(0), 2);

        let overlay = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[0, 1], true)
            .unwrap();
        assert_eq!((overlay.width, overlay.height), (10, 2));
        assert_eq!(psx_pixel(&overlay, 4, 0)[..3], car_colour(5));
        assert_eq!(psx_pixel(&overlay, 5, 1)[..3], car_colour(5));
        assert_eq!(psx_pixel(&overlay, 8, 0)[..3], car_colour(6));
        assert_eq!(psx_pixel(&overlay, 9, 1)[..3], car_colour(6));
        assert_eq!(psx_pixel(&overlay, 3, 0)[..3], car_colour(1));
        assert_eq!(psx_pixel(&overlay, 0, 0), [0, 0, 0, 0]);

        // Delta-only view: cropped to the changed pixels.
        let only = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[0, 1], false)
            .unwrap();
        assert_eq!((only.width, only.height), (6, 2));
        assert_eq!(psx_pixel(&only, 0, 0)[..3], car_colour(5));
        assert_eq!(psx_pixel(&only, 4, 0)[..3], car_colour(6));
        assert_eq!(psx_pixel(&only, 4, 1)[..3], car_colour(6));

        // A single delta shows just that piece.
        let single = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[1], false)
            .unwrap();
        assert_eq!((single.width, single.height), (2, 2));
        assert_eq!(psx_pixel(&single, 0, 0)[..3], car_colour(6));

        // A car remap recolours the car and its deltas alike. The remap
        // palette inverts its red channel.
        let remapped = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::CarRemap(0), &[1], false)
            .unwrap();
        assert_eq!(psx_pixel(&remapped, 0, 0)[..3], psx_rgb15(25));
    }

    #[test]
    fn decodes_synthetic_playstation_tiles() {
        let data = synthetic_ps1();
        let sty = StyFile::parse(&data).unwrap();
        let palettes = sty.extract_palette_data().unwrap();

        let tile = sty.parse_tile(&palettes, 0).unwrap();
        assert_eq!((tile.width, tile.height), (32, 32));
        assert_eq!(psx_pixel(&tile, 0, 0)[..3], psx_rgb15(1));
        assert_eq!(psx_pixel(&tile, 4, 3)[..3], psx_rgb15(8));

        // Tile 1 is empty; tiles of the other blocks are transparent.
        let empty = sty.parse_tile(&palettes, 1).unwrap();
        assert_eq!(psx_pixel(&empty, 0, 0), [0, 0, 0, 0]);
        let other_block = sty.parse_tile(&palettes, 64).unwrap();
        assert_eq!(psx_pixel(&other_block, 0, 0), [0, 0, 0, 0]);

        // Tile palettes are appended after the file palettes.
        assert_eq!(
            palettes.physical_palette(palettes.tile_virtual_palette(0)),
            Some(296)
        );
    }

    #[test]
    fn groups_synthetic_playstation_tiles_by_material() {
        let data = synthetic_ps1();
        let sty = StyFile::parse(&data).unwrap();
        let groups = sty.tile_groups();
        assert_eq!(groups[1], 2);
        assert_eq!(groups[2], 3);
        assert_eq!(groups[0], 0);
    }

    fn sprite_table_entry(data_ptr: u32, width: u8, height: u8) -> [u8; 8] {
        [
            data_ptr as u8,
            (data_ptr >> 8) as u8,
            (data_ptr >> 16) as u8,
            (data_ptr >> 24) as u8,
            width,
            height,
            0,
            0,
        ]
    }

    /// A synthetic style with one page of physical palettes, one tile
    /// palette, four sprite palettes and two car-remap palettes.
    fn palette_sty() -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        // One page of 64 physical palettes; colour 1 of palette 3 is red.
        let mut ppal = vec![0u8; 65536];
        let offset = 3 * 4 + 256;
        ppal[offset] = 0; // B
        ppal[offset + 1] = 0; // G
        ppal[offset + 2] = 255; // R
        ppal[offset + 3] = 255; // A
        push_section(&mut file, b"PPAL", &ppal);

        // Four sprites in total.
        let mut sprb = Vec::new();
        for count in [2u16, 2, 0, 0, 0, 0] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        // One tile palette, four sprite palettes and two car-remap palettes.
        let mut palb = Vec::new();
        for count in [1u16, 4, 2, 0, 0, 0, 0, 0] {
            palb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"PALB", &palb);

        // Virtual palettes: tile -> 3, sprites -> 3, 3, 4, 3, remaps -> 3, 3.
        let mut palx = Vec::new();
        for physical in [3u16, 3, 3, 4, 3, 3, 3] {
            palx.extend_from_slice(&physical.to_le_bytes());
        }
        push_section(&mut file, b"PALX", &palx);

        file
    }

    #[test]
    fn finds_the_sprites_and_virtual_palettes_that_use_a_physical_palette() {
        let sty = StyFile::parse(&palette_sty()).expect("synthetic STY should parse");
        let palettes = sty.extract_palette_data().unwrap();

        assert_eq!(palettes.physical_palette_count(), 64);

        assert!(palettes.physical_palette_is_used(3));
        assert!(palettes.physical_palette_is_used(4));
        assert!(!palettes.physical_palette_is_used(9));

        assert_eq!(
            palettes.virtual_palettes_using_physical(3),
            vec![
                ("Tile", vec![0]),
                ("Sprite", vec![0, 1, 3]),
                ("Car remap", vec![0, 1]),
            ]
        );
        assert_eq!(
            palettes.virtual_palettes_using_physical(4),
            vec![("Sprite", vec![2])]
        );
        assert_eq!(palettes.virtual_palettes_using_physical(9), Vec::new());

        assert_eq!(palettes.colour(3, 1), [255, 0, 0]);
        assert_eq!(palettes.rgb_palette(1)[1], [255, 0, 0]);
    }

    fn synthetic_sty() -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        // One physical palette, colour 1 is red.
        let mut ppal = vec![0u8; 65536];
        let red_offset = 256;
        ppal[red_offset] = 0; // B
        ppal[red_offset + 1] = 0; // G
        ppal[red_offset + 2] = 255; // R
        ppal[red_offset + 3] = 255; // A
        push_section(&mut file, b"PPAL", &ppal);

        // One font sprite, at the start of the font range.
        let mut sprb = Vec::new();
        for count in [0u16, 0, 0, 0, 0, 1] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        let mut fonb = Vec::new();
        fonb.extend_from_slice(&1u16.to_le_bytes());
        fonb.extend_from_slice(&1u16.to_le_bytes());
        push_section(&mut file, b"FONB", &fonb);

        // Every virtual palette maps to physical palette 0.
        push_section(&mut file, b"PALX", &vec![0u8; 32768]);

        // One 1×1 glyph using palette index 1.
        let mut sprg = vec![0u8; 256];
        sprg[0] = 1;
        push_section(&mut file, b"SPRG", &sprg);

        push_section(&mut file, b"SPRX", &sprite_table_entry(0, 1, 1));

        let mut palb = Vec::new();
        for count in [0u16, 1, 0, 0, 0, 0, 0, 0] {
            palb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"PALB", &palb);

        file
    }

    #[test]
    fn parses_sections_and_common_metadata() {
        let sty = StyFile::parse(&synthetic_sty()).expect("synthetic STY should parse");

        assert_eq!(sty.version, 700);
        assert_eq!(sty.sections.len(), 7);
        assert_eq!(sty.section(b"PPAL").unwrap().data.len(), 65536);
        assert_eq!(sty.sprite_index_count(), 1);
        assert_eq!(sty.tile_count(), 0);
        assert!(sty.spec_groups().is_empty());
        assert_eq!(sty.tile_groups()[608], 0);
        assert_eq!(sty.sprite_graphic_bases(), Some([0, 0, 0, 0, 0, 0]));
        assert_eq!(sty.sprite_graphic_counts(), Some([0, 0, 0, 0, 0, 1]));
        assert_eq!(sty.fonts(), vec![StyFontInfo { base: 0, size: 1 }]);
    }

    #[test]
    fn decodes_glyphs_with_their_own_palette() {
        let sty = StyFile::parse(&synthetic_sty()).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        let glyph = sty.parse_font_glyph(&palettes, 0, 0).unwrap();

        assert_eq!((glyph.width, glyph.height), (1, 1));
        assert_eq!(glyph.pixels, vec![255, 0, 0, 255]);
        assert!(glyph.has_visible_pixels());
        assert_eq!(palettes.sprite_virtual_palette(0), 0);
        assert_eq!(palettes.physical_palette(0), Some(0));
        assert_eq!(palettes.physical_palette_count(), 64);
        assert!(!StySprite {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 0, 0],
        }
        .has_visible_pixels());
        assert_eq!(sty.font_glyph_sprite_index(0, 0), Some(0));
        assert_eq!(sty.parse_font_glyph(&palettes, 0, 1), None);
    }

    #[test]
    fn decodes_tiles_from_paged_layout_with_their_own_palette() {
        let mut file = synthetic_sty();
        let mut tiles = vec![0u8; TILE_PAGE_SIZE * 2];
        tiles[0] = 1; // tile 0, top-left
        tiles[64] = 1; // tile 1, top-left: next tile in the page
        tiles[TILE_PAGE_SIZE - 1] = 1; // tile 15, bottom-right
        tiles[TILE_PAGE_SIZE] = 1; // tile 16, first tile of page 1
        push_section(&mut file, b"TILE", &tiles);

        let sty = StyFile::parse(&file).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        assert_eq!(sty.tile_count(), 32);
        assert_eq!(palettes.tile_virtual_palette(1), 1);
        assert!(sty.parse_tile(&palettes, 0).is_some());

        for index in [0, 1, 15, 16] {
            let tile = sty.parse_tile(&palettes, index).unwrap();
            assert_eq!((tile.width, tile.height), (64, 64));
            let pixel = if index == 15 { 4095 * 4 } else { 0 };
            assert_eq!(tile.pixels[pixel..pixel + 4], [255, 0, 0, 255]);
        }
        assert_eq!(
            sty.parse_tile(&palettes, 0).unwrap().pixels[4..8],
            [0, 0, 0, 0]
        );
        assert!(sty.parse_tile(&palettes, 32).is_none());
    }

    #[test]
    fn parses_spec_surface_groups_and_builds_the_tile_lookup() {
        let mut file = synthetic_sty();
        let mut spec = Vec::new();
        for group in SPEC_FIRST_GROUP..=10 {
            let tiles: Vec<u16> = match group {
                2 => vec![260, 259, 676, 675],
                4 => (608..=619).collect(),
                10 => vec![991, 1024], // out-of-range IDs must be ignored in the lookup
                _ => Vec::new(),
            };
            for tile in tiles {
                spec.extend_from_slice(&tile.to_le_bytes());
            }
            spec.extend_from_slice(&0u16.to_le_bytes());
        }
        push_section(&mut file, b"SPEC", &spec);

        let sty = StyFile::parse(&file).unwrap();
        let groups = sty.spec_groups();
        assert_eq!(groups.len(), SPEC_GROUP_COUNT);
        assert_eq!(groups[0], [260, 259, 676, 675]);
        assert_eq!(groups[2], (608..=619).collect::<Vec<_>>());

        let table = sty.tile_groups();
        assert_eq!(table.len(), TILE_ID_COUNT);
        assert_eq!(table[260], 2);
        assert_eq!(table[608], 4);
        assert_eq!(table[619], 4);
        assert_eq!(table[620], 0);
        assert_eq!(table[991], 10);
        assert_eq!(table[1023], 0);
        assert_eq!(spec_material_name(2), Some("GRASS_DIRT"));
        assert_eq!(spec_material_name(4), Some("WATER"));
        assert_eq!(spec_material_name(8), Some("METAL"));
        assert_eq!(spec_material_name(10), Some("GRASS_DIRT_WALL"));
        assert_eq!(spec_material_name(0), None);
        assert_eq!(spec_material_name(11), None);
    }

    fn car_record(
        model: u8,
        raw_sprite: u8,
        collision_width: u8,
        collision_height: u8,
        remaps: &[u8],
        doors: &[(i8, i8)],
    ) -> Vec<u8> {
        let mut record = vec![
            model,
            raw_sprite,
            collision_width,
            collision_height,
            remaps.len() as u8,
            2,    // passengers
            3,    // wreck
            20,   // rating
            1,    // front wheel offset
            2,    // rear wheel offset
            3,    // front window offset
            4,    // rear window offset
            0x10, // info flags
            0x20, // secondary info flags
        ];
        record.extend_from_slice(remaps);
        record.push(doors.len() as u8);
        for (x, y) in doors {
            record.push(*x as u8);
            record.push(*y as u8);
        }
        record
    }

    #[test]
    fn links_cari_models_and_obji_types_to_sprites() {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut sprb = Vec::new();
        for count in [3u16, 0, 0, 4, 0, 1] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        let mut cari = Vec::new();
        cari.extend(car_record(10, 1, 24, 48, &[3, 7], &[(1, 2), (-3, 4)]));
        cari.extend(car_record(11, 1, 24, 48, &[], &[]));
        cari.extend(car_record(12, 0, 24, 48, &[0], &[(5, 6)]));
        cari.extend(car_record(20, 2, 28, 52, &[], &[]));
        push_section(&mut file, b"CARI", &cari);

        let mut obji = Vec::new();
        for (object_type, sprites) in [(7u8, 2u8), (8, 0), (9, 2)] {
            obji.push(object_type);
            obji.push(sprites);
        }
        push_section(&mut file, b"OBJI", &obji);

        let sty = StyFile::parse(&file).unwrap();
        assert_eq!(sty.car_infos().len(), 4);
        assert_eq!(
            sty.car_infos()
                .iter()
                .map(|info| info.sprite)
                .collect::<Vec<_>>(),
            [0, 1, 1, 2]
        );
        assert_eq!(sty.car_models_for_sprite(0), [10]);
        assert_eq!(sty.car_models_for_sprite(1), [11, 12]);
        assert_eq!(sty.car_models_for_sprite(2), [20]);
        assert_eq!(sty.car_models_for_sprite(3), Vec::<u8>::new());
        assert_eq!(sty.car_sprite_index(12), Some(1));

        let first = &sty.car_infos()[0];
        assert_eq!(first.collision_width, 24);
        assert_eq!(first.collision_height, 48);
        assert_eq!(first.remaps, [3, 7]);
        assert_eq!(
            first.doors,
            [StyCarDoor { x: 1, y: 2 }, StyCarDoor { x: -3, y: 4 }]
        );
        assert!(!first.doors[0].bus());
        assert_eq!(first.doors[0].adjusted_x(), 1);
        assert_eq!(first.info_flags, 0x10);
        assert_eq!(first.info_flags_2, 0x20);

        assert_eq!(sty.object_infos().len(), 3);
        assert_eq!(sty.object_sprite_range(7), Some((3, 2)));
        assert_eq!(sty.object_sprite_range(8), Some((5, 0)));
        assert_eq!(sty.object_sprite_range(9), Some((5, 2)));
        assert_eq!(sty.object_sprite_range(10), None);
        assert_eq!(sty.object_type_for_sprite(3), Some(7));
        assert_eq!(sty.object_type_for_sprite(4), Some(7));
        assert_eq!(sty.object_type_for_sprite(5), Some(9));
        assert_eq!(sty.object_type_for_sprite(6), Some(9));
        assert_eq!(sty.object_type_for_sprite(7), None);
        assert_eq!(sty.code_object_sprite_index(546), Some(3 + 546));
        assert_eq!(car_turret(54).map(|turret| turret.object_id), Some(546));
        assert_eq!(car_turret(17).map(|turret| turret.object_id), Some(278));
        assert_eq!(car_turret(22).map(|turret| turret.object_id), Some(285));
        assert!(car_turret(0).is_none());
    }

    #[test]
    fn parses_and_applies_car_deltas() {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut ppal = vec![0u8; 65536];
        ppal[256 + 2] = 255; // physical 0, colour 1: red
        ppal[512 + 1] = 255; // physical 0, colour 2: green
        push_section(&mut file, b"PPAL", &ppal);

        let mut sprb = Vec::new();
        for count in [1u16, 0, 0, 0, 0, 0] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        push_section(&mut file, b"PALX", &vec![0u8; 32768]);

        let mut sprg = vec![0u8; 512];
        sprg[0] = 1;
        sprg[1] = 2;
        sprg[256] = 2;
        sprg[257] = 2;
        push_section(&mut file, b"SPRG", &sprg);

        push_section(&mut file, b"SPRX", &sprite_table_entry(0, 2, 2));

        let mut delx = Vec::new();
        delx.extend_from_slice(&0u16.to_le_bytes());
        delx.push(1); // one delta
        delx.push(0);
        delx.extend_from_slice(&8u16.to_le_bytes()); // eight bytes in DELS
        push_section(&mut file, b"DELX", &delx);

        let mut dels = Vec::new();
        dels.extend_from_slice(&1u16.to_le_bytes()); // start at x=1
        dels.push(1);
        dels.push(1); // palette index 1
        dels.extend_from_slice(&255u16.to_le_bytes()); // next line, x=1
        dels.push(1);
        dels.push(1);
        push_section(&mut file, b"DELS", &dels);

        push_section(&mut file, b"PALB", &[0u8; 16]);

        let sty = StyFile::parse(&file).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        let deltas = sty.car_deltas(0);
        assert_eq!(deltas.len(), 1);
        assert_eq!(sty.car_delta_count(0), 1);
        assert_eq!(deltas[0].instructions.len(), 2);
        assert_eq!(deltas[0].bounds(), Some((1, 0, 1, 2)));
        assert_eq!(car_delta_use(2), "front left dent");

        let base = sty
            .parse_sprite_with_palette(&palettes, 0, SpritePalette::Own)
            .unwrap();
        assert_eq!(
            base.pixels,
            [255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255]
        );

        let overlay = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[0], true)
            .unwrap();
        assert_eq!(overlay.width, 2);
        assert_eq!(
            overlay.pixels,
            [255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255]
        );

        let only = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[0], false)
            .unwrap();
        assert_eq!((only.width, only.height), (1, 2));
        assert_eq!(only.pixels, [255, 0, 0, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn marks_walk_in_bus_doors() {
        let positive = StyCarDoor { x: 86, y: 38 };
        let negative = StyCarDoor { x: -86, y: -38 };
        let ordinary = StyCarDoor { x: 20, y: 12 };

        assert!(positive.bus());
        assert_eq!(positive.adjusted_x(), 22);
        assert!(negative.bus());
        assert_eq!(negative.adjusted_x(), -22);
        assert!(!ordinary.bus());
        assert_eq!(ordinary.adjusted_x(), 20);
    }

    #[test]
    fn fstyle_has_no_car_or_object_links() {
        let sty = StyFile::parse(&synthetic_sty()).unwrap();
        assert!(sty.car_infos().is_empty());
        assert!(sty.car_models_for_sprite(0).is_empty());
        assert_eq!(sty.car_sprite_index(0), None);
        assert!(sty.object_infos().is_empty());
        assert_eq!(sty.object_sprite_range(0), None);
        assert_eq!(sty.object_type_for_sprite(0), None);
    }

    #[test]
    fn decodes_sprites_with_their_own_or_remap_palettes() {
        let sty = StyFile::parse(&synthetic_sty()).unwrap();
        let mut ppal = vec![0u8; 65536];
        ppal[256 + 2] = 255; // physical palette 0, colour 1: red
        ppal[256 + 4 + 1] = 255; // physical palette 1, colour 1: green
        let palettes = PaletteData {
            counts: [1, 1, 1, 1, 1, 1, 1, 1],
            bases: [0, 1, 2, 3, 4, 5, 6, 7],
            phys_palette: vec![0, 0, 1, 0, 0, 0, 1, 1],
            ppal,
        };

        assert_eq!(palettes.sprite_virtual_palette(0), 1);
        assert_eq!(palettes.car_remap_virtual_palette(0), 2);
        assert_eq!(palettes.ped_remap_virtual_palette(0), 3);
        assert_eq!(palettes.code_object_remap_virtual_palette(0), 4);
        assert_eq!(palettes.map_object_remap_virtual_palette(0), 5);
        assert_eq!(palettes.user_remap_virtual_palette(0), 6);
        assert_eq!(palettes.font_remap_virtual_palette(0), 7);

        let own = sty
            .parse_sprite_with_palette(&palettes, 0, SpritePalette::Own)
            .unwrap();
        let remapped = sty
            .parse_sprite_with_palette(&palettes, 0, SpritePalette::CarRemap(0))
            .unwrap();
        assert_eq!(own.pixels, [255, 0, 0, 255]);
        assert_eq!(remapped.pixels, [0, 255, 0, 255]);

        let user_remapped = sty
            .parse_sprite_with_palette(&palettes, 0, SpritePalette::UserRemap(0))
            .unwrap();
        let font_remapped = sty
            .parse_sprite_with_palette(&palettes, 0, SpritePalette::FontRemap(0))
            .unwrap();
        assert_eq!(user_remapped.pixels, [0, 255, 0, 255]);
        assert_eq!(font_remapped.pixels, [0, 255, 0, 255]);

        assert_eq!(palettes.palette_category(0), Some(("Tile", 0)));
        assert_eq!(palettes.palette_category(1), Some(("Sprite", 0)));
        assert_eq!(palettes.palette_category(2), Some(("Car remap", 0)));
        assert_eq!(palettes.palette_category(3), Some(("Ped remap", 0)));
        assert_eq!(palettes.palette_category(4), Some(("Code-object remap", 0)));
        assert_eq!(palettes.palette_category(5), Some(("Map-object remap", 0)));
        assert_eq!(palettes.palette_category(6), Some(("User remap", 0)));
        assert_eq!(palettes.palette_category(7), Some(("Font remap", 0)));
        assert_eq!(palettes.palette_category(8), None);
    }

    #[test]
    fn reads_font_metrics_from_the_space_and_a_glyphs() {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut sprb = Vec::new();
        for count in [0u16, 0, 0, 0, 0, 78] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        let mut fonb = Vec::new();
        fonb.extend_from_slice(&1u16.to_le_bytes());
        fonb.extend_from_slice(&78u16.to_le_bytes());
        push_section(&mut file, b"FONB", &fonb);

        let mut sprx = vec![0u8; 78 * 8];
        let space = sprite_table_entry(256, 13, 22);
        sprx[FONT_SPACE_GLYPH * 8..FONT_SPACE_GLYPH * 8 + 8].copy_from_slice(&space);
        let letter_a = sprite_table_entry(0, 17, 22);
        sprx[FONT_LINE_HEIGHT_GLYPH * 8..FONT_LINE_HEIGHT_GLYPH * 8 + 8].copy_from_slice(&letter_a);
        push_section(&mut file, b"SPRX", &sprx);

        let sty = StyFile::parse(&file).unwrap();
        assert_eq!(sty.font_glyph_size(0, 32), Some((17, 22)));
        assert_eq!(sty.font_glyph_size(0, 77), Some((13, 22)));
        assert_eq!(sty.font_space_advance(0), Some(13.0));
        assert_eq!(sty.font_line_height(0), Some(22.0));
        assert_eq!(sty.font_space_advance(1), None);
        assert_eq!(sty.font_line_height(1), None);
    }

    #[test]
    fn maps_car_models_and_ratings_to_names() {
        assert_eq!(car_model_name(4), Some("BANKVAN"));
        assert_eq!(car_model_name(84), Some("EDSELFBI"));
        assert_eq!(car_model_name(86), Some("KRSNABUS"));
        assert_eq!(car_model_name(9), None);
        assert_eq!(car_model_name(87), None);

        assert_eq!(car_rating_name(1), Some("bad"));
        assert_eq!(car_rating_name(11), Some("average"));
        assert_eq!(car_rating_name(21), Some("good"));
        assert_eq!(car_rating_name(23), Some("good ×3"));
        assert_eq!(car_rating_name(99), Some("doesn't appear"));
        assert_eq!(car_rating_name(0), None);
    }

    #[test]
    fn maps_characters_to_glyphs() {
        assert_eq!(glyph_for_char('!'), Some(0));
        assert_eq!(glyph_for_char('A'), Some(32));
        assert_eq!(glyph_for_char('~'), Some(93));
        assert_eq!(glyph_for_char(' '), None);
        assert_eq!(glyph_for_char('Ä'), Some(98));
        assert_eq!(char_for_glyph(0), Some('!'));
        assert_eq!(char_for_glyph(32), Some('A'));
        assert_eq!(char_for_glyph(94), None);
        assert_eq!(char_for_glyph(98), Some('Ä'));
    }

    #[test]
    fn fstyle_like_layout_has_fourteen_fonts_and_no_tiles() {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut sprb = Vec::new();
        for count in [0u16, 0, 2, 0, 42, 1722] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        let sizes = [
            140u16, 1, 1, 140, 144, 144, 144, 144, 144, 144, 144, 144, 144, 144,
        ];
        let mut fonb = Vec::new();
        fonb.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
        for size in sizes {
            fonb.extend_from_slice(&size.to_le_bytes());
        }
        push_section(&mut file, b"FONB", &fonb);

        let sty = StyFile::parse(&file).unwrap();
        let fonts = sty.fonts();
        assert_eq!(fonts.len(), 14);
        assert_eq!(fonts[0], StyFontInfo { base: 0, size: 140 });
        assert_eq!(
            fonts[3],
            StyFontInfo {
                base: 142,
                size: 140
            }
        );
        assert_eq!(
            fonts[13],
            StyFontInfo {
                base: 1578,
                size: 144
            }
        );
        assert_eq!(sty.sprite_graphic_bases(), Some([0, 0, 0, 2, 2, 44]));
        assert!(sty.section(b"TILE").is_none());
        assert!(sty.section(b"SPEC").is_none());
    }

    #[test]
    fn empty_and_out_of_range_sprite_entries_do_not_panic() {
        let sty = StyFile::parse(&synthetic_sty()).unwrap();
        let palettes = sty.extract_palette_data().unwrap();

        assert!(sty.sprite_entry(1).is_none());
        assert!(sty.parse_sprite(&palettes, 1).is_none());
        assert!(sty.font_glyph_sprite_index(99, 0).is_none());
        assert!(sty.parse_font_glyph(&palettes, 99, 0).is_none());
    }

    #[test]
    fn rejects_invalid_files() {
        assert!(StyFile::parse(b"").is_err());
        assert!(StyFile::parse(b"NOPE\0\0").is_err());

        let mut truncated = Vec::from(b"GBST");
        truncated.extend_from_slice(&700u16.to_le_bytes());
        truncated.extend_from_slice(b"PPAL");
        truncated.extend_from_slice(&100u32.to_le_bytes());
        assert!(StyFile::parse(&truncated).is_err());
    }

    #[test]
    fn delta_conflicts_only_exclude_the_same_car_part() {
        // Dents, lights and mirrors can be combined with doors.
        assert!(!car_deltas_conflict(2, 7));
        assert!(!car_deltas_conflict(4, 11));
        assert!(!car_deltas_conflict(15, 24));
        // Front and back doors are separate parts.
        assert!(!car_deltas_conflict(7, 11));
        assert!(!car_deltas_conflict(24, 28));
        // Left and right sides of the car are separate parts.
        assert!(!car_deltas_conflict(7, 24));
        // States of the same door exclude each other.
        assert!(car_deltas_conflict(7, 8));
        assert!(car_deltas_conflict(11, 14));
        assert!(car_deltas_conflict(24, 27));
        assert!(car_deltas_conflict(28, 31));
    }

    #[test]
    fn applies_multiple_car_deltas_in_selection_order() {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut ppal = vec![0u8; 65536];
        ppal[256 + 2] = 255; // colour 1: red
        ppal[512 + 1] = 255; // colour 2: green
        push_section(&mut file, b"PPAL", &ppal);

        let mut sprb = Vec::new();
        for count in [1u16, 0, 0, 0, 0, 0] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        push_section(&mut file, b"PALX", &vec![0u8; 32768]);

        let mut sprg = vec![0u8; 256];
        sprg[0] = 2; // base pixel is green
        push_section(&mut file, b"SPRG", &sprg);
        push_section(&mut file, b"SPRX", &sprite_table_entry(0, 1, 1));

        // Two deltas that both change the same pixel: the first sets it to
        // red, the second to green.
        let mut delx = Vec::new();
        delx.extend_from_slice(&0u16.to_le_bytes());
        delx.push(2); // two deltas
        delx.push(0);
        delx.extend_from_slice(&4u16.to_le_bytes());
        delx.extend_from_slice(&4u16.to_le_bytes());
        push_section(&mut file, b"DELX", &delx);

        let mut dels = Vec::new();
        dels.extend_from_slice(&0u16.to_le_bytes());
        dels.push(1);
        dels.push(1); // red
        dels.extend_from_slice(&0u16.to_le_bytes());
        dels.push(1);
        dels.push(2); // green
        push_section(&mut file, b"DELS", &dels);

        push_section(&mut file, b"PALB", &[0u8; 16]);

        let sty = StyFile::parse(&file).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        assert_eq!(sty.car_delta_count(0), 2);

        let red_then_green = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[0, 1], true)
            .unwrap();
        assert_eq!(red_then_green.pixels, [0, 255, 0, 255]);

        let green_then_red = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[1, 0], true)
            .unwrap();
        assert_eq!(green_then_red.pixels, [255, 0, 0, 255]);

        let only_changed = sty
            .parse_sprite_with_deltas(&palettes, 0, SpritePalette::Own, &[0, 1], false)
            .unwrap();
        assert_eq!((only_changed.width, only_changed.height), (1, 1));
        assert_eq!(only_changed.pixels, [0, 255, 0, 255]);
    }

    #[test]
    fn font_glyphs_can_use_a_shared_font_remap_palette() {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut ppal = vec![0u8; 65536];
        ppal[256 + 2] = 255; // physical 0, colour 1: red
        ppal[256 + 4 + 1] = 255; // physical 1, colour 1: green
        push_section(&mut file, b"PPAL", &ppal);

        let mut sprb = Vec::new();
        for count in [0u16, 0, 0, 0, 0, 1] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        let mut fonb = Vec::new();
        fonb.extend_from_slice(&1u16.to_le_bytes());
        fonb.extend_from_slice(&1u16.to_le_bytes());
        push_section(&mut file, b"FONB", &fonb);

        // One ordinary sprite palette and one shared font remap palette.
        let mut palb = Vec::new();
        for count in [0u16, 1, 0, 0, 0, 0, 0, 1] {
            palb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"PALB", &palb);

        let mut palx = Vec::new();
        for physical in [0u16, 1] {
            palx.extend_from_slice(&physical.to_le_bytes());
        }
        push_section(&mut file, b"PALX", &palx);

        let mut sprg = vec![0u8; 256];
        sprg[0] = 1;
        push_section(&mut file, b"SPRG", &sprg);
        push_section(&mut file, b"SPRX", &sprite_table_entry(0, 1, 1));

        let sty = StyFile::parse(&file).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        assert_eq!(palettes.counts[7], 1);

        let own = sty
            .parse_font_glyph_with_palette(&palettes, 0, 0, SpritePalette::Own)
            .unwrap();
        assert_eq!(own.pixels, [255, 0, 0, 255]);

        let remapped = sty
            .parse_font_glyph_with_palette(&palettes, 0, 0, SpritePalette::FontRemap(0))
            .unwrap();
        assert_eq!(remapped.pixels, [0, 255, 0, 255]);
    }
}
