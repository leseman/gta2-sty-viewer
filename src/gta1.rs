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

    Ok(G24Style {
        header,
        offsets,
        tile_data,
        clut_data,
        palette_indices,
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

    Ok(GryStyle {
        header,
        tile_data,
        palette,
        remap_tables,
        remap_index,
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
        Ok(Gta1Style {
            kind: Gta1Kind::G24,
            g24: Some(g24),
            gry: None,
            tiles,
        })
    } else if is_gry(data) {
        let gry = parse_gry(data)?;
        let tiles = decode_gry_tiles(&gry)?;
        Ok(Gta1Style {
            kind: Gta1Kind::Gry,
            g24: None,
            gry: Some(gry),
            tiles,
        })
    } else {
        Err("Not a GTA1 G24/GRY style file".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
