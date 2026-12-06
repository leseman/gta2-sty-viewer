//! GTA2 STY style-file parser.
//!
//! This is a deliberately small, read-only parser for the parts of the format
//! that the viewer needs: sections, palettes, tiles, sprites, fonts and glyph
//! decoding. It supports the city-style `TILE` graphics, but does not require
//! them or the other city-only sections (`SPEC`, `CARI`, ...) to be present,
//! so the frontend file `fstyle.sty` remains fully supported.
//!
//! File layout:
//!
//! ```text
//! header:  "GBST" (4 bytes) + version (u16 little-endian)
//! section: type (4 bytes) + size (u32 little-endian) + data (size bytes)
//! ```
//!
//! Sprite pixels are 8-bit indices into a virtual palette. `PALB` stores
//! palette counts, `PALX` maps virtual palettes to physical palettes and
//! `PPAL` stores the physical palettes as BGRA columns in 64 KiB pages.

const TILE_WIDTH: usize = 64;
const TILE_HEIGHT: usize = 64;
const TILE_PAGE_SIZE: usize = 256 * 256;
const TILES_PER_PAGE: usize = 16;
const MAX_TILE_COUNT: usize = 992;
const TILE_ID_COUNT: usize = 1024;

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

/// A parsed STY file.
#[derive(Debug, Clone)]
pub struct StyFile {
    pub version: u16,
    pub sections: Vec<StySection>,
}

impl StyFile {
    /// Parse the STY sections from raw file data.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 6 || &data[0..4] != b"GBST" {
            return Err("Not a valid STY file (missing GBST magic)".to_string());
        }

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

        Ok(Self { version, sections })
    }

    /// Get the first section of a given type.
    pub fn section(&self, section_type: &[u8; 4]) -> Option<&StySection> {
        self.sections
            .iter()
            .find(|section| &section.section_type == section_type)
    }

    /// The palette counts from `PALB`.
    pub fn palette_counts(&self) -> Option<[u16; 8]> {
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

    /// Extract `PALB`/`PALX`/`PPAL` palette data.
    pub fn extract_palette_data(&self) -> Option<PaletteData> {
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

    /// The variable-length car records of the `CARI` section.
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
        let Some(section) = self.section(b"CARI") else {
            return Vec::new();
        };
        let data = &section.data;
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
    /// stream as `(offset, length, data)` records. Truncated trailing data is
    /// ignored rather than treated as a malformed file.
    pub fn car_deltas(&self, sprite: u16) -> Vec<StyCarDelta> {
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

    /// The two-byte map-object records of the `OBJI` section.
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

    /// Number of entries in the `SPRX` sprite index table.
    pub fn sprite_index_count(&self) -> usize {
        self.section(b"SPRX")
            .map(|section| section.data.len() / 8)
            .unwrap_or(0)
    }

    /// Number of 64×64 tiles in complete pages of the `TILE` section.
    ///
    /// The shipped city styles contain 992 tiles. A missing section, as in
    /// `fstyle.sty`, or a trailing partial page contributes no entries.
    pub fn tile_count(&self) -> usize {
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

    /// The fonts declared by `FONB`.
    pub fn fonts(&self) -> Vec<StyFontInfo> {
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

    /// The `SPRX` entry of a global sprite index.
    pub fn sprite_entry(&self, index: usize) -> Option<SpriteEntry> {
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

        let virtual_palette = match palette {
            SpritePalette::Own => palettes.sprite_virtual_palette(index),
            SpritePalette::CarRemap(remap) => palettes.car_remap_virtual_palette(remap),
            SpritePalette::PedRemap(remap) => palettes.ped_remap_virtual_palette(remap),
            SpritePalette::CodeObjectRemap(remap) => {
                palettes.code_object_remap_virtual_palette(remap)
            }
            SpritePalette::MapObjectRemap(remap) => {
                palettes.map_object_remap_virtual_palette(remap)
            }
            SpritePalette::UserRemap(remap) => palettes.user_remap_virtual_palette(remap),
            SpritePalette::FontRemap(remap) => palettes.font_remap_virtual_palette(remap),
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn push_section(data: &mut Vec<u8>, kind: &[u8; 4], section_data: &[u8]) {
        data.extend_from_slice(kind);
        data.extend_from_slice(&(section_data.len() as u32).to_le_bytes());
        data.extend_from_slice(section_data);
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
