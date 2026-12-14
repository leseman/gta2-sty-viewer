//! GTA1 `.FON` bitmap-font / image-set parser.
//!
//! The format (reverse-engineered from Carnage3D's `src/Font.cpp` and
//! verified byte-exact against all 67 retail `.fon` files) is a simple
//! indexed-bitmap container with an embedded palette:
//!
//! ```text
//! u8   num_chars          — number of entries
//! u8   entry_height       — fixed height of every entry in pixels
//! per entry (num_chars times):
//!   u8   width            — entry width in pixels
//!   u8[] pixels           — width × entry_height palette indices, row-major
//! u8[768] palette         — 256 × RGB, full 8-bit per channel
//! ```
//!
//! Glyph 0 maps to `'!'` (0x21), so `index = char - 0x21`. Palette index 0
//! is transparent when rendering. Most `.fon` files are text fonts
//! (`street1`, `pager1`, `big1`, ...); the `cut*` / `f_city*` files reuse the
//! same container for cutscene frames and frontend icons (few large
//! fixed-size entries).

use crate::sty::StySprite;

/// Number of palette entries (256 × 3 bytes RGB).
pub const PALETTE_SIZE: usize = 768;

/// One entry (glyph or image) of a `.FON` file.
#[derive(Debug, Clone)]
pub struct FonEntry {
    pub width: u8,
    /// Palette indices, row-major, `width * height` bytes.
    pub pixels: Vec<u8>,
}

/// A parsed `.FON` file.
#[derive(Debug, Clone)]
pub struct FonFile {
    pub entry_count: u8,
    pub entry_height: u8,
    pub entries: Vec<FonEntry>,
    /// 256 × RGB palette, full 8-bit per channel.
    pub palette: [u8; PALETTE_SIZE],
}

impl FonFile {
    /// Whether this file looks like an image set rather than a text font
    /// (few large fixed-size entries, e.g. `cut00.fon`, `f_city1.fon`).
    pub fn is_image_set(&self) -> bool {
        self.entry_count <= 16
            && self.entry_height >= 32
            && self
                .entries
                .iter()
                .all(|e| e.width == self.entries[0].width)
    }

    /// Decode entry `index` into an RGBA sprite using the embedded palette.
    /// Palette index 0 becomes transparent.
    pub fn decode_entry(&self, index: usize) -> Option<StySprite> {
        let entry = self.entries.get(index)?;
        let width = usize::from(entry.width);
        let height = usize::from(self.entry_height);
        let mut pixels = vec![0u8; width * height * 4];
        for (i, &index_byte) in entry.pixels.iter().enumerate() {
            let dst = i * 4;
            if index_byte == 0 {
                continue; // transparent
            }
            let pal = usize::from(index_byte) * 3;
            if let Some(rgb) = self.palette.get(pal..pal + 3) {
                pixels[dst] = rgb[0];
                pixels[dst + 1] = rgb[1];
                pixels[dst + 2] = rgb[2];
                pixels[dst + 3] = 255;
            }
        }
        Some(StySprite {
            width: entry.width as u16,
            height: self.entry_height as u16,
            pixels,
        })
    }

    /// Base character code of glyph 0 (`'!'`).
    pub const BASE_CHAR: u8 = b'!';

    /// Map an ASCII byte to a glyph index, or `None` if out of range.
    pub fn glyph_index(byte: u8) -> Option<usize> {
        if byte < Self::BASE_CHAR {
            return None;
        }
        let index = usize::from(byte - Self::BASE_CHAR);
        Some(index)
    }
}

/// Whether `data` parses as a complete, well-formed `.FON` file.
pub fn is_fon(data: &[u8]) -> bool {
    parse(data).is_ok()
}

/// Parse a `.FON` file, validating that the computed size matches exactly.
pub fn parse(data: &[u8]) -> Result<FonFile, String> {
    if data.len() < 2 + PALETTE_SIZE {
        return Err(format!(
            "FON file too small: needs at least {} bytes, has {}",
            2 + PALETTE_SIZE,
            data.len()
        ));
    }
    let entry_count = data[0];
    let entry_height = data[1];
    if entry_count == 0 {
        return Err("FON file has zero entries".to_string());
    }
    if entry_height == 0 {
        return Err("FON entry height is zero".to_string());
    }

    let mut offset = 2usize;
    let mut entries = Vec::with_capacity(usize::from(entry_count));
    for _ in 0..entry_count {
        let width = *data
            .get(offset)
            .ok_or_else(|| "FON entry width is out of bounds".to_string())?;
        offset += 1;
        if width == 0 {
            return Err("FON entry width is zero".to_string());
        }
        let size = usize::from(width) * usize::from(entry_height);
        let end = offset
            .checked_add(size)
            .ok_or_else(|| "FON entry size overflows".to_string())?;
        let pixels = data
            .get(offset..end)
            .ok_or_else(|| "FON entry pixels are out of bounds".to_string())?
            .to_vec();
        offset = end;
        entries.push(FonEntry { width, pixels });
    }

    let palette_end = offset
        .checked_add(PALETTE_SIZE)
        .ok_or_else(|| "FON palette offset overflows".to_string())?;
    if palette_end != data.len() {
        return Err(format!(
            "FON sections end at byte {palette_end}, but the file is {} bytes",
            data.len()
        ));
    }
    let mut palette = [0u8; PALETTE_SIZE];
    palette.copy_from_slice(&data[offset..palette_end]);

    Ok(FonFile {
        entry_count,
        entry_height,
        entries,
        palette,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal synthetic FON: 3 entries of height 4.
    fn synthetic_fon() -> Vec<u8> {
        let height = 4u8;
        let widths = [2u8, 3, 1];
        let mut data = vec![widths.len() as u8, height];
        for (i, w) in widths.iter().enumerate() {
            data.push(*w);
            let size = usize::from(*w) * usize::from(height);
            data.extend(std::iter::repeat_n((i + 1) as u8, size));
        }
        // Palette: colour 1 = (10, 20, 30), colour 2 = (40, 50, 60), rest zero.
        let mut palette = [0u8; PALETTE_SIZE];
        palette[3] = 10;
        palette[4] = 20;
        palette[5] = 30;
        palette[6] = 40;
        palette[7] = 50;
        palette[8] = 60;
        data.extend_from_slice(&palette);
        data
    }

    #[test]
    fn synthetic_fon_parses_and_decodes() {
        let data = synthetic_fon();
        assert!(is_fon(&data));
        let fon = parse(&data).unwrap();
        assert_eq!(fon.entry_count, 3);
        assert_eq!(fon.entry_height, 4);
        assert_eq!(fon.entries[0].width, 2);
        assert_eq!(fon.entries[1].width, 3);
        assert!(!fon.is_image_set());

        // Entry 1 is filled with palette index 2 → (40, 50, 60).
        let sprite = fon.decode_entry(1).unwrap();
        assert_eq!(sprite.width, 3);
        assert_eq!(sprite.height, 4);
        assert_eq!(&sprite.pixels[0..4], &[40, 50, 60, 255]);
    }

    #[test]
    fn fon_rejects_truncated_file() {
        let data = synthetic_fon();
        let truncated = &data[..data.len() - 10];
        assert!(!is_fon(truncated));
        let err = parse(truncated).unwrap_err();
        assert!(err.contains("bytes"));
    }

    #[test]
    fn fon_rejects_zero_entries() {
        let mut data = synthetic_fon();
        data[0] = 0;
        assert!(!is_fon(&data));
    }

    #[test]
    fn glyph_index_maps_from_bang() {
        assert_eq!(FonFile::glyph_index(b'!'), Some(0));
        assert_eq!(FonFile::glyph_index(b'A'), Some(32));
        assert_eq!(FonFile::glyph_index(b' '), None);
    }

    #[test]
    fn local_fon_files_parse_when_test_data_is_set() {
        let Some(root) = crate::env_var("GTA_STYLE_VIEWER_GTA1_DATA", "STY_VIEWER_GTA1_DATA")
        else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        let mut count = 0;
        for entry in std::fs::read_dir(&root).unwrap().flatten() {
            let path = entry.path();
            if path.extension().map(|e| e.eq_ignore_ascii_case("fon")) != Some(true) {
                continue;
            }
            let data = std::fs::read(&path).unwrap();
            assert!(is_fon(&data), "{} was not detected as FON", path.display());
            let fon = parse(&data).unwrap();
            assert!(fon.entry_count > 0);
            assert!(fon.entry_height > 0);
            let non_empty = (0..fon.entries.len())
                .filter(|&i| fon.decode_entry(i).is_some_and(|s| s.has_visible_pixels()))
                .count();
            assert!(non_empty > 0, "{}: no decoded entries", path.display());
            count += 1;
        }
        assert!(count > 0, "no .fon files found in {}", root.display());
    }
}
