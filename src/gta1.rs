//! GTA1 `.G24` / `.GRY` style-file parser and tile decoder.
//!
//! Both formats store 64×64, 8-bit indexed tiles in a paged layout (4 tiles
//! per scanline row). `.G24` (version 336) uses 64 KiB-paged 24-bit CLUTs;
//! `.GRY` (version 325) uses a flat 768-byte 6-bit RGB palette plus 256 remap
//! tables. The decoder produces `StySprite` values in the atlas slots the CMP
//! converter uses: side byte `N` → slot `N`, lid byte `N` → slot `256 + N`.
//!
//! Ported from the DMA CityScape Data Structure v12.10 (§3.7, §3.8) and the
//! verified reference rules in `VBGAMER45/gta1-mapeditor`, originally written
//! for the GMP viewer's `src/gta1/g24.rs`.

use crate::sty::StySprite;

/// Retail GTA1 `.G24` version code.
pub const VERSION: u32 = 336;

/// Retail GTA1 `.GRY` (8-bit) version code.
pub const GRY_VERSION: u32 = 325;

const HEADER_SIZE: usize = 64;
const TILE_BYTES: usize = 64 * 64; // 4096
/// Tiles per scanline row in the paged pixel layout.
const TILES_PER_ROW: usize = 4;
const ROW_STRIDE: usize = TILES_PER_ROW * 64; // 256 bytes per scanline
const BLOCK_ROW_BYTES: usize = 64 * ROW_STRIDE; // 16384
const CLUT_PAGE_SIZE: usize = 65536;
/// Bytes per 256-entry 32-bit CLUT (256 × 4 bytes BGRA).
const PALETTE_BYTES: usize = 256 * 4;

/// Parsed `.G24` header (16 little-endian u32 fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct G24Header {
    pub version: u32,
    pub side_size: u32,
    pub lid_size: u32,
    pub aux_size: u32,
    pub anim_size: u32,
    pub clut_size: u32,
    pub tile_clut_size: u32,
    pub sprite_clut_size: u32,
    pub newcar_clut_size: u32,
    pub font_clut_size: u32,
    pub palette_index_size: u32,
    pub object_info_size: u32,
    pub car_size: u32,
    pub sprite_info_size: u32,
    pub sprite_graphics_size: u32,
    pub sprite_numbers_size: u32,
}

impl G24Header {
    /// Number of side tiles.
    pub fn side_tiles(&self) -> usize {
        (self.side_size as usize) / TILE_BYTES
    }

    /// Number of lid tiles.
    pub fn lid_tiles(&self) -> usize {
        (self.lid_size as usize) / TILE_BYTES
    }

    /// Number of aux tiles.
    pub fn aux_tiles(&self) -> usize {
        (self.aux_size as usize) / TILE_BYTES
    }
}

/// Byte offsets of every section in a `.G24` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct G24Offsets {
    pub tiles: usize,
    pub anim: usize,
    pub clut: usize,
    pub palette_index: usize,
    pub object_info: usize,
    pub car_info: usize,
    pub sprite_info: usize,
    pub sprite_graphics: usize,
    pub sprite_numbers: usize,
}

/// Parsed `.G24` style: header, offsets, and the raw byte slices needed for
/// tile decoding.
#[derive(Debug, Clone)]
pub struct G24Style {
    pub header: G24Header,
    /// Section offsets, kept for completeness; not needed after parsing.
    #[expect(dead_code)]
    pub offsets: G24Offsets,
    /// Raw tile pixel data (side + lid + aux, padded to a 4-tile boundary).
    pub tile_data: Vec<u8>,
    /// Raw CLUT data, padded to 64 KiB pages.
    pub clut_data: Vec<u8>,
    /// Palette indices: 4 CLUT entries per file tile (one per remap).
    pub palette_indices: Vec<u16>,
    /// Raw `car_info` section (variable-length car records).
    pub car_data: Vec<u8>,
    /// Raw `sprite_info` section (variable-length sprite records).
    pub sprite_info_data: Vec<u8>,
    /// Raw `sprite_graphics` section (256×256 8-bit pages).
    pub sprite_graphics: Vec<u8>,
    /// `sprite_numbers`: per-category sprite counts (21 × u16).
    pub sprite_numbers: Vec<u16>,
}

impl G24Style {
    /// Number of tile CLUTs (`tile_clut_size` / 1024 bytes per 256×4 palette).
    pub fn tile_clut_count(&self) -> usize {
        (self.header.tile_clut_size as usize) / PALETTE_BYTES
    }

    /// Resolve a sprite's CLUT field to a physical palette number.
    pub fn sprite_palette(&self, clut: u16) -> u16 {
        let index = self.tile_clut_count() + clut as usize;
        self.palette_indices.get(index).copied().unwrap_or(0)
    }
}

/// Whether `data` looks like a GTA1 `.G24` style file.
pub fn is_g24(data: &[u8]) -> bool {
    parse(data).is_ok()
}

/// Parse a `.G24` style file, validating the header and section bounds.
pub fn parse(data: &[u8]) -> Result<G24Style, String> {
    if data.len() < HEADER_SIZE {
        return Err(format!(
            "GTA1 G24 header is truncated: needs {HEADER_SIZE} bytes, has {}",
            data.len()
        ));
    }

    let header = parse_header(data)?;
    if header.version != VERSION {
        return Err(format!(
            "unsupported GTA1 G24 version {}; expected {VERSION}",
            header.version
        ));
    }

    let offsets = compute_offsets(&header)?;
    let file_len = data.len();

    // The sprite_numbers section must end exactly at the file length.
    let sprite_numbers_end = offsets
        .sprite_numbers
        .checked_add(to_usize(header.sprite_numbers_size)?)
        .ok_or_else(|| "GTA1 G24 sprite_numbers offset overflows".to_string())?;
    if sprite_numbers_end != file_len {
        return Err(format!(
            "GTA1 G24 sections end at byte {sprite_numbers_end}, but the file is {file_len} bytes"
        ));
    }

    // Extract the tile data (padded to a 4-tile page boundary).
    let tile_data_len = offsets.anim - offsets.tiles;
    let tile_data = data
        .get(offsets.tiles..offsets.anim)
        .ok_or_else(|| "GTA1 G24 tile section is out of bounds".to_string())?
        .to_vec();
    debug_assert_eq!(tile_data_len, tile_data.len());

    // Extract the CLUT data padded to 64 KiB pages.
    let clut_padded = round_up(to_usize(header.clut_size)?, CLUT_PAGE_SIZE);
    let clut_end = offsets
        .clut
        .checked_add(clut_padded)
        .ok_or_else(|| "GTA1 G24 CLUT section overflows".to_string())?;
    let clut_data = data
        .get(offsets.clut..clut_end)
        .ok_or_else(|| "GTA1 G24 CLUT section is out of bounds".to_string())?
        .to_vec();

    // Extract the palette indices.
    let palette_index_end = offsets
        .palette_index
        .checked_add(to_usize(header.palette_index_size)?)
        .ok_or_else(|| "GTA1 G24 palette_index offset overflows".to_string())?;
    let palette_bytes = data
        .get(offsets.palette_index..palette_index_end)
        .ok_or_else(|| "GTA1 G24 palette_index section is out of bounds".to_string())?;
    let mut palette_indices = Vec::with_capacity(palette_bytes.len() / 2);
    for chunk in palette_bytes.as_chunks::<2>().0 {
        palette_indices.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }

    let slice = |start: usize, end: usize, name: &str| -> Result<Vec<u8>, String> {
        data.get(start..end)
            .map(|bytes| bytes.to_vec())
            .ok_or_else(|| format!("GTA1 G24 {name} section is out of bounds"))
    };
    let car_data = slice(offsets.car_info, offsets.sprite_info, "car_info")?;
    let sprite_info_data = slice(offsets.sprite_info, offsets.sprite_graphics, "sprite_info")?;
    let sprite_graphics = slice(
        offsets.sprite_graphics,
        offsets.sprite_numbers,
        "sprite_graphics",
    )?;
    let sprite_numbers_bytes = slice(offsets.sprite_numbers, sprite_numbers_end, "sprite_numbers")?;
    let mut sprite_numbers = Vec::with_capacity(sprite_numbers_bytes.len() / 2);
    for chunk in sprite_numbers_bytes.as_chunks::<2>().0 {
        sprite_numbers.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }

    Ok(G24Style {
        header,
        offsets,
        tile_data,
        clut_data,
        palette_indices,
        car_data,
        sprite_info_data,
        sprite_graphics,
        sprite_numbers,
    })
}

/// Maximum atlas slots the viewer supports (side 0..=255 + lid 256..).
pub const MAX_TILE_SLOTS: usize = 1024;

/// Decode all side and lid tiles into `StySprite` values at the atlas slots
/// the CMP converter uses.
///
/// | Atlas slot | Face byte | File tile |
/// |---|---|---|
/// | `0..=255` (side) | `N` | `N` |
/// | `256..=256+lid_tiles` (lid) | `N` | `side_tiles + N` |
///
/// Slot 0 is left transparent (CMP face byte 0 means "no face"). File tile 0
/// of each section is reserved/blank, so face byte `N` maps to file tile `N`
/// directly (the reference editor's `tile + 1` shift is already accounted for
/// by the 1-based face bytes).
pub fn decode_tiles(style: &G24Style) -> Result<Vec<StySprite>, String> {
    let side_tiles = style.header.side_tiles();
    let lid_tiles = style.header.lid_tiles();

    // Atlas slots: 0..=255 for sides, 256+1..=256+lid_tiles for lids.
    // Slot 0 stays transparent. Total slots = 256 + lid_tiles + 1.
    let max_slot = 256 + lid_tiles; // inclusive upper bound
    if max_slot >= MAX_TILE_SLOTS {
        return Err(format!(
            "GTA1 G24 needs atlas slot {max_slot}, but the viewer supports at most {}",
            MAX_TILE_SLOTS - 1
        ));
    }

    let mut tiles: Vec<StySprite> = (0..=max_slot)
        .map(|_| StySprite {
            width: 64,
            height: 64,
            pixels: vec![0u8; 64 * 64 * 4],
        })
        .collect();

    // Decode side tiles: atlas slot N ← file tile N (N = 1..=255).
    let side_count = 255usize.min(side_tiles);
    for (n, tile) in tiles.iter_mut().enumerate().take(side_count + 1).skip(1) {
        let file_tile = n; // face byte N → file tile N
        if let Some(rgba) = decode_tile(style, file_tile)? {
            tile.pixels = rgba;
        }
    }

    // Decode lid tiles: atlas slot 256+N ← file tile side_tiles + N.
    for n in 1..=lid_tiles {
        let file_tile = side_tiles + n;
        let slot = 256 + n;
        if let Some(rgba) = decode_tile(style, file_tile)? {
            tiles[slot].pixels = rgba;
        }
    }

    Ok(tiles)
}

/// Decode a single file tile into 64×64 RGBA pixels.
///
/// Returns `None` if the tile's pixels fall outside the tile data section
/// (e.g. padding tiles at the end of the last page row).
fn decode_tile(style: &G24Style, file_tile: usize) -> Result<Option<Vec<u8>>, String> {
    let Some(pixels) = extract_tile_pixels(&style.tile_data, file_tile) else {
        return Ok(None);
    };

    // CLUT index for this tile at remap 0: palette_indices[4 * file_tile].
    let palette_slot = 4 * file_tile;
    let clut_index = style
        .palette_indices
        .get(palette_slot)
        .copied()
        .unwrap_or(0);

    let mut rgba = vec![0u8; TILE_BYTES * 4];
    for (i, &pixel) in pixels.iter().enumerate() {
        let dst = i * 4;
        if pixel == 0 {
            rgba[dst + 3] = 0; // transparent
            continue;
        }
        if let Some([r, g, b]) = clut_lookup(&style.clut_data, clut_index, pixel) {
            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = 255;
        }
    }
    Ok(Some(rgba))
}

/// Look up a pixel index in a CLUT.
///
/// ```text
/// page   = clut_index / 64
/// slot   = clut_index % 64
/// offset = page * 65536 + slot * 4 + pixel * 256
/// rgb    = (data[offset + 2], data[offset + 1], data[offset])  // BGR
/// ```
fn clut_lookup(clut_data: &[u8], clut_index: u16, pixel: u8) -> Option<[u8; 3]> {
    let page = usize::from(clut_index / 64);
    let slot = usize::from(clut_index % 64);
    let offset = page * CLUT_PAGE_SIZE + slot * 4 + usize::from(pixel) * 256;
    let end = offset + 3;
    let bytes = clut_data.get(offset..end)?;
    // BGR order in the file.
    Some([bytes[2], bytes[1], bytes[0]])
}

fn parse_header(data: &[u8]) -> Result<G24Header, String> {
    let read = |offset: usize| -> Result<u32, String> {
        let end = offset + 4;
        let bytes = data
            .get(offset..end)
            .ok_or_else(|| format!("G24 header read at byte {offset} is out of bounds"))?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    Ok(G24Header {
        version: read(0)?,
        side_size: read(4)?,
        lid_size: read(8)?,
        aux_size: read(12)?,
        anim_size: read(16)?,
        clut_size: read(20)?,
        tile_clut_size: read(24)?,
        sprite_clut_size: read(28)?,
        newcar_clut_size: read(32)?,
        font_clut_size: read(36)?,
        palette_index_size: read(40)?,
        object_info_size: read(44)?,
        car_size: read(48)?,
        sprite_info_size: read(52)?,
        sprite_graphics_size: read(56)?,
        sprite_numbers_size: read(60)?,
    })
}

fn compute_offsets(header: &G24Header) -> Result<G24Offsets, String> {
    // Tile data is padded to a multiple of 4 tiles (one page row).
    let side = to_usize(header.side_size)?;
    let lid = to_usize(header.lid_size)?;
    let aux = to_usize(header.aux_size)?;
    let total_tile_bytes = side
        .checked_add(lid)
        .and_then(|v| v.checked_add(aux))
        .ok_or_else(|| "GTA1 G24 tile sizes overflow".to_string())?;
    let total_blocks = total_tile_bytes / TILE_BYTES;
    let extra = (TILES_PER_ROW - (total_blocks % TILES_PER_ROW)) % TILES_PER_ROW;
    let tile_data_size = (total_blocks + extra) * TILE_BYTES;

    let tiles = HEADER_SIZE;
    let anim = tiles
        .checked_add(tile_data_size)
        .ok_or_else(|| "GTA1 G24 anim offset overflows".to_string())?;
    let clut = anim
        .checked_add(to_usize(header.anim_size)?)
        .ok_or_else(|| "GTA1 G24 clut offset overflows".to_string())?;
    let clut_padded = round_up(to_usize(header.clut_size)?, CLUT_PAGE_SIZE);
    let palette_index = clut
        .checked_add(clut_padded)
        .ok_or_else(|| "GTA1 G24 palette_index offset overflows".to_string())?;
    let object_info = palette_index
        .checked_add(to_usize(header.palette_index_size)?)
        .ok_or_else(|| "GTA1 G24 object_info offset overflows".to_string())?;
    let car_info = object_info
        .checked_add(to_usize(header.object_info_size)?)
        .ok_or_else(|| "GTA1 G24 car_info offset overflows".to_string())?;
    let sprite_info = car_info
        .checked_add(to_usize(header.car_size)?)
        .ok_or_else(|| "GTA1 G24 sprite_info offset overflows".to_string())?;
    let sprite_graphics = sprite_info
        .checked_add(to_usize(header.sprite_info_size)?)
        .ok_or_else(|| "GTA1 G24 sprite_graphics offset overflows".to_string())?;
    let sprite_numbers = sprite_graphics
        .checked_add(to_usize(header.sprite_graphics_size)?)
        .ok_or_else(|| "GTA1 G24 sprite_numbers offset overflows".to_string())?;

    Ok(G24Offsets {
        tiles,
        anim,
        clut,
        palette_index,
        object_info,
        car_info,
        sprite_info,
        sprite_graphics,
        sprite_numbers,
    })
}

fn round_up(value: usize, multiple: usize) -> usize {
    value.div_ceil(multiple) * multiple
}

fn to_usize(value: u32) -> Result<usize, String> {
    usize::try_from(value)
        .map_err(|_| format!("GTA1 style section size {value} does not fit in memory"))
}

// ─── .GRY (8-bit, version 325) ─────────────────────────────────────────────
//
// CDS §3.7: the .gry header has palette_size / remap_size / remap_index_size
// instead of the G24 CLUT fields. Tiles use the same paged layout; colours
// come from a flat 768-byte RGB palette (256 × 3 bytes) with optional
// 256×256-byte remap tables.

/// Parsed `.GRY` header (16 little-endian u32 fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GryHeader {
    pub version: u32,
    pub side_size: u32,
    pub lid_size: u32,
    pub aux_size: u32,
    pub anim_size: u32,
    pub palette_size: u32,
    pub remap_size: u32,
    pub remap_index_size: u32,
    pub object_info_size: u32,
    pub car_size: u32,
    pub sprite_info_size: u32,
    pub sprite_graphics_size: u32,
    pub sprite_numbers_size: u32,
}

impl GryHeader {
    pub fn side_tiles(&self) -> usize {
        (self.side_size as usize) / TILE_BYTES
    }

    pub fn lid_tiles(&self) -> usize {
        (self.lid_size as usize) / TILE_BYTES
    }
}

/// Parsed `.GRY` style with the sections needed for tile decoding.
#[derive(Debug, Clone)]
pub struct GryStyle {
    pub header: GryHeader,
    /// Raw tile pixel data (side + lid + aux, padded to a 4-tile boundary).
    pub tile_data: Vec<u8>,
    /// Flat RGB palette: 256 colours × 3 bytes.
    pub palette: Vec<u8>,
    /// Remap tables: 256 tables × 256 bytes each.
    pub remap_tables: Vec<u8>,
    /// Remap index: 256 tiles × 4 remap table numbers.
    pub remap_index: Vec<u8>,
    /// Raw `car_info` section (variable-length car records).
    pub car_data: Vec<u8>,
    /// Raw `sprite_info` section (variable-length sprite records).
    pub sprite_info_data: Vec<u8>,
    /// Raw `sprite_graphics` section (256×256 8-bit pages).
    pub sprite_graphics: Vec<u8>,
    /// `sprite_numbers`: per-category sprite counts (21 × u16).
    pub sprite_numbers: Vec<u16>,
}

/// `.GRY` header size: 13 u32 fields = 52 bytes (CDS §3.6, unlike G24's 64).
const GRY_HEADER_SIZE: usize = 52;

/// Whether `data` looks like a GTA1 `.GRY` (8-bit) style file.
pub fn is_gry(data: &[u8]) -> bool {
    parse_gry(data).is_ok()
}

/// Parse a `.GRY` style file.
pub fn parse_gry(data: &[u8]) -> Result<GryStyle, String> {
    if data.len() < GRY_HEADER_SIZE {
        return Err(format!(
            "GTA1 GRY header is truncated: needs {GRY_HEADER_SIZE} bytes, has {}",
            data.len()
        ));
    }
    let header = parse_gry_header(data)?;
    if header.version != GRY_VERSION {
        return Err(format!(
            "unsupported GTA1 GRY version {}; expected {GRY_VERSION}",
            header.version
        ));
    }

    // Compute section offsets (CDS §3.6 file layout).
    let side = to_usize(header.side_size)?;
    let lid = to_usize(header.lid_size)?;
    let aux = to_usize(header.aux_size)?;
    let total_tile_bytes = side
        .checked_add(lid)
        .and_then(|v| v.checked_add(aux))
        .ok_or_else(|| "GTA1 GRY tile sizes overflow".to_string())?;
    let total_blocks = total_tile_bytes / TILE_BYTES;
    let extra = (TILES_PER_ROW - (total_blocks % TILES_PER_ROW)) % TILES_PER_ROW;
    let tile_data_size = (total_blocks + extra) * TILE_BYTES;

    let tiles_start = GRY_HEADER_SIZE;
    let anim_start = tiles_start + tile_data_size;
    let palette_start = anim_start + to_usize(header.anim_size)?;
    let remap_start = palette_start + to_usize(header.palette_size)?;
    let remap_index_start = remap_start + to_usize(header.remap_size)?;
    let object_info_start = remap_index_start + to_usize(header.remap_index_size)?;
    let car_start = object_info_start + to_usize(header.object_info_size)?;
    let sprite_info_start = car_start + to_usize(header.car_size)?;
    let sprite_graphics_start = sprite_info_start + to_usize(header.sprite_info_size)?;
    let sprite_numbers_start = sprite_graphics_start + to_usize(header.sprite_graphics_size)?;
    let file_end = sprite_numbers_start + to_usize(header.sprite_numbers_size)?;

    if file_end != data.len() {
        return Err(format!(
            "GTA1 GRY sections end at byte {file_end}, but the file is {} bytes",
            data.len()
        ));
    }

    let tile_data = data
        .get(tiles_start..anim_start)
        .ok_or_else(|| "GTA1 GRY tile section is out of bounds".to_string())?
        .to_vec();
    let palette = data
        .get(palette_start..remap_start)
        .ok_or_else(|| "GTA1 GRY palette section is out of bounds".to_string())?
        .to_vec();
    let remap_tables = data
        .get(remap_start..remap_index_start)
        .ok_or_else(|| "GTA1 GRY remap section is out of bounds".to_string())?
        .to_vec();
    let remap_index = data
        .get(remap_index_start..object_info_start)
        .ok_or_else(|| "GTA1 GRY remap_index section is out of bounds".to_string())?
        .to_vec();

    let slice = |start: usize, end: usize, name: &str| -> Result<Vec<u8>, String> {
        data.get(start..end)
            .map(|bytes| bytes.to_vec())
            .ok_or_else(|| format!("GTA1 GRY {name} section is out of bounds"))
    };
    let car_data = slice(car_start, sprite_info_start, "car_info")?;
    let sprite_info_data = slice(sprite_info_start, sprite_graphics_start, "sprite_info")?;
    let sprite_graphics = slice(
        sprite_graphics_start,
        sprite_numbers_start,
        "sprite_graphics",
    )?;
    let sprite_numbers_bytes = slice(sprite_numbers_start, file_end, "sprite_numbers")?;
    let mut sprite_numbers = Vec::with_capacity(sprite_numbers_bytes.len() / 2);
    for chunk in sprite_numbers_bytes.as_chunks::<2>().0 {
        sprite_numbers.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }

    Ok(GryStyle {
        header,
        tile_data,
        palette,
        remap_tables,
        remap_index,
        car_data,
        sprite_info_data,
        sprite_graphics,
        sprite_numbers,
    })
}

/// Decode all side and lid tiles from a `.GRY` style into atlas slots.
///
/// Same slot mapping as G24: side byte `N` → slot `N`, lid byte `N` →
/// slot `256 + N`. Remap 0 is baked (remap_index[tile][0] is normally 0,
/// i.e. the identity remap table).
pub fn decode_gry_tiles(style: &GryStyle) -> Result<Vec<StySprite>, String> {
    let side_tiles = style.header.side_tiles();
    let lid_tiles = style.header.lid_tiles();

    let max_slot = 256 + lid_tiles;
    if max_slot >= MAX_TILE_SLOTS {
        return Err(format!(
            "GTA1 GRY needs atlas slot {max_slot}, but the viewer supports at most {}",
            MAX_TILE_SLOTS - 1
        ));
    }

    let mut tiles: Vec<StySprite> = (0..=max_slot)
        .map(|_| StySprite {
            width: 64,
            height: 64,
            pixels: vec![0u8; 64 * 64 * 4],
        })
        .collect();

    // Decode side tiles: atlas slot N ← file tile N.
    let side_count = 255usize.min(side_tiles);
    for (n, tile) in tiles.iter_mut().enumerate().take(side_count + 1).skip(1) {
        if let Some(rgba) = decode_gry_tile(style, n)? {
            tile.pixels = rgba;
        }
    }

    // Decode lid tiles: atlas slot 256+N ← file tile side_tiles + N.
    for n in 1..=lid_tiles {
        let file_tile = side_tiles + n;
        let slot = 256 + n;
        if let Some(rgba) = decode_gry_tile(style, file_tile)? {
            tiles[slot].pixels = rgba;
        }
    }

    Ok(tiles)
}

/// Scale a 6-bit VGA DAC palette value (0–63) to 8-bit (0–255) using bit
/// replication, so 63 maps exactly to 255.
fn scale_6bit_to_8bit(value: u8) -> u8 {
    (value << 2) | (value >> 4)
}

/// Decode a single `.GRY` file tile into 64×64 RGBA pixels.
fn decode_gry_tile(style: &GryStyle, file_tile: usize) -> Result<Option<Vec<u8>>, String> {
    // Same paged layout as G24.
    let pixels = extract_tile_pixels(&style.tile_data, file_tile);
    let Some(pixels) = pixels else {
        return Ok(None);
    };

    // Remap table for this tile at remap 0: remap_index[tile * 4 + 0].
    let remap_table_num = style.remap_index.get(file_tile * 4).copied().unwrap_or(0) as usize;
    let remap_table = style
        .remap_tables
        .get(remap_table_num * 256..(remap_table_num + 1) * 256)
        .unwrap_or(&[]);

    let mut rgba = vec![0u8; TILE_BYTES * 4];
    for (i, &pixel) in pixels.iter().enumerate() {
        let dst = i * 4;
        if pixel == 0 {
            rgba[dst + 3] = 0; // transparent
            continue;
        }
        // Apply remap, then look up the flat RGB palette. The GRY palette is
        // 6-bit VGA DAC (0–63 per channel), so scale to 8-bit with bit
        // replication: (v << 2) | (v >> 4) maps 63 → 255.
        let mapped = remap_table
            .get(usize::from(pixel))
            .copied()
            .unwrap_or(pixel);
        let pal_offset = usize::from(mapped) * 3;
        if let Some(rgb) = style.palette.get(pal_offset..pal_offset + 3) {
            rgba[dst] = scale_6bit_to_8bit(rgb[0]);
            rgba[dst + 1] = scale_6bit_to_8bit(rgb[1]);
            rgba[dst + 2] = scale_6bit_to_8bit(rgb[2]);
            rgba[dst + 3] = 255;
        }
    }
    Ok(Some(rgba))
}

/// Extract the 64×64 pixel bytes of a file tile from the paged tile data.
/// Returns `None` if the tile falls outside the data section.
fn extract_tile_pixels(tile_data: &[u8], file_tile: usize) -> Option<Vec<u8>> {
    let block_x = file_tile % TILES_PER_ROW;
    let block_y = file_tile / TILES_PER_ROW;
    let tile_base = block_y * BLOCK_ROW_BYTES + block_x * 64;
    let last_byte = tile_base + 63 * ROW_STRIDE + 63;
    if last_byte >= tile_data.len() {
        return None;
    }
    let mut pixels = vec![0u8; TILE_BYTES];
    for py in 0..64 {
        let src = tile_base + py * ROW_STRIDE;
        pixels[py * 64..(py + 1) * 64].copy_from_slice(&tile_data[src..src + 64]);
    }
    Some(pixels)
}

fn parse_gry_header(data: &[u8]) -> Result<GryHeader, String> {
    let read = |offset: usize| -> Result<u32, String> {
        let end = offset + 4;
        let bytes = data
            .get(offset..end)
            .ok_or_else(|| format!("GRY header read at byte {offset} is out of bounds"))?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    Ok(GryHeader {
        version: read(0)?,
        side_size: read(4)?,
        lid_size: read(8)?,
        aux_size: read(12)?,
        anim_size: read(16)?,
        palette_size: read(20)?,
        remap_size: read(24)?,
        remap_index_size: read(28)?,
        object_info_size: read(32)?,
        car_size: read(36)?,
        sprite_info_size: read(40)?,
        sprite_graphics_size: read(44)?,
        sprite_numbers_size: read(48)?,
    })
}

// ─── Cars and sprites (shared G24/GRY layout) ──────────────────────────────

/// Number of `eSpriteType` categories in the trailing `sprite_numbers` table.
pub const GTA1_SPRITE_TYPE_COUNT: usize = 21;

/// Names of the 21 sprite categories, in `sprite_numbers` order.
pub const GTA1_SPRITE_TYPE_NAMES: [&str; GTA1_SPRITE_TYPE_COUNT] = [
    "Arrow",
    "Digit",
    "Boat",
    "Box",
    "Bus",
    "Car",
    "Object",
    "Ped",
    "Speedo",
    "Tank",
    "Traffic light",
    "Train",
    "Train door",
    "Bike",
    "Tram",
    "Wrecked car",
    "Wrecked bus",
    "Explosion",
    "Tum car",
    "Tum truck",
    "Ferry",
];

/// `vtype` values from the car-info record → sprite category index.
/// 0 bus→Bus, 1/2 juggernaut→Car, 3 motorcycle→Bike, 4 car→Car, 8 train→Train,
/// 9 tram→Tram, 13 boat→Boat, 14 tank→Tank.
pub fn gta1_vtype_sprite_type(vtype: u8) -> Option<usize> {
    match vtype {
        0 => Some(4),     // Bus
        1 | 2 => Some(5), // Car (juggernaut halves)
        3 => Some(13),    // Bike
        4 => Some(5),     // Car
        8 => Some(11),    // Train
        9 => Some(14),    // Tram
        13 => Some(2),    // Boat
        14 => Some(9),    // Tank
        _ => None,
    }
}

/// Human-readable name for a car `vtype`.
pub fn gta1_vtype_name(vtype: u8) -> &'static str {
    match vtype {
        0 => "bus",
        1 => "juggernaut (front)",
        2 => "juggernaut (back)",
        3 => "motorcycle",
        4 => "standard car",
        8 => "train",
        9 => "tram",
        13 => "boat",
        14 => "tank",
        _ => "unknown",
    }
}

/// GTA1 vehicle model names by `model` id (from the engine's model enum).
pub fn gta1_model_name(model: u8) -> Option<&'static str> {
    Some(match model {
        0 => "Beast GTS",
        1 => "Bug",
        2 => "Counthash",
        3 => "Bike",
        4 => "Police",
        5 => "Ambulance",
        6 => "Repair van",
        7 => "Juggernaut",
        9 => "Coach",
        11 => "Train",
        12 => "Tram",
        13 => "Boat",
        14 => "Penetrator",
        17 => "Itali",
        18 => "Mundano",
        19 => "4x4",
        21 => "Stallion",
        22 => "Taxi",
        25 => "Impaler",
        26 => "Jugular",
        27 => "Pickup",
        28 => "Porka Turbo",
        29 => "Cossie",
        31 => "Bulldog",
        34 => "Challenger",
        35 => "Limousine",
        37 => "Tank",
        41 => "Superbike",
        42 => "Fire truck",
        43 => "Bus",
        44 => "Tanker",
        45 => "TV van",
        46 => "Transit van",
        47 => "Model car",
        50 => "Roadster",
        51 => "Love wagon",
        53 => "Beast GTS 2",
        54 => "Mundano 2",
        55 => "Mamba",
        58 => "Portsmouth",
        61 => "Speeder",
        62 => "Porka",
        63 => "Flamer",
        64 => "Vulture",
        65 => "Pickup 2",
        66 => "Itali GTO",
        70 => "Regal",
        71 => "Monster bug",
        72 => "Thunderhead",
        73 => "Panther",
        74 => "Penetrator 2",
        75 => "Le Bonham",
        76 => "Stinger",
        77 => "F19",
        78 => "Brigham",
        79 => "Stinger Z29",
        80 => "Classic",
        81 => "29 Special",
        82 => "Itali GTB",
        83 => "Hotrod",
        86 => "Limousine 2",
        87 => "Impaler 2",
        88 => "Helicopter",
        _ => return None,
    })
}

/// One `sprite_info` record (12 bytes + 6 per delta).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gta1SpriteInfo {
    pub width: u8,
    pub height: u8,
    pub size: u16,
    pub clut: u16,
    pub page_x: u8,
    pub page_y: u8,
    pub page: i16,
    pub delta_count: u8,
}

/// Fixed part of a `car_info` record is 174 bytes; each door adds 8.
pub const CAR_INFO_FIXED: usize = 174;

/// One door record: relative stand position, object type, delta number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gta1CarDoor {
    pub rpy: i16,
    pub rpx: i16,
    pub object: i16,
    pub delta: i16,
}

/// One parsed `car_info_struct` (CDS §3.1.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gta1CarInfo {
    pub width: i16,
    pub height: i16,
    pub depth: i16,
    pub spr_num: i16,
    pub weight: i16,
    pub max_speed: i16,
    pub min_speed: i16,
    pub acceleration: i16,
    pub braking: i16,
    pub grip: i16,
    pub handling: i16,
    pub vtype: u8,
    pub model: u8,
    pub turning: u8,
    pub damagable: u8,
    pub value: [u16; 4],
    pub cx: i8,
    pub cy: i8,
    pub doors: Vec<Gta1CarDoor>,
}

impl Gta1CarInfo {
    /// Absolute sprite index of this car's first frame, given the
    /// cumulative category bases from `sprite_numbers`.
    pub fn sprite_index(&self, bases: &[usize]) -> Option<usize> {
        let sprite_type = gta1_vtype_sprite_type(self.vtype)?;
        let base = *bases.get(sprite_type)?;
        let index = base as i32 + self.spr_num as i32;
        usize::try_from(index).ok()
    }

    /// Display label: model name (or id) plus vtype.
    pub fn label(&self) -> String {
        let model = match gta1_model_name(self.model) {
            Some(name) => format!("{name} ({})", self.model),
            None => format!("Model {}", self.model),
        };
        format!("{} [{}]", model, gta1_vtype_name(self.vtype))
    }
}

/// Parse the variable-length `sprite_info` records (12 + 6×delta_count bytes).
pub fn parse_sprite_infos(data: &[u8]) -> Result<Vec<Gta1SpriteInfo>, String> {
    let mut sprites = Vec::new();
    let mut offset = 0usize;
    while offset < data.len() {
        let record = data
            .get(offset..offset + 12)
            .ok_or_else(|| format!("GTA1 sprite_info truncated at byte {offset}"))?;
        let info = Gta1SpriteInfo {
            width: record[0],
            height: record[1],
            size: u16::from_le_bytes([record[4], record[5]]),
            clut: u16::from_le_bytes([record[6], record[7]]),
            page_x: record[8],
            page_y: record[9],
            page: i16::from_le_bytes([record[10], record[11]]),
            delta_count: record[2],
        };
        offset += 12 + 6 * info.delta_count as usize;
        sprites.push(info);
    }
    if offset != data.len() {
        return Err(format!(
            "GTA1 sprite_info records end at byte {offset}, but the section is {} bytes",
            data.len()
        ));
    }
    Ok(sprites)
}

/// Parse the variable-length `car_info` records (174 + 8×doors bytes).
pub fn parse_car_infos(data: &[u8]) -> Result<Vec<Gta1CarInfo>, String> {
    let read_i16 = |offset: usize| -> Result<i16, String> {
        let bytes = data
            .get(offset..offset + 2)
            .ok_or_else(|| format!("GTA1 car_info truncated at byte {offset}"))?;
        Ok(i16::from_le_bytes([bytes[0], bytes[1]]))
    };
    let read_u8 = |offset: usize| -> Result<u8, String> {
        data.get(offset)
            .copied()
            .ok_or_else(|| format!("GTA1 car_info truncated at byte {offset}"))
    };
    let read_u16 = |offset: usize| -> Result<u16, String> {
        Ok(u16::from_le_bytes([read_u8(offset)?, read_u8(offset + 1)?]))
    };
    let mut cars = Vec::new();
    let mut offset = 0usize;
    while offset < data.len() {
        let base = offset;
        let doors_offset = base + CAR_INFO_FIXED - 2; // doors count sits at 172
        let door_count = usize::try_from(read_i16(doors_offset)?)
            .map_err(|_| "GTA1 car_info door count is negative".to_string())?;
        if door_count > 8 {
            return Err(format!(
                "GTA1 car_info at byte {base} claims {door_count} doors"
            ));
        }
        let mut doors = Vec::with_capacity(door_count);
        for door in 0..door_count {
            let door_offset = doors_offset + 2 + door * 8;
            doors.push(Gta1CarDoor {
                rpy: read_i16(door_offset)?,
                rpx: read_i16(door_offset + 2)?,
                object: read_i16(door_offset + 4)?,
                delta: read_i16(door_offset + 6)?,
            });
        }
        cars.push(Gta1CarInfo {
            width: read_i16(base)?,
            height: read_i16(base + 2)?,
            depth: read_i16(base + 4)?,
            spr_num: read_i16(base + 6)?,
            weight: read_i16(base + 8)?,
            max_speed: read_i16(base + 10)?,
            min_speed: read_i16(base + 12)?,
            acceleration: read_i16(base + 14)?,
            braking: read_i16(base + 16)?,
            grip: read_i16(base + 18)?,
            handling: read_i16(base + 20)?,
            vtype: read_u8(base + 106)?,
            model: read_u8(base + 107)?,
            turning: read_u8(base + 108)?,
            damagable: read_u8(base + 109)?,
            value: [
                read_u16(base + 110)?,
                read_u16(base + 112)?,
                read_u16(base + 114)?,
                read_u16(base + 116)?,
            ],
            cx: read_u8(base + 118)? as i8,
            cy: read_u8(base + 119)? as i8,
            doors,
        });
        offset = base + CAR_INFO_FIXED + door_count * 8;
    }
    if offset != data.len() {
        return Err(format!(
            "GTA1 car_info records end at byte {offset}, but the section is {} bytes",
            data.len()
        ));
    }
    Ok(cars)
}

// ─── Unified entry point ───────────────────────────────────────────────────

/// Which GTA1 style variant a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gta1Kind {
    /// `.G24` — 24-bit paged CLUTs (version 336).
    G24,
    /// `.GRY` — 8-bit flat 6-bit palette + remaps (version 325).
    Gry,
}

impl Gta1Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::G24 => "G24 v336",
            Self::Gry => "GRY v325",
        }
    }
}

/// A parsed GTA1 style file (either G24 or GRY) with decoded tiles.
#[derive(Debug, Clone)]
pub struct Gta1Style {
    pub kind: Gta1Kind,
    pub g24: Option<G24Style>,
    pub gry: Option<GryStyle>,
    /// Decoded tiles: slots 0..=255 are side tiles, 256+ are lid tiles.
    pub tiles: Vec<StySprite>,
    /// Parsed `sprite_info` records (all sprites, in global index order).
    pub sprites: Vec<Gta1SpriteInfo>,
    /// Parsed `car_info` records.
    pub cars: Vec<Gta1CarInfo>,
    /// `sprite_numbers`: per-category counts (21 entries).
    pub sprite_numbers: Vec<u16>,
}

const SPRITE_PAGE: usize = 256 * 256;

impl Gta1Style {
    /// Cumulative per-category sprite bases (sum of preceding counts).
    pub fn sprite_type_bases(&self) -> Vec<usize> {
        let mut bases = Vec::with_capacity(self.sprite_numbers.len());
        let mut acc = 0usize;
        for count in &self.sprite_numbers {
            bases.push(acc);
            acc += *count as usize;
        }
        bases
    }

    /// The sprite category (index into `GTA1_SPRITE_TYPE_NAMES`) of a global
    /// sprite index, plus its base.
    pub fn sprite_type_of(&self, index: usize) -> Option<(usize, usize)> {
        let bases = self.sprite_type_bases();
        for (category, &base) in bases.iter().enumerate() {
            let count = self.sprite_numbers.get(category).copied().unwrap_or(0) as usize;
            if index >= base && index < base + count {
                return Some((category, base));
            }
        }
        None
    }

    /// Sprite ranges per category, for filtering: `(category, start, end)`.
    pub fn sprite_type_ranges(&self) -> Vec<(usize, usize, usize)> {
        let bases = self.sprite_type_bases();
        bases
            .iter()
            .enumerate()
            .map(|(category, &base)| {
                let count = self.sprite_numbers.get(category).copied().unwrap_or(0) as usize;
                (category, base, base + count)
            })
            .collect()
    }

    pub fn sprite_count(&self) -> usize {
        self.sprites.len()
    }

    pub fn sprite_info(&self, index: usize) -> Option<&Gta1SpriteInfo> {
        self.sprites.get(index)
    }

    pub fn car_count(&self) -> usize {
        self.cars.len()
    }

    pub fn car(&self, index: usize) -> Option<&Gta1CarInfo> {
        self.cars.get(index)
    }

    /// Absolute sprite index of a car's first frame.
    pub fn car_sprite_index(&self, car_index: usize) -> Option<usize> {
        self.cars
            .get(car_index)?
            .sprite_index(&self.sprite_type_bases())
    }

    /// Number of physical palettes: G24 paged CLUTs (64 per 64 KiB page),
    /// GRY the single flat 256-colour palette.
    pub fn palette_count(&self) -> usize {
        match (&self.g24, &self.gry) {
            (Some(g24), _) => g24.clut_data.len() / PALETTE_BYTES,
            (None, Some(_)) => 1,
            _ => 0,
        }
    }

    /// RGB colour of one palette entry. Index 0 is transparent in sprites.
    pub fn palette_colour(&self, palette: u16, index: u8) -> [u8; 3] {
        match (&self.g24, &self.gry) {
            (Some(g24), _) => clut_lookup(&g24.clut_data, palette, index).unwrap_or([0, 0, 0]),
            (None, Some(gry)) => {
                let entry = usize::from(index) * 3;
                match gry.palette.get(entry..entry + 3) {
                    Some(rgb) => [
                        scale_6bit_to_8bit(rgb[0]),
                        scale_6bit_to_8bit(rgb[1]),
                        scale_6bit_to_8bit(rgb[2]),
                    ],
                    None => [0, 0, 0],
                }
            }
            _ => [0, 0, 0],
        }
    }

    /// The 256 colours of a physical palette.
    pub fn palette_rgb(&self, palette: u16) -> Vec<[u8; 3]> {
        (0..=255u8)
            .map(|index| self.palette_colour(palette, index))
            .collect()
    }

    /// Physical palette numbers referenced by the palette-index table
    /// (G24). For GRY every sprite/tile uses the one flat palette.
    pub fn referenced_palettes(&self) -> Vec<u16> {
        match &self.g24 {
            Some(g24) => {
                let mut used = g24.palette_indices.clone();
                used.sort_unstable();
                used.dedup();
                used
            }
            None => vec![0],
        }
    }

    /// Number of 256-entry remap tables (GRY only; G24 remaps live in the CLUT section).
    pub fn remap_table_count(&self) -> usize {
        match &self.gry {
            Some(gry) => gry.remap_tables.len() / 256,
            None => 0,
        }
    }

    /// Decode one global sprite into RGBA pixels.
    ///
    /// Pixels are 8-bit indices into 256×256 pages of `sprite_graphics`;
    /// palette index 0 is transparent. G24 resolves the palette through
    /// `palette_indices` + paged CLUTs; GRY uses its flat 6-bit palette.
    pub fn decode_sprite(&self, index: usize) -> Option<StySprite> {
        let info = *self.sprite_info(index)?;
        let graphics = match (&self.g24, &self.gry) {
            (Some(g24), _) => &g24.sprite_graphics,
            (None, Some(gry)) => &gry.sprite_graphics,
            _ => return None,
        };
        let (width, height) = (info.width as usize, info.height as usize);
        if width == 0 || height == 0 {
            return Some(StySprite::blank(info.width as u16, info.height as u16));
        }
        let page = usize::try_from(info.page).ok()?;
        let mut pixels = vec![0u8; width * height * 4];
        for y in 0..height {
            for x in 0..width {
                let src = page * SPRITE_PAGE
                    + (info.page_y as usize + y) * 256
                    + info.page_x as usize
                    + x;
                let Some(&pixel) = graphics.get(src) else {
                    continue;
                };
                let dst = (y * width + x) * 4;
                if pixel == 0 {
                    continue; // transparent
                }
                let rgb: [u8; 3] = match (&self.g24, &self.gry) {
                    (Some(g24), _) => {
                        let palette = g24.sprite_palette(info.clut);
                        clut_lookup(&g24.clut_data, palette, pixel).unwrap_or([0, 0, 0])
                    }
                    (None, Some(gry)) => {
                        let entry = pixel as usize * 3;
                        let rgb = gry.palette.get(entry..entry + 3)?;
                        [
                            scale_6bit_to_8bit(rgb[0]),
                            scale_6bit_to_8bit(rgb[1]),
                            scale_6bit_to_8bit(rgb[2]),
                        ]
                    }
                    _ => return None,
                };
                pixels[dst] = rgb[0];
                pixels[dst + 1] = rgb[1];
                pixels[dst + 2] = rgb[2];
                pixels[dst + 3] = 255;
            }
        }
        Some(StySprite {
            width: info.width as u16,
            height: info.height as u16,
            pixels,
        })
    }
}

impl Gta1Style {
    /// Side tile count (file tiles 1..=side_tiles map to slots 1..=255).
    pub fn side_tile_count(&self) -> usize {
        match (&self.g24, &self.gry) {
            (Some(g24), _) => g24.header.side_tiles(),
            (None, Some(gry)) => gry.header.side_tiles(),
            _ => 0,
        }
    }

    /// Lid tile count (file tiles side+N map to slots 256+N).
    pub fn lid_tile_count(&self) -> usize {
        match (&self.g24, &self.gry) {
            (Some(g24), _) => g24.header.lid_tiles(),
            (None, Some(gry)) => gry.header.lid_tiles(),
            _ => 0,
        }
    }

    /// Aux (map-object) tile count.
    pub fn aux_tile_count(&self) -> usize {
        match (&self.g24, &self.gry) {
            (Some(g24), _) => g24.header.aux_tiles(),
            (None, Some(gry)) => (gry.header.aux_size as usize) / TILE_BYTES,
            _ => 0,
        }
    }

    /// Total decoded atlas slots.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// Decode one atlas slot (0..=255 side, 256+ lid). Slot 0 is transparent.
    pub fn tile(&self, index: usize) -> Option<&StySprite> {
        self.tiles.get(index)
    }
}

/// Parse and decode a GTA1 style file (G24 or GRY).
pub fn parse_style(data: &[u8]) -> Result<Gta1Style, String> {
    if is_g24(data) {
        let g24 = parse(data)?;
        let tiles = decode_tiles(&g24)?;
        let sprites = parse_sprite_infos(&g24.sprite_info_data)?;
        let cars = parse_car_infos(&g24.car_data)?;
        let sprite_numbers = g24.sprite_numbers.clone();
        Ok(Gta1Style {
            kind: Gta1Kind::G24,
            g24: Some(g24),
            gry: None,
            tiles,
            sprites,
            cars,
            sprite_numbers,
        })
    } else if is_gry(data) {
        let gry = parse_gry(data)?;
        let tiles = decode_gry_tiles(&gry)?;
        let sprites = parse_sprite_infos(&gry.sprite_info_data)?;
        let cars = parse_car_infos(&gry.car_data)?;
        let sprite_numbers = gry.sprite_numbers.clone();
        Ok(Gta1Style {
            kind: Gta1Kind::Gry,
            g24: None,
            gry: Some(gry),
            tiles,
            sprites,
            cars,
            sprite_numbers,
        })
    } else {
        Err("Not a GTA1 G24/GRY style file".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sprite_info_variable_records() {
        // Two records: one without deltas (12 bytes), one with 2 deltas (24 bytes).
        let mut data = vec![0u8; 12 + 24];
        data[0] = 10;
        data[1] = 20;
        data[2] = 0; // delta count
        data[4..6].copy_from_slice(&200u16.to_le_bytes());
        data[6..8].copy_from_slice(&3u16.to_le_bytes());
        data[10..12].copy_from_slice(&7i16.to_le_bytes());
        data[12] = 5;
        data[13] = 6;
        data[14] = 2; // delta count
        let sprites = parse_sprite_infos(&data).unwrap();
        assert_eq!(sprites.len(), 2);
        assert_eq!(
            (sprites[0].width, sprites[0].height, sprites[0].page),
            (10, 20, 7)
        );
        assert_eq!(sprites[1].delta_count, 2);
    }

    #[test]
    fn parses_car_info_variable_records() {
        // One car with 2 doors: 174 + 16 bytes.
        let mut data = vec![0u8; 174 + 16];
        data[0..2].copy_from_slice(&32i16.to_le_bytes());
        data[2..4].copy_from_slice(&64i16.to_le_bytes());
        data[6..8].copy_from_slice(&4i16.to_le_bytes()); // spr_num
        data[106] = 4; // vtype car
        data[107] = 50; // model Roadster
        data[110..112].copy_from_slice(&7u16.to_le_bytes());
        data[172..174].copy_from_slice(&2i16.to_le_bytes()); // 2 doors
        let cars = parse_car_infos(&data).unwrap();
        assert_eq!(cars.len(), 1);
        assert_eq!(cars[0].spr_num, 4);
        assert_eq!(cars[0].vtype, 4);
        assert_eq!(cars[0].model, 50);
        assert_eq!(cars[0].value[0], 7);
        assert_eq!(cars[0].doors.len(), 2);
        // sprite index: vtype 4 -> Car category (index 5); base 0 here.
        assert_eq!(cars[0].sprite_index(&[0; 21]), Some(4));
    }

    #[test]
    fn rejects_truncated_car_info() {
        let data = vec![0u8; 100];
        assert!(parse_car_infos(&data).is_err());
    }

    #[test]
    fn real_style002_g24_parses_cars_and_sprites() {
        let path = "/Users/jimleseman/Opencode/GTA1/Game/gtadata/style002.g24";
        let Ok(data) = std::fs::read(path) else {
            eprintln!("skipping: {path} not present");
            return;
        };
        let style = parse_style(&data).unwrap();
        assert_eq!(style.kind, Gta1Kind::G24);
        assert_eq!(style.car_count(), 40);
        assert_eq!(style.sprite_count(), 1037);
        // Car 0: model 54, vtype 4, spr_num 4 -> Car base 57 + 4 = 61.
        assert_eq!(style.car(0).unwrap().model, 54);
        assert_eq!(style.car_sprite_index(0), Some(61));
        let sprite = style.decode_sprite(61).unwrap();
        assert_eq!((sprite.width, sprite.height), (58, 62));
        assert!(sprite.has_visible_pixels());
        // Tank (car 28, vtype 14) -> Tank base 942.
        assert_eq!(style.car_sprite_index(28), Some(942));
        assert!(style.decode_sprite(942).unwrap().has_visible_pixels());
        // Palettes: 24 CLUT pages of 64 = 1536 physical palettes, some referenced.
        assert_eq!(style.palette_count(), 1536);
        assert!(!style.referenced_palettes().is_empty());
        // Sprite 61 uses CLUT 18 -> palette_indices[1564 + 18] = 1204.
        let g24 = style.g24.as_ref().unwrap();
        assert_eq!(g24.sprite_palette(18), 1204);
        let car_colours = style.palette_rgb(1204);
        assert_eq!(car_colours.len(), 256);
        assert!(car_colours.iter().any(|c| *c != [0, 0, 0]));
    }

    /// Build a minimal synthetic G24 with 4 side tiles + 2 lid tiles.
    fn synthetic_g24() -> Vec<u8> {
        let side_tiles = 4usize;
        let lid_tiles = 2usize;
        let aux_tiles = 0usize;
        let side_size = (side_tiles * TILE_BYTES) as u32;
        let lid_size = (lid_tiles * TILE_BYTES) as u32;

        // Total tile blocks: 4 + 2 = 6, padded to 8 (next multiple of 4).
        let total_blocks = side_tiles + lid_tiles + aux_tiles;
        let extra = (4 - (total_blocks % 4)) % 4;
        let tile_data_size = (total_blocks + extra) * TILE_BYTES;

        // CLUT: one page (65536 bytes) is enough for the test.
        let clut_size = CLUT_PAGE_SIZE as u32;
        // Palette indices: 4 per file tile, enough for 8 tiles = 32 u16s.
        let total_tiles = total_blocks + extra;
        let palette_index_size = (total_tiles * 4 * 2) as u32;

        let anim_size = 0u32;
        let object_info_size = 0u32;
        let car_size = 0u32;
        let sprite_info_size = 0u32;
        let sprite_graphics_size = 0u32;
        let sprite_numbers_size = 0u32;

        let mut data = Vec::new();
        // Header
        let header_fields = [
            VERSION,
            side_size,
            lid_size,
            0, // aux
            anim_size,
            clut_size,
            0,
            0,
            0,
            0,
            palette_index_size,
            object_info_size,
            car_size,
            sprite_info_size,
            sprite_graphics_size,
            sprite_numbers_size,
        ];
        for field in header_fields {
            data.extend_from_slice(&field.to_le_bytes());
        }

        // Tile data: fill with pixel value 1 for tile 1, 2 for tile 2, etc.
        // Paged layout: 4 tiles per row.
        let mut tile_data = vec![0u8; tile_data_size];
        for tile in 0..total_blocks + extra {
            let block_x = tile % 4;
            let block_y = tile / 4;
            let base = block_y * BLOCK_ROW_BYTES + block_x * 64;
            let value = (tile % 255 + 1) as u8;
            for py in 0..64 {
                for px in 0..64 {
                    tile_data[base + py * ROW_STRIDE + px] = value;
                }
            }
        }
        data.extend_from_slice(&tile_data);

        // CLUT: one 64 KiB page. CLUT index 0 → slot 0, pixel 1 → offset 256.
        // Put a recognizable BGR color there: B=10, G=20, R=30.
        let mut clut = vec![0u8; CLUT_PAGE_SIZE];
        // pixel 1, clut slot 0: offset = 0*65536 + 0*4 + 1*256 = 256
        clut[256] = 10; // B
        clut[257] = 20; // G
        clut[258] = 30; // R
                        // pixel 2, clut slot 0: offset = 512
        clut[512] = 40;
        clut[513] = 50;
        clut[514] = 60;
        data.extend_from_slice(&clut);

        // Palette indices: all point to CLUT index 0.
        for _ in 0..total_tiles * 4 {
            data.extend_from_slice(&0u16.to_le_bytes());
        }

        // Remaining sections are empty.
        data
    }

    #[test]
    fn synthetic_g24_parses_and_decodes() {
        let data = synthetic_g24();
        assert!(is_g24(&data));
        let style = parse(&data).unwrap();
        assert_eq!(style.header.version, VERSION);
        assert_eq!(style.header.side_tiles(), 4);
        assert_eq!(style.header.lid_tiles(), 2);

        let tiles = decode_tiles(&style).unwrap();
        // Slots 0..=258 (256 side slots + 2 lid slots + slot 0).
        assert_eq!(tiles.len(), 259);
        assert_eq!(tiles[0].width, 64);
        assert_eq!(tiles[257].height, 64);

        // Tile 1 (file tile 1) is filled with pixel value 2 (tile index 1 % 255 + 1 = 2).
        // CLUT lookup for pixel 2 → (R=60, G=50, B=40).
        let px = &tiles[1].pixels;
        assert_eq!(&px[0..4], &[60, 50, 40, 255]);

        // Lid tile at slot 256+1=257 uses file tile side_tiles+1 = 5.
        // Tile 5 is filled with pixel value 6; CLUT entry is zero → opaque black.
        let lid_px = &tiles[257].pixels;
        assert_eq!(&lid_px[0..4], &[0, 0, 0, 255]);
        // Lid tile at slot 258 uses file tile 6, pixel value 7 → also opaque black.
        let lid_px2 = &tiles[258].pixels;
        assert_eq!(&lid_px2[0..4], &[0, 0, 0, 255]);
        // Slot 0 stays fully transparent (pixel 0 → alpha 0).
        assert_eq!(&tiles[0].pixels[0..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn clut_lookup_reads_bgr_and_pages() {
        let mut clut = vec![0u8; CLUT_PAGE_SIZE * 2];
        // CLUT index 65 → page 1, slot 1. pixel 10 → offset = 65536 + 4 + 2560 = 68100
        let offset = CLUT_PAGE_SIZE + 4 + 10 * 256;
        clut[offset] = 100; // B
        clut[offset + 1] = 150; // G
        clut[offset + 2] = 200; // R
        let result = clut_lookup(&clut, 65, 10).unwrap();
        assert_eq!(result, [200, 150, 100]); // RGB
    }

    #[test]
    fn rejects_bad_version() {
        let mut data = synthetic_g24();
        data[0..4].copy_from_slice(&999_u32.to_le_bytes());
        assert!(!is_g24(&data));
        let err = parse(&data).unwrap_err();
        assert!(err.contains("version"));
    }

    #[test]
    fn rejects_truncated_header() {
        let data = vec![0u8; 10];
        assert!(parse(&data).is_err());
    }

    #[test]
    fn local_g24_styles_parse_when_test_data_is_set() {
        let Some(root) = crate::env_var("GTA_STYLE_VIEWER_GTA1_DATA", "STY_VIEWER_GTA1_DATA")
        else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        for name in ["style001.g24", "style002.g24", "style003.g24"] {
            let path = root.join(name);
            if !path.exists() {
                continue;
            }
            let data = std::fs::read(&path).unwrap();
            assert!(is_g24(&data), "{name} was not detected as G24");
            let style = parse(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(style.header.version, VERSION);
            let side = style.header.side_tiles();
            let lid = style.header.lid_tiles();
            assert!(side > 0 && side <= 256, "{name}: side tiles {side}");
            assert!(lid > 0 && lid <= 256, "{name}: lid tiles {lid}");

            let tiles = decode_tiles(&style).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(tiles.len() <= MAX_TILE_SLOTS);
            // At least some tiles should have non-transparent pixels.
            let non_empty = tiles
                .iter()
                .filter(|t| t.pixels.iter().any(|&p| p != 0))
                .count();
            assert!(non_empty > 0, "{name}: no decoded tiles have pixels");
        }
    }

    /// Build a minimal synthetic GRY with 4 side tiles + 2 lid tiles.
    fn synthetic_gry() -> Vec<u8> {
        let side_tiles = 4usize;
        let lid_tiles = 2usize;
        let aux_tiles = 0usize;
        let side_size = (side_tiles * TILE_BYTES) as u32;
        let lid_size = (lid_tiles * TILE_BYTES) as u32;
        let aux_size = (aux_tiles * TILE_BYTES) as u32;

        let total_blocks = side_tiles + lid_tiles + aux_tiles;
        let extra = (4 - (total_blocks % 4)) % 4;
        let tile_data_size = (total_blocks + extra) * TILE_BYTES;

        let anim_size = 0u32;
        let palette_size = 768u32; // 256 colours × 3 bytes RGB
        let remap_size = 65536u32; // 256 tables × 256 bytes
        let remap_index_size = 1024u32; // 256 tiles × 4 remaps
        let object_info_size = 0u32;
        let car_size = 0u32;
        let sprite_info_size = 0u32;
        let sprite_graphics_size = 0u32;
        let sprite_numbers_size = 0u32;

        let mut data = Vec::new();
        let header_fields = [
            GRY_VERSION,
            side_size,
            lid_size,
            aux_size,
            anim_size,
            palette_size,
            remap_size,
            remap_index_size,
            object_info_size,
            car_size,
            sprite_info_size,
            sprite_graphics_size,
            sprite_numbers_size,
        ];
        // GRY header is 13 fields = 52 bytes.
        for field in &header_fields {
            data.extend_from_slice(&field.to_le_bytes());
        }

        // Tile data: same paged layout as G24.
        let mut tile_data = vec![0u8; tile_data_size];
        for tile in 0..total_blocks + extra {
            let block_x = tile % 4;
            let block_y = tile / 4;
            let base = block_y * BLOCK_ROW_BYTES + block_x * 64;
            let value = (tile % 255 + 1) as u8;
            for py in 0..64 {
                for px in 0..64 {
                    tile_data[base + py * ROW_STRIDE + px] = value;
                }
            }
        }
        data.extend_from_slice(&tile_data);

        // Palette: 768 bytes of 6-bit VGA DAC values (0–63 per channel).
        // Colour 1 = (R=30, G=20, B=10), colour 2 = (R=60, G=50, B=40).
        let mut palette = vec![0u8; 768];
        palette[3] = 30; // R for colour 1
        palette[4] = 20; // G
        palette[5] = 10; // B
        palette[6] = 60; // R for colour 2
        palette[7] = 50; // G
        palette[8] = 40; // B
        data.extend_from_slice(&palette);

        // Remap tables: identity for table 0.
        let mut remaps = vec![0u8; 65536];
        for (i, byte) in remaps.iter_mut().enumerate().take(256) {
            *byte = i as u8;
        }
        data.extend_from_slice(&remaps);

        // Remap index: all zeros (remap table 0 = identity).
        data.extend_from_slice(&[0u8; 1024]);

        data
    }

    #[test]
    fn synthetic_gry_parses_and_decodes() {
        let data = synthetic_gry();
        assert!(is_gry(&data));
        let style = parse_gry(&data).unwrap();
        assert_eq!(style.header.version, GRY_VERSION);
        assert_eq!(style.header.side_tiles(), 4);
        assert_eq!(style.header.lid_tiles(), 2);

        let tiles = decode_gry_tiles(&style).unwrap();
        assert_eq!(tiles.len(), 259);
        // Tile 1 (file tile 1) is filled with pixel value 2 → palette colour 2
        // = 6-bit (60, 50, 40) → 8-bit via bit replication:
        //   60→(240|3)=243, 50→(200|3)=203, 40→(160|2)=162.
        assert_eq!(&tiles[1].pixels[0..4], &[243, 203, 162, 255]);
        // Slot 0 stays transparent.
        assert_eq!(&tiles[0].pixels[0..4], &[0, 0, 0, 0]);
        // Lid slot 257 (file tile 5, pixel value 6) → palette colour 6 is zero → opaque black.
        assert_eq!(&tiles[257].pixels[0..4], &[0, 0, 0, 255]);
    }

    #[test]
    fn gry_palette_is_scaled_from_6bit_to_8bit() {
        // 63 (max 6-bit) must map to exactly 255.
        assert_eq!(scale_6bit_to_8bit(63), 255);
        assert_eq!(scale_6bit_to_8bit(0), 0);
        assert_eq!(scale_6bit_to_8bit(32), 130); // (128 | 2)
    }

    #[test]
    fn gry_rejects_bad_version() {
        let mut data = synthetic_gry();
        data[0..4].copy_from_slice(&999_u32.to_le_bytes());
        assert!(!is_gry(&data));
        let err = parse_gry(&data).unwrap_err();
        assert!(err.contains("version"));
    }

    #[test]
    fn local_gry_styles_parse_when_test_data_is_set() {
        let Some(root) = crate::env_var("GTA_STYLE_VIEWER_GTA1_DATA", "STY_VIEWER_GTA1_DATA")
        else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        for name in ["style001.gry", "style002.gry", "style003.gry"] {
            let path = root.join(name);
            if !path.exists() {
                continue;
            }
            let data = std::fs::read(&path).unwrap();
            assert!(is_gry(&data), "{name} was not detected as GRY");
            let style = parse_gry(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(style.header.version, GRY_VERSION);
            let side = style.header.side_tiles();
            let lid = style.header.lid_tiles();
            assert!(side > 0 && side <= 256, "{name}: side tiles {side}");
            assert!(lid > 0 && lid <= 256, "{name}: lid tiles {lid}");

            let tiles = decode_gry_tiles(&style).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(tiles.len() <= MAX_TILE_SLOTS);
            let non_empty = tiles
                .iter()
                .filter(|t| t.pixels.iter().any(|&p| p != 0))
                .count();
            assert!(non_empty > 0, "{name}: no decoded tiles have pixels");
        }
    }
}
