//! A small, standalone viewer for GTA2 STY style files.
//!
//! The viewer loads a file chosen by the user, shows the section inventory,
//! browses tiles, fonts, sprites and palettes, and renders text with the
//! original bitmap fonts. It never contains or downloads game data.

mod fon;
mod gta1;
mod sty;

use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Vec2,
};
use fon::FonFile;
use gta1::Gta1Style;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use sty::{
    car_delta_use, car_deltas_conflict, car_model_name, car_rating_name, car_turret,
    char_for_glyph, spec_material_name, PaletteData, SpritePalette, StyCarDoor, StyCarInfo,
    StyCarTurret, StyFile, StyKind, StyObjectInfo, StySprite, CAR_INFO_FLAGS, CAR_INFO_FLAGS_2,
    SPEC_FIRST_GROUP, SPEC_GROUP_COUNT, SPRITE_CATEGORY_LABELS,
};

const GLYPH_CELL: f32 = 84.0;
const CHECKER_LIGHT: Color32 = Color32::from_rgb(67, 67, 67);
const CHECKER_DARK: Color32 = Color32::from_rgb(48, 48, 48);

fn main() -> eframe::Result {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("icon.png"))
        .expect("The built-in application icon should be a valid PNG");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 820.0])
            .with_min_inner_size([760.0, 520.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "GTA Style Viewer",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(initial_path)))),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Fonts,
    Sprites,
    Vehicles,
    Tiles,
    Palettes,
    Text,
    Overview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteMode {
    Virtual,
    Physical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextAlignment {
    Left,
    Centre,
    Right,
}

/// Which vehicles the vehicle list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VehicleFilter {
    All,
    Recycled,
    NotRecycled,
}

impl VehicleFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Recycled => "Recycled",
            Self::NotRecycled => "Not recycled",
        }
    }

    fn matches(self, recycled: bool) -> bool {
        match self {
            Self::All => true,
            Self::Recycled => recycled,
            Self::NotRecycled => !recycled,
        }
    }
}

impl TextAlignment {
    fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Centre => "Centre",
            Self::Right => "Right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Png,
    Bmp,
}

impl ExportFormat {
    fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Bmp => "BMP",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Bmp => "bmp",
        }
    }

    fn image_format(self) -> image::ImageFormat {
        match self {
            Self::Png => image::ImageFormat::Png,
            Self::Bmp => image::ImageFormat::Bmp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SheetBackground {
    Transparent,
    White,
    Black,
    Magenta,
}

impl SheetBackground {
    fn label(self) -> &'static str {
        match self {
            Self::Transparent => "Transparent",
            Self::White => "White",
            Self::Black => "Black",
            Self::Magenta => "Magenta",
        }
    }

    fn colour(self) -> Option<Color32> {
        match self {
            Self::Transparent => None,
            Self::White => Some(Color32::WHITE),
            Self::Black => Some(Color32::BLACK),
            Self::Magenta => Some(Color32::from_rgb(255, 0, 255)),
        }
    }
}

enum TextPiece {
    Glyph {
        font: usize,
        glyph: usize,
        size: Vec2,
    },
    Space {
        width: f32,
    },
    Fallback {
        text: String,
        font_id: egui::FontId,
        size: Vec2,
    },
}

struct TextLine {
    pieces: Vec<TextPiece>,
    width: f32,
    height: f32,
}

struct TextLayoutOptions {
    scale: f32,
    uppercase: bool,
    space_advance: f32,
    line_spacing: f32,
    fallback_size: f32,
}

struct VehicleMetadata {
    info: StyCarInfo,
    sprite_index: Option<usize>,
    recycled: bool,
    available_remaps: Vec<u8>,
    sprite_palette: SpritePalette,
    virtual_palette: Option<u16>,
    palette_category: Option<(&'static str, u16)>,
    physical_palette: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ViewState {
    tab: Tab,
    selected_font: usize,
    selected_glyph: usize,
    font_remap: Option<u8>,
    selected_sprite: usize,
    sprite_category_filter: Option<usize>,
    selected_vehicle: usize,
    vehicle_deltas: Vec<usize>,
    vehicle_filter: VehicleFilter,
    selected_tile: usize,
    tile_group_filter: Option<u8>,
    palette_mode: PaletteMode,
    selected_virtual_palette: u16,
    selected_physical_palette: u16,
    selected_palette_item: Option<u8>,
}

struct App {
    path_field: String,
    loaded_path: Option<PathBuf>,
    file_size: usize,
    sty: Option<StyFile>,
    gta1: Option<Gta1Style>,
    fon: Option<FonFile>,
    palettes: Option<PaletteData>,
    error: Option<String>,
    notice: Option<String>,
    tab: Tab,
    selected_font: usize,
    selected_glyph: usize,
    font_remap: Option<u8>,
    zoom: f32,
    hide_empty: bool,
    glyph_textures: HashMap<(usize, usize, Option<u8>), TextureHandle>,
    glyph_visibility: HashMap<(usize, usize), bool>,
    fon_textures: HashMap<usize, TextureHandle>,
    selected_sprite: usize,
    sprite_zoom: f32,
    sprite_category_filter: Option<usize>,
    sprite_textures: HashMap<(usize, SpritePalette), TextureHandle>,
    vehicle_delta_textures: HashMap<(usize, SpritePalette, Vec<usize>, bool), TextureHandle>,
    sprite_palette: SpritePalette,
    car_infos: Vec<StyCarInfo>,
    object_infos: Vec<StyObjectInfo>,
    selected_vehicle: usize,
    vehicle_zoom: f32,
    vehicle_deltas: Vec<usize>,
    vehicle_filter: VehicleFilter,
    vehicle_delta_overlay: bool,
    vehicle_export_deltas_only: bool,
    vehicle_show_turret: bool,
    vehicle_show_hitbox: bool,
    selected_tile: usize,
    tile_zoom: f32,
    tile_textures: HashMap<usize, TextureHandle>,
    tile_groups: Vec<u8>,
    tile_group_filter: Option<u8>,
    palette_mode: PaletteMode,
    selected_virtual_palette: u16,
    selected_physical_palette: u16,
    selected_palette_item: Option<u8>,
    preview_text: String,
    text_scale: f32,
    text_uppercase: bool,
    text_alignment: TextAlignment,
    text_use_font_metrics: bool,
    text_space_advance: f32,
    text_line_spacing: f32,
    text_checkerboard: bool,
    export_format: ExportFormat,
    sheet_background: SheetBackground,
    vehicle_scroll_to_selected: bool,
    view_history: Vec<ViewState>,
    view_future: Vec<ViewState>,
    current_view: Option<ViewState>,
}

impl App {
    fn new(initial_path: Option<PathBuf>) -> Self {
        Self::new_inner(initial_path, true)
    }

    fn new_inner(initial_path: Option<PathBuf>, restore_last: bool) -> Self {
        let mut app = Self {
            path_field: String::new(),
            loaded_path: None,
            file_size: 0,
            sty: None,
            gta1: None,
            fon: None,
            palettes: None,
            error: None,
            notice: None,
            tab: Tab::Fonts,
            selected_font: 0,
            selected_glyph: 0,
            font_remap: None,
            zoom: 3.0,
            hide_empty: false,
            glyph_textures: HashMap::new(),
            glyph_visibility: HashMap::new(),
            fon_textures: HashMap::new(),
            selected_sprite: 0,
            sprite_zoom: 3.0,
            sprite_category_filter: None,
            sprite_textures: HashMap::new(),
            vehicle_delta_textures: HashMap::new(),
            sprite_palette: SpritePalette::Own,
            car_infos: Vec::new(),
            object_infos: Vec::new(),
            selected_vehicle: 0,
            vehicle_zoom: 3.0,
            vehicle_deltas: Vec::new(),
            vehicle_filter: VehicleFilter::All,
            vehicle_delta_overlay: true,
            vehicle_export_deltas_only: false,
            vehicle_show_turret: true,
            vehicle_show_hitbox: false,
            selected_tile: 0,
            tile_zoom: 3.0,
            tile_textures: HashMap::new(),
            tile_groups: Vec::new(),
            tile_group_filter: None,
            palette_mode: PaletteMode::Virtual,
            selected_virtual_palette: 0,
            selected_physical_palette: 0,
            selected_palette_item: None,
            preview_text: "GTA2\nSTYLE VIEWER\n1234 !?.".to_string(),
            text_scale: 2.0,
            text_uppercase: true,
            text_alignment: TextAlignment::Left,
            text_use_font_metrics: true,
            text_space_advance: 8.0,
            text_line_spacing: 6.0,
            text_checkerboard: false,
            export_format: ExportFormat::Png,
            sheet_background: SheetBackground::Transparent,
            vehicle_scroll_to_selected: false,
            view_history: Vec::new(),
            view_future: Vec::new(),
            current_view: None,
        };

        let restored = restore_last.then(restore_last_path).flatten();
        let default_path = PathBuf::from("data/fstyle.sty");
        let path = initial_path
            .or(restored)
            .or_else(|| default_path.exists().then_some(default_path));
        if let Some(path) = path {
            app.load_path(path);
        }
        app
    }

    fn load_path(&mut self, path: PathBuf) {
        let display_path = path.display().to_string();
        self.path_field = display_path.clone();

        if self.path_field.trim().is_empty() {
            self.error = Some("Enter the path to a .sty file.".to_string());
            return;
        }

        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(error) => {
                self.file_size = 0;
                self.sty = None;
                self.gta1 = None;
                self.fon = None;
                self.palettes = None;
                self.glyph_textures.clear();
                self.glyph_visibility.clear();
                self.sprite_textures.clear();
                self.vehicle_delta_textures.clear();
                self.tile_textures.clear();
                self.tile_groups.clear();
                self.car_infos.clear();
                self.object_infos.clear();
                self.sprite_category_filter = None;

                self.sprite_palette = SpritePalette::Own;
                self.selected_vehicle = 0;
                self.vehicle_deltas.clear();
                self.font_remap = None;
                self.loaded_path = Some(path);
                self.error = Some(format!("Could not read {display_path}: {error}"));
                return;
            }
        };

        self.file_size = data.len();
        match StyFile::parse(&data) {
            Ok(sty) => {
                let palettes = sty.extract_palette_data();
                self.error = palettes.is_none().then(|| {
                    "Palette sections are missing; sprites and tiles cannot be decoded.".to_string()
                });
                self.gta1 = None;
                self.fon = None;
                self.sty = Some(sty);
                self.palettes = palettes;
                self.car_infos = self
                    .sty
                    .as_ref()
                    .map(|sty| sty.car_infos())
                    .unwrap_or_default();
                self.object_infos = self
                    .sty
                    .as_ref()
                    .map(|sty| sty.object_infos())
                    .unwrap_or_default();
                self.sprite_category_filter = None;

                self.sprite_palette = SpritePalette::Own;
                self.selected_vehicle = 0;
                self.vehicle_deltas.clear();
                self.font_remap = None;
                remember_last_path(&path);
                self.loaded_path = Some(path);
                self.notice = None;
                self.selected_font = 0;
                self.selected_glyph = 0;
                self.selected_sprite = 0;
                self.selected_tile = 0;
                self.selected_virtual_palette = 0;
                self.selected_physical_palette = 0;
                self.selected_palette_item = None;
                self.glyph_textures.clear();
                self.glyph_visibility.clear();
                self.sprite_textures.clear();
                self.vehicle_delta_textures.clear();
                self.tile_textures.clear();
                self.tile_groups.clear();
                self.tile_groups = self
                    .sty
                    .as_ref()
                    .map(|sty| sty.tile_groups())
                    .unwrap_or_default();
                self.tile_group_filter = None;
            }
            Err(sty_error) => match gta1::parse_style(&data) {
                Ok(gta1_style) => {
                    let notice = format!(
                        "Loaded as GTA1 {} — {} tiles ({} side, {} lid), {} sprites, {} cars.",
                        gta1_style.kind.label(),
                        gta1_style.tile_count(),
                        gta1_style.side_tile_count(),
                        gta1_style.lid_tile_count(),
                        gta1_style.sprite_count(),
                        gta1_style.car_count(),
                    );
                    self.sty = None;
                    self.fon = None;
                    self.palettes = None;
                    self.gta1 = Some(gta1_style);
                    self.glyph_textures.clear();
                    self.glyph_visibility.clear();
                    self.sprite_textures.clear();
                    self.vehicle_delta_textures.clear();
                    self.tile_textures.clear();
                    self.tile_groups.clear();
                    self.tile_group_filter = None;
                    self.car_infos.clear();
                    self.object_infos.clear();
                    self.sprite_category_filter = None;
                    self.sprite_palette = SpritePalette::Own;
                    self.selected_vehicle = 0;
                    self.vehicle_deltas.clear();
                    self.font_remap = None;
                    self.selected_font = 0;
                    self.selected_glyph = 0;
                    self.selected_sprite = 0;
                    self.selected_tile = 0;
                    self.selected_virtual_palette = 0;
                    self.selected_physical_palette = 0;
                    self.selected_palette_item = None;
                    remember_last_path(&path);
                    self.loaded_path = Some(path);
                    self.error = None;
                    self.notice = Some(notice);
                    self.tab = Tab::Tiles;
                }
                Err(_) => {
                    if !fon::is_fon(&data) {
                        self.sty = None;
                        self.gta1 = None;
                        self.fon = None;
                        self.palettes = None;
                        self.glyph_textures.clear();
                        self.glyph_visibility.clear();
                        self.sprite_textures.clear();
                        self.vehicle_delta_textures.clear();
                        self.tile_textures.clear();
                        self.tile_groups.clear();
                        self.car_infos.clear();
                        self.object_infos.clear();
                        self.sprite_category_filter = None;

                        self.sprite_palette = SpritePalette::Own;
                        self.selected_vehicle = 0;
                        self.vehicle_deltas.clear();
                        self.font_remap = None;
                        self.loaded_path = Some(path);
                        self.notice = None;
                        self.error = Some(sty_error);
                        return;
                    }
                    match fon::parse(&data) {
                        Ok(fon_file) => {
                            let kind = if fon_file.is_image_set() {
                                "image set"
                            } else {
                                "font"
                            };
                            let notice = format!(
                                "Loaded as GTA1 FON {kind} — {} entries, {} px tall.",
                                fon_file.entry_count, fon_file.entry_height,
                            );
                            self.sty = None;
                            self.gta1 = None;
                            self.fon = Some(fon_file);
                            self.palettes = None;
                            self.glyph_textures.clear();
                            self.glyph_visibility.clear();
                            self.sprite_textures.clear();
                            self.vehicle_delta_textures.clear();
                            self.tile_textures.clear();
                            self.fon_textures.clear();
                            self.tile_groups.clear();
                            self.tile_group_filter = None;
                            self.car_infos.clear();
                            self.object_infos.clear();
                            self.sprite_category_filter = None;
                            self.sprite_palette = SpritePalette::Own;
                            self.selected_vehicle = 0;
                            self.vehicle_deltas.clear();
                            self.font_remap = None;
                            self.selected_font = 0;
                            self.selected_glyph = 0;
                            self.selected_sprite = 0;
                            self.selected_tile = 0;
                            self.selected_virtual_palette = 0;
                            self.selected_physical_palette = 0;
                            self.selected_palette_item = None;
                            remember_last_path(&path);
                            self.loaded_path = Some(path);
                            self.error = None;
                            self.notice = Some(notice);
                            self.tab = Tab::Fonts;
                        }
                        Err(_) => unreachable!("is_fon guard passed"),
                    }
                }
            },
        }
    }

    fn browse_for_file(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Open a style file")
            .add_filter("All style files", &["sty", "g24", "gry", "fon"])
            .add_filter("GTA2 STY files", &["sty"])
            .add_filter("GTA1 G24 files (24-bit)", &["g24"])
            .add_filter("GTA1 GRY files (8-bit)", &["gry"])
            .add_filter("GTA1 FON fonts/images", &["fon"])
            .add_filter("All files", &["*"]);
        if let Some(parent) = self.loaded_path.as_ref().and_then(|path| path.parent()) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(path) = dialog.pick_file() {
            self.load_path(path);
        }
    }

    fn export_font_sheet(&mut self, font: usize) {
        let palette = self.font_palette();
        let items = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => sty
                .fonts()
                .get(font)
                .map(|info| {
                    (0..info.size as usize)
                        .filter_map(|glyph| {
                            let sprite =
                                sty.parse_font_glyph_with_palette(palettes, font, glyph, palette)?;
                            sprite.has_visible_pixels().then_some((
                                sprite.width,
                                sprite.height,
                                sprite.pixels,
                            ))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if items.is_empty() {
            self.error = Some("This font has no visible glyphs to export.".to_string());
            self.notice = None;
            return;
        }

        let name = match self.font_remap {
            Some(remap) => format!(
                "font-{font}-remap-{remap}-sheet.{}",
                self.export_format.extension()
            ),
            None => format!("font-{font}-sheet.{}", self.export_format.extension()),
        };
        let Some(path) = save_image_dialog(&name, "Export font sheet", self.export_format) else {
            return;
        };
        let result = build_sheet(&items)
            .ok_or_else(|| "Could not build the font sheet.".to_string())
            .and_then(|(width, height, mut pixels)| {
                apply_sheet_background(&mut pixels, self.sheet_background, self.export_format);
                write_image(&path, width, height, pixels, self.export_format)
            });
        self.report_export(path, result);
    }

    fn export_sprite_sheet(&mut self) {
        let indices = self.visible_sprite_indices();
        let items = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => indices
                .iter()
                .filter_map(|index| {
                    let sprite = sty.parse_sprite(palettes, *index)?;
                    sprite.has_visible_pixels().then_some((
                        sprite.width,
                        sprite.height,
                        sprite.pixels,
                    ))
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        if items.is_empty() {
            self.error = Some("There are no visible sprites to export.".to_string());
            self.notice = None;
            return;
        }

        let name = match self.sprite_category_filter {
            Some(category) => format!(
                "{}-sprites-sheet.{}",
                SPRITE_CATEGORY_LABELS[category],
                self.export_format.extension()
            ),
            None => format!("all-sprites-sheet.{}", self.export_format.extension()),
        };
        let Some(path) = save_image_dialog(&name, "Export sprite sheet", self.export_format) else {
            return;
        };
        let result = build_sheet(&items)
            .ok_or_else(|| "Could not build the sprite sheet.".to_string())
            .and_then(|(width, height, mut pixels)| {
                apply_sheet_background(&mut pixels, self.sheet_background, self.export_format);
                write_image(&path, width, height, pixels, self.export_format)
            });
        self.report_export(path, result);
    }

    fn font_palette(&self) -> SpritePalette {
        self.font_remap
            .map(SpritePalette::FontRemap)
            .unwrap_or(SpritePalette::Own)
    }

    fn validate_font_remap(&mut self) {
        let count = self
            .palettes
            .as_ref()
            .map(|palettes| palettes.counts[7] as usize)
            .unwrap_or(0);
        if self.font_remap.is_some_and(|remap| remap as usize >= count) {
            self.font_remap = None;
        }
    }

    fn export_glyph_image(&mut self, font: usize, glyph: usize) {
        let palette = self.font_palette();
        let sprite = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => {
                sty.parse_font_glyph_with_palette(palettes, font, glyph, palette)
            }
            _ => None,
        };
        let Some(sprite) = sprite.filter(|sprite| sprite.has_visible_pixels()) else {
            self.error = Some("This glyph has no visible pixels to export.".to_string());
            self.notice = None;
            return;
        };
        let name = match self.font_remap {
            Some(remap) => format!(
                "font-{font}-remap-{remap}-glyph-{glyph}.{}",
                self.export_format.extension()
            ),
            None => format!(
                "font-{font}-glyph-{glyph}.{}",
                self.export_format.extension()
            ),
        };
        let Some(path) = save_image_dialog(&name, "Save glyph image", self.export_format) else {
            return;
        };
        let result = write_image(
            &path,
            sprite.width as u32,
            sprite.height as u32,
            sprite.pixels,
            self.export_format,
        );
        self.report_export(path, result);
    }

    fn export_sprite_image(&mut self, index: usize, palette: SpritePalette) {
        let sprite = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => sty.parse_sprite_with_palette(palettes, index, palette),
            _ => None,
        };
        let Some(sprite) = sprite.filter(|sprite| sprite.has_visible_pixels()) else {
            self.error = Some("This sprite has no visible pixels to export.".to_string());
            self.notice = None;
            return;
        };
        let Some(path) = save_image_dialog(
            &format!("sprite-{index}.{}", self.export_format.extension()),
            "Save sprite image",
            self.export_format,
        ) else {
            return;
        };
        let result = write_image(
            &path,
            sprite.width as u32,
            sprite.height as u32,
            sprite.pixels,
            self.export_format,
        );
        self.report_export(path, result);
    }

    fn export_gta1_tile_image(&mut self, index: usize) {
        let Some(tile) = self.gta1.as_ref().and_then(|gta1| gta1.tile(index)) else {
            self.error = Some("This tile cannot be decoded.".to_string());
            self.notice = None;
            return;
        };
        if !tile.has_visible_pixels() {
            self.error = Some("This tile has no visible pixels to export.".to_string());
            self.notice = None;
            return;
        }
        let Some(path) = save_image_dialog(
            &format!("gta1-tile-{index}.{}", self.export_format.extension()),
            "Save tile image",
            self.export_format,
        ) else {
            return;
        };
        let result = write_image(
            &path,
            tile.width as u32,
            tile.height as u32,
            tile.pixels.clone(),
            self.export_format,
        );
        self.report_export(path, result);
    }

    fn export_tile_image(&mut self, index: usize) {
        let tile = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => sty.parse_tile(palettes, index),
            _ => None,
        };
        let Some(tile) = tile.filter(|tile| tile.has_visible_pixels()) else {
            self.error = Some("This tile has no visible pixels to export.".to_string());
            self.notice = None;
            return;
        };
        let Some(path) = save_image_dialog(
            &format!("tile-{index}.{}", self.export_format.extension()),
            "Save tile image",
            self.export_format,
        ) else {
            return;
        };
        let result = write_image(
            &path,
            tile.width as u32,
            tile.height as u32,
            tile.pixels,
            self.export_format,
        );
        self.report_export(path, result);
    }

    fn export_vehicle_image(&mut self) {
        let Some(sty) = self.sty.as_ref() else {
            return;
        };
        let Some(info) = self.car_infos.get(self.selected_vehicle).cloned() else {
            return;
        };
        let Some(sprite_index) = sty.car_sprite_index(info.model) else {
            self.error = Some("This vehicle has no sprite mapping.".to_string());
            self.notice = None;
            return;
        };

        let palette = self.sprite_palette;
        let deltas = self.vehicle_deltas.clone();
        let overlay = vehicle_export_overlay(
            &deltas,
            self.vehicle_delta_overlay,
            self.vehicle_export_deltas_only,
        );
        let Some(vehicle) = self.palettes.as_ref().and_then(|palettes| {
            if deltas.is_empty() {
                sty.parse_sprite_with_palette(palettes, sprite_index, palette)
            } else {
                sty.parse_sprite_with_deltas(palettes, sprite_index, palette, &deltas, overlay)
            }
        }) else {
            self.error = Some("This vehicle image cannot be decoded.".to_string());
            self.notice = None;
            return;
        };

        let show_overlays = deltas.is_empty() || overlay;
        let turret = if show_overlays && self.vehicle_show_turret {
            car_turret(info.model).and_then(|turret| {
                let turret_index = sty.code_object_sprite_index(turret.object_id)?;
                let turret_sprite = self.palettes.as_ref().and_then(|palettes| {
                    sty.parse_sprite_with_palette(palettes, turret_index, SpritePalette::Own)
                })?;
                Some((turret, turret_sprite))
            })
        } else {
            None
        };
        let (width, height, pixels) = compose_vehicle_sprites(&vehicle, turret.as_ref());

        let delta_suffix = if deltas.is_empty() {
            String::new()
        } else {
            let ids = deltas
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join("-");
            if self.vehicle_export_deltas_only {
                format!("-deltas-{ids}-only")
            } else {
                format!("-deltas-{ids}")
            }
        };
        let name = format!(
            "vehicle-model-{}-sprite-{}{}.{}",
            info.model,
            sprite_index,
            delta_suffix,
            self.export_format.extension()
        );
        let Some(path) = save_image_dialog(&name, "Save vehicle image", self.export_format) else {
            return;
        };
        let result = write_image(&path, width, height, pixels, self.export_format);
        self.report_export(path, result);
    }

    fn export_text_preview(&mut self, lines: &[TextLine]) {
        let palette = self.font_palette();
        let rendered = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => {
                render_text_preview(sty, palettes, lines, palette, self.text_alignment)
            }
            _ => None,
        };
        let Some((width, height, mut pixels)) = rendered else {
            self.error = Some("The text preview has no visible content to export.".to_string());
            self.notice = None;
            return;
        };

        apply_sheet_background(&mut pixels, self.sheet_background, self.export_format);
        let name = match self.font_remap {
            Some(remap) => format!(
                "text-font-{}-remap-{}.{}",
                self.selected_font,
                remap,
                self.export_format.extension()
            ),
            None => format!(
                "text-font-{}.{}",
                self.selected_font,
                self.export_format.extension()
            ),
        };
        let Some(path) = save_image_dialog(&name, "Save text preview", self.export_format) else {
            return;
        };
        let result = write_image(&path, width, height, pixels, self.export_format);
        self.report_export(path, result);
    }

    fn export_palette_png(&mut self) {
        let Some(palettes) = &self.palettes else {
            return;
        };

        let (name, colours) = match self.palette_mode {
            PaletteMode::Virtual => (
                format!("palette-virtual-{}.png", self.selected_virtual_palette),
                palettes.rgb_palette(self.selected_virtual_palette).to_vec(),
            ),
            PaletteMode::Physical => (
                format!("palette-physical-{}.png", self.selected_physical_palette),
                (0..256)
                    .map(|index| palettes.colour(self.selected_physical_palette, index))
                    .collect(),
            ),
        };
        let Some(path) = save_png_dialog(&name, "Export palette") else {
            return;
        };
        let (width, height, pixels) = palette_png(&colours);
        let result = write_png(&path, width, height, pixels);
        self.report_export(path, result);
    }

    fn report_export(&mut self, path: PathBuf, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.error = None;
                self.notice = Some(format!("Saved {}", path.display()));
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(format!("Could not save {}: {error}", path.display()));
            }
        }
    }

    fn ensure_glyph_texture(
        &mut self,
        ctx: &egui::Context,
        font: usize,
        glyph: usize,
        remap: Option<u8>,
    ) -> Option<TextureHandle> {
        let key = (font, glyph, remap);
        if let Some(texture) = self.glyph_textures.get(&key) {
            return Some(texture.clone());
        }

        let palette = remap
            .map(SpritePalette::FontRemap)
            .unwrap_or(SpritePalette::Own);
        let sprite = self.sty.as_ref()?.parse_font_glyph_with_palette(
            self.palettes.as_ref()?,
            font,
            glyph,
            palette,
        )?;
        let image = ColorImage::from_rgba_unmultiplied(
            [sprite.width as usize, sprite.height as usize],
            &sprite.pixels,
        );
        let texture = ctx.load_texture(
            format!("glyph-{font}-{glyph}-{remap:?}"),
            image,
            TextureOptions::NEAREST,
        );
        self.glyph_textures.insert(key, texture.clone());
        Some(texture)
    }

    fn ensure_sprite_texture(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        palette: SpritePalette,
    ) -> Option<TextureHandle> {
        let key = (index, palette);
        if let Some(texture) = self.sprite_textures.get(&key) {
            return Some(texture.clone());
        }

        // GTA1 G24/GRY: decode from the style file's sprite pages (palette is
        // baked into the decode, so `palette` only affects the cache key).
        if let Some(sprite) = self.gta1.as_ref().and_then(|g| g.decode_sprite(index)) {
            if !sprite.has_visible_pixels() {
                return None;
            }
            let image = ColorImage::from_rgba_unmultiplied(
                [sprite.width as usize, sprite.height as usize],
                &sprite.pixels,
            );
            let texture = ctx.load_texture(
                format!("gta1-sprite-{index}"),
                image,
                TextureOptions::NEAREST,
            );
            self.sprite_textures.insert(key, texture.clone());
            return Some(texture);
        }

        let sprite = self.sty.as_ref()?.parse_sprite_with_palette(
            self.palettes.as_ref()?,
            index,
            palette,
        )?;
        if !sprite.has_visible_pixels() {
            return None;
        }
        let image = ColorImage::from_rgba_unmultiplied(
            [sprite.width as usize, sprite.height as usize],
            &sprite.pixels,
        );
        let texture = ctx.load_texture(
            format!("sprite-{index}-{palette:?}"),
            image,
            TextureOptions::NEAREST,
        );
        self.sprite_textures.insert(key, texture.clone());
        Some(texture)
    }

    fn ensure_vehicle_delta_texture(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        palette: SpritePalette,
        deltas: &[usize],
        overlay: bool,
    ) -> Option<TextureHandle> {
        let key = (index, palette, deltas.to_vec(), overlay);
        if let Some(texture) = self.vehicle_delta_textures.get(&key) {
            return Some(texture.clone());
        }

        let sprite = self.sty.as_ref()?.parse_sprite_with_deltas(
            self.palettes.as_ref()?,
            index,
            palette,
            deltas,
            overlay,
        )?;
        if !sprite.has_visible_pixels() {
            return None;
        }
        let image = ColorImage::from_rgba_unmultiplied(
            [sprite.width as usize, sprite.height as usize],
            &sprite.pixels,
        );
        let texture = ctx.load_texture(
            format!("vehicle-delta-{index}-{palette:?}-{deltas:?}-{overlay}"),
            image,
            TextureOptions::NEAREST,
        );
        self.vehicle_delta_textures.insert(key, texture.clone());
        Some(texture)
    }

    fn ensure_tile_texture(&mut self, ctx: &egui::Context, index: usize) -> Option<TextureHandle> {
        if let Some(texture) = self.tile_textures.get(&index) {
            return Some(texture.clone());
        }

        let tile = if let Some(gta1) = self.gta1.as_ref() {
            gta1.tile(index)?.clone()
        } else if let Some(fon) = self.fon.as_ref() {
            fon.decode_entry(index)?
        } else {
            self.sty
                .as_ref()?
                .parse_tile(self.palettes.as_ref()?, index)?
        };
        if !tile.has_visible_pixels() {
            return None;
        }
        let image = ColorImage::from_rgba_unmultiplied(
            [tile.width as usize, tile.height as usize],
            &tile.pixels,
        );
        let texture = ctx.load_texture(format!("tile-{index}"), image, TextureOptions::NEAREST);
        self.tile_textures.insert(index, texture.clone());
        Some(texture)
    }

    fn visible_sprite_indices(&self) -> Vec<usize> {
        if let Some(gta1) = &self.gta1 {
            return match self.sprite_category_filter {
                Some(category) => gta1
                    .sprite_type_ranges()
                    .iter()
                    .find(|(cat, _, _)| *cat == category)
                    .map(|(_, start, end)| (*start..*end).collect())
                    .unwrap_or_default(),
                None => (0..gta1.sprite_count()).collect(),
            };
        }
        let Some(sty) = &self.sty else {
            return Vec::new();
        };
        match self.sprite_category_filter {
            Some(category) => sty
                .sprite_category_range(category)
                .map(|range| range.collect())
                .unwrap_or_default(),
            None => (0..sty.sprite_index_count()).collect(),
        }
    }

    fn glyph_is_visible(&self, font: usize, glyph: usize) -> bool {
        match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => sty
                .parse_font_glyph(palettes, font, glyph)
                .map(|sprite| sprite.has_visible_pixels())
                .unwrap_or(false),
            _ => false,
        }
    }

    fn glyph_visible(&mut self, font: usize, glyph: usize) -> bool {
        let key = (font, glyph);
        if let Some(visible) = self.glyph_visibility.get(&key) {
            return *visible;
        }

        let visible = self.glyph_is_visible(font, glyph);
        self.glyph_visibility.insert(key, visible);
        visible
    }

    /// Restrict the active tab to what the loaded file supports:
    /// GTA1 G24/GRY → Tiles/Sprites/Vehicles/Overview (no Fonts/Text/Palettes),
    /// FON image set → Tiles/Overview, FON font → Fonts/Text/Overview,
    /// GTA2 STY → everything.
    fn clamp_tab(&mut self) {
        let gta1_loaded = self.gta1.is_some();
        let fon_loaded = self.fon.is_some();
        let fon_images = self.fon.as_ref().is_some_and(|f| f.is_image_set());
        if gta1_loaded
            && !matches!(
                self.tab,
                Tab::Tiles | Tab::Sprites | Tab::Vehicles | Tab::Palettes | Tab::Overview
            )
        {
            self.tab = Tab::Tiles;
        }
        if fon_loaded && fon_images && !matches!(self.tab, Tab::Tiles | Tab::Overview) {
            self.tab = Tab::Tiles;
        }
        if fon_loaded && !fon_images && !matches!(self.tab, Tab::Fonts | Tab::Text | Tab::Overview)
        {
            self.tab = Tab::Fonts;
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let mut load_requested = false;
        let mut browse_requested = false;

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.label("STY file");
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.path_field)
                        .hint_text("Path to fstyle.sty or another .sty file")
                        .desired_width((ui.available_width() - 180.0).max(220.0)),
                );
                let entered =
                    edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if ui.button("Load").clicked() || entered {
                    load_requested = true;
                }
                if ui.button("Browse…").clicked() {
                    browse_requested = true;
                }
            });

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.view_history.is_empty(),
                        egui::Button::new("<").small(),
                    )
                    .on_hover_text("Go back to the previous viewed item")
                    .clicked()
                {
                    self.go_back();
                }
                if ui
                    .add_enabled(!self.view_future.is_empty(), egui::Button::new(">").small())
                    .on_hover_text("Go forward to the next viewed item")
                    .clicked()
                {
                    self.go_forward();
                }
                ui.separator();
                let gta1_loaded = self.gta1.is_some();
                let fon_loaded = self.fon.is_some();
                let fon_images = self.fon.as_ref().is_some_and(|f| f.is_image_set());
                if !gta1_loaded && !fon_loaded {
                    ui.selectable_value(&mut self.tab, Tab::Fonts, "Fonts");
                } else if fon_loaded && !fon_images {
                    ui.selectable_value(&mut self.tab, Tab::Fonts, "Fonts");
                }
                if !fon_loaded {
                    // GTA2 STY and GTA1 G24/GRY both expose sprites and vehicles.
                    ui.selectable_value(&mut self.tab, Tab::Sprites, "Sprites");
                    ui.selectable_value(&mut self.tab, Tab::Vehicles, "Vehicles");
                }
                ui.selectable_value(&mut self.tab, Tab::Tiles, "Tiles");
                if !fon_loaded {
                    // GTA2 STY (PALB/PALX/PPAL) and GTA1 G24/GRY (CLUTs) both have palettes.
                    ui.selectable_value(&mut self.tab, Tab::Palettes, "Palettes");
                }
                if (!gta1_loaded && !fon_loaded) || (fon_loaded && !fon_images) {
                    ui.selectable_value(&mut self.tab, Tab::Text, "Text");
                }
                ui.selectable_value(&mut self.tab, Tab::Overview, "Overview");
                self.clamp_tab();

                if let Some(path) = &self.loaded_path {
                    ui.separator();
                    ui.label(format!(
                        "{}  •  {}  •  {}",
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string()),
                        format_bytes(self.file_size),
                        self.sty
                            .as_ref()
                            .map(sty_format_label)
                            .or_else(|| {
                                self.gta1
                                    .as_ref()
                                    .map(|style| style.kind.label().to_string())
                            })
                            .or_else(|| {
                                self.fon.as_ref().map(|fon| {
                                    if fon.is_image_set() {
                                        "FON images".to_string()
                                    } else {
                                        "FON font".to_string()
                                    }
                                })
                            })
                            .unwrap_or_else(|| "not parsed".to_string()),
                    ));
                }
            });

            if let Some(error) = &self.error {
                ui.colored_label(Color32::from_rgb(235, 110, 110), error);
            }
            if let Some(notice) = &self.notice {
                ui.colored_label(Color32::from_rgb(120, 200, 120), notice);
            }
            ui.add_space(3.0);
        });

        if browse_requested {
            self.browse_for_file();
        } else if load_requested {
            let path = self.path_field.trim().to_string();
            if path.is_empty() {
                self.error = Some("Enter the path to a .sty file.".to_string());
            } else {
                self.load_path(PathBuf::from(path));
            }
        }
    }

    fn fonts_tab(&mut self, ui: &mut egui::Ui) {
        // GTA1 FON font path.
        if self.fon.is_some() {
            return self.fon_fonts_tab(ui);
        }
        self.validate_font_remap();
        egui::Panel::left("font-list")
            .resizable(true)
            .default_size(190.0)
            .show(ui, |ui| self.font_list(ui));

        egui::Panel::right("glyph-inspector")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| self.glyph_inspector(ui));

        egui::CentralPanel::default().show(ui, |ui| self.glyph_grid(ui));
    }

    fn ensure_fon_texture(&mut self, ctx: &egui::Context, index: usize) -> Option<TextureHandle> {
        if let Some(texture) = self.fon_textures.get(&index) {
            return Some(texture.clone());
        }
        let sprite = self.fon.as_ref()?.decode_entry(index)?;
        if !sprite.has_visible_pixels() {
            return None;
        }
        let image = ColorImage::from_rgba_unmultiplied(
            [sprite.width as usize, sprite.height as usize],
            &sprite.pixels,
        );
        let texture = ctx.load_texture(format!("fon-{index}"), image, TextureOptions::NEAREST);
        self.fon_textures.insert(index, texture.clone());
        Some(texture)
    }

    fn fon_fonts_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("fon-glyph-inspector")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| self.fon_glyph_inspector(ui));

        egui::CentralPanel::default().show(ui, |ui| self.fon_glyph_grid(ui));
    }

    fn fon_glyph_grid(&mut self, ui: &mut egui::Ui) {
        let (count, height) = {
            let Some(fon) = &self.fon else {
                ui.heading("No file loaded");
                ui.add_space(8.0);
                ui.label("Open a .fon file with the field above, or drag one onto this window.");
                return;
            };
            (usize::from(fon.entry_count), usize::from(fon.entry_height))
        };
        if self.selected_glyph >= count {
            self.selected_glyph = count - 1;
        }

        ui.horizontal(|ui| {
            ui.heading("FON glyphs");
            ui.label(format!("{count} entries  •  {height} px tall each"));
            ui.separator();
            ui.checkbox(&mut self.hide_empty, "Hide empty slots");
            export_format_controls(ui, self);
            ui.separator();
            if ui.button("Export sheet…").clicked() {
                self.export_fon_sheet();
            }
        });
        ui.label(
            "Glyph 0 = '!' (0x21). Click an entry to inspect it. Checkerboard = transparency.",
        );
        ui.add_space(4.0);

        let mut entries: Vec<usize> = (0..count).collect();
        if self.hide_empty {
            entries.retain(|e| {
                self.fon
                    .as_ref()
                    .and_then(|fon| fon.decode_entry(*e))
                    .is_some_and(|s| s.has_visible_pixels())
            });
        }

        let columns = ((ui.available_width() / (GLYPH_CELL + 14.0)).floor() as usize).max(1);
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("fon-glyph-grid")
                .num_columns(columns)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (position, entry) in entries.iter().enumerate() {
                        if position > 0 && position % columns == 0 {
                            ui.end_row();
                        }
                        self.fon_glyph_cell(ui, *entry);
                    }
                });
        });

        if entries.is_empty() {
            ui.label("No non-empty entries.");
        }
    }

    fn fon_glyph_cell(&mut self, ui: &mut egui::Ui, index: usize) {
        let width = self
            .fon
            .as_ref()
            .map(|fon| usize::from(fon.entries[index].width))
            .unwrap_or(0);
        ui.vertical(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(GLYPH_CELL), Sense::click());
            paint_checkerboard(ui, rect, 7.0);

            if let Some(texture) = self.ensure_fon_texture(ui.ctx(), index) {
                let scale = fit_scale(
                    width as f32,
                    GLYPH_CELL - 8.0,
                    GLYPH_CELL - 8.0,
                    GLYPH_CELL - 8.0,
                );
                let size = Vec2::new(width as f32 * scale, (GLYPH_CELL - 8.0).max(8.0));
                let image_rect = Rect::from_center_size(rect.center(), size);
                egui::Image::from_texture((texture.id(), size))
                    .texture_options(TextureOptions::NEAREST)
                    .paint_at(ui, image_rect);
            } else {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "empty",
                    egui::FontId::proportional(10.0),
                    Color32::GRAY,
                );
            }

            if self.selected_glyph == index {
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    Stroke::new(2.0_f32, Color32::LIGHT_BLUE),
                    StrokeKind::Inside,
                );
            }
            if response.clicked() {
                self.selected_glyph = index;
            }

            let label = FonFile::glyph_index(index as u8 + FonFile::BASE_CHAR)
                .and_then(|_| char::from_u32(u32::from(index as u8 + FonFile::BASE_CHAR)))
                .map(|c| c.to_string())
                .unwrap_or_else(|| index.to_string());
            ui.label(RichText::new(label).small());
        });
    }

    fn fon_glyph_inspector(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Glyph inspector");
            ui.add_space(4.0);

            let (count, entry_height, entry_width, index) = {
                let Some(fon) = &self.fon else {
                    ui.label("No FON file loaded.");
                    return;
                };
                let count = usize::from(fon.entry_count);
                let index = self.selected_glyph.min(count.saturating_sub(1));
                let (entry_width, entry_height) = fon
                    .entries
                    .get(index)
                    .map(|e| (e.width, fon.entry_height))
                    .unwrap_or((0, 0));
                (count, entry_height, entry_width, index)
            };

            let char_label = char::from_u32(u32::from(index as u8 + FonFile::BASE_CHAR))
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".to_string());

            ui.label(format!("Entry {index}  •  {char_label}"));
            ui.add_space(4.0);
            egui::Grid::new("fon-glyph-metadata")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Entries");
                    ui.monospace(count.to_string());
                    ui.end_row();
                    ui.label("Entry height");
                    ui.monospace(entry_height.to_string());
                    ui.end_row();
                    ui.label("Width");
                    ui.monospace(entry_width.to_string());
                    ui.end_row();
                    ui.label("Size");
                    ui.monospace(format!("{entry_width} × {entry_height}"));
                    ui.end_row();
                    ui.label("Base char");
                    ui.monospace("'!' (0x21)".to_string());
                    ui.end_row();
                });

            ui.horizontal(|ui| {
                export_format_selector(ui, self, "fon-glyph-export-format");
                if ui
                    .button(format!("Save {}…", self.export_format.label()))
                    .clicked()
                {
                    self.export_fon_entry_image(index);
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Zoom");
                ui.add(egui::Slider::new(&mut self.zoom, 1.0..=8.0).integer());
            });
            ui.add_space(4.0);

            if let Some(texture) = self.ensure_fon_texture(ui.ctx(), index) {
                let zoom = self.zoom;
                let size = Vec2::new(
                    f32::from(entry_width) * zoom,
                    f32::from(entry_height) * zoom,
                );
                let area = Vec2::new(
                    ui.available_width().max(size.x + 16.0),
                    (size.y + 16.0).max(80.0),
                );
                let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                let image_rect = Rect::from_center_size(rect.center(), size);
                paint_checkerboard(ui, image_rect.expand(8.0), 8.0);
                egui::Image::from_texture((texture.id(), size))
                    .texture_options(TextureOptions::NEAREST)
                    .paint_at(ui, image_rect);
                ui.painter().rect_stroke(
                    image_rect,
                    0.0,
                    Stroke::new(1.0_f32, Color32::from_gray(110)),
                    StrokeKind::Outside,
                );
                ui.add_space(4.0);
                ui.label(format!(
                    "{entry_width} × {entry_height} pixels, shown at {zoom:.1}×"
                ));
            }
        });
    }

    fn export_fon_entry_image(&mut self, index: usize) {
        let Some(sprite) = self.fon.as_ref().and_then(|fon| fon.decode_entry(index)) else {
            self.error = Some("This entry cannot be decoded.".to_string());
            self.notice = None;
            return;
        };
        if !sprite.has_visible_pixels() {
            self.error = Some("This entry has no visible pixels to export.".to_string());
            self.notice = None;
            return;
        }
        let Some(path) = save_image_dialog(
            &format!("fon-entry-{index}.{}", self.export_format.extension()),
            "Save entry image",
            self.export_format,
        ) else {
            return;
        };
        let result = write_image(
            &path,
            sprite.width as u32,
            sprite.height as u32,
            sprite.pixels,
            self.export_format,
        );
        self.report_export(path, result);
    }

    fn export_fon_sheet(&mut self) {
        let Some(fon) = &self.fon else {
            return;
        };
        let items: Vec<(u16, u16, Vec<u8>)> = (0..fon.entries.len())
            .filter_map(|i| {
                let sprite = fon.decode_entry(i)?;
                sprite
                    .has_visible_pixels()
                    .then_some((sprite.width, sprite.height, sprite.pixels))
            })
            .collect();
        if items.is_empty() {
            self.error = Some("This file has no visible entries to export.".to_string());
            self.notice = None;
            return;
        }
        let Some(path) = save_image_dialog(
            &format!("fon-sheet.{}", self.export_format.extension()),
            "Export FON sheet",
            self.export_format,
        ) else {
            return;
        };
        let result = build_sheet(&items)
            .ok_or_else(|| "Could not build the sheet.".to_string())
            .and_then(|(width, height, mut pixels)| {
                apply_sheet_background(&mut pixels, self.sheet_background, self.export_format);
                write_image(&path, width, height, pixels, self.export_format)
            });
        self.report_export(path, result);
    }

    fn font_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Fonts");
        ui.add_space(4.0);

        let (fonts, font_base) = match &self.sty {
            Some(sty) => (
                sty.fonts(),
                sty.sprite_graphic_bases().map(|bases| bases[5]),
            ),
            None => {
                ui.label("Load a .sty file to inspect its fonts.");
                return;
            }
        };

        ui.label(format!("{} fonts", fonts.len()));
        if let Some(base) = font_base {
            ui.label(format!("Font sprites start at {base}"));
        }
        ui.separator();

        let mut selected = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (index, font) in fonts.iter().enumerate() {
                let selected_font = self.selected_font == index;
                let secondary = if font.size <= 2 {
                    format!("{} slot (placeholder)", font.size)
                } else {
                    format!("{} glyph slots", font.size)
                };
                if selectable_list_row(ui, selected_font, &format!("Font {index}"), &secondary)
                    .clicked()
                {
                    selected = Some(index);
                }
            }
        });

        if let Some(index) = selected {
            self.selected_font = index;
            self.selected_glyph = 0;
        }
    }

    fn glyph_grid(&mut self, ui: &mut egui::Ui) {
        let font = match &self.sty {
            Some(sty) => sty.fonts().get(self.selected_font).copied(),
            None => {
                ui.heading("No file loaded");
                ui.add_space(8.0);
                ui.label("Open a .sty file with the field above, or drag one onto this window.");
                ui.add_space(8.0);
                ui.monospace("cargo run --release -- \"/path/to/GTA2/data/fstyle.sty\"");
                return;
            }
        };

        let Some(font) = font else {
            ui.heading("No fonts");
            ui.label("This file has no FONB font section.");
            return;
        };

        let font_index = self.selected_font;
        ui.horizontal(|ui| {
            ui.heading(format!("Font {}", self.selected_font));
            ui.label(format!(
                "{} glyph slots  •  sprite base {}",
                font.size, font.base
            ));
            ui.separator();
            ui.checkbox(&mut self.hide_empty, "Hide empty slots");
            export_format_controls(ui, self);
            ui.separator();
            if ui.button("Export font sheet…").clicked() {
                self.export_font_sheet(font_index);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Palette");
            if let Some(palettes) = self.palettes.as_ref() {
                font_remap_controls(ui, palettes, &mut self.font_remap);
            } else {
                ui.label("No palette data");
            }
        });
        ui.label("Click a glyph to inspect it. Checkerboard = transparency.");
        ui.add_space(4.0);

        let mut glyphs: Vec<usize> = (0..font.size as usize).collect();
        if self.hide_empty {
            glyphs.retain(|glyph| self.glyph_visible(font_index, *glyph));
        }

        let columns = ((ui.available_width() / (GLYPH_CELL + 14.0)).floor() as usize).max(1);

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("glyph-grid")
                .num_columns(columns)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (position, glyph) in glyphs.iter().enumerate() {
                        if position > 0 && position % columns == 0 {
                            ui.end_row();
                        }
                        self.glyph_cell(ui, *glyph);
                    }
                });
        });

        if glyphs.is_empty() {
            ui.label("No non-empty glyphs in this font.");
        }
    }

    fn glyph_cell(&mut self, ui: &mut egui::Ui, glyph: usize) {
        let font = self.selected_font;
        let remap = self.font_remap;
        let entry = self
            .sty
            .as_ref()
            .and_then(|sty| sty.font_glyph_sprite_index(font, glyph))
            .and_then(|index| self.sty.as_ref()?.sprite_entry(index));
        let visible = self.glyph_visible(font, glyph);

        ui.vertical(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(GLYPH_CELL), Sense::click());
            paint_checkerboard(ui, rect, 7.0);

            match entry {
                Some(entry) if !entry.is_empty() && visible => {
                    if let Some(texture) = self.ensure_glyph_texture(ui.ctx(), font, glyph, remap) {
                        let scale = fit_scale(
                            entry.width as f32,
                            entry.height as f32,
                            GLYPH_CELL - 8.0,
                            GLYPH_CELL - 8.0,
                        );
                        let size =
                            Vec2::new(entry.width as f32 * scale, entry.height as f32 * scale);
                        let image_rect = Rect::from_center_size(rect.center(), size);
                        egui::Image::from_texture((texture.id(), size))
                            .texture_options(TextureOptions::NEAREST)
                            .paint_at(ui, image_rect);
                    }
                }
                Some(_) => {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "empty",
                        egui::FontId::proportional(10.0),
                        Color32::GRAY,
                    );
                }
                None => {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "?",
                        egui::FontId::proportional(16.0),
                        Color32::GRAY,
                    );
                }
            }

            if self.selected_glyph == glyph {
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    Stroke::new(2.0_f32, Color32::LIGHT_BLUE),
                    StrokeKind::Inside,
                );
            }

            if response.clicked() {
                self.selected_glyph = glyph;
            }

            ui.label(RichText::new(glyph_label(glyph)).small());
        });
    }

    fn glyph_inspector(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| self.glyph_inspector_inner(ui));
    }

    fn glyph_inspector_inner(&mut self, ui: &mut egui::Ui) {
        ui.heading("Glyph inspector");
        ui.add_space(4.0);

        let metadata = {
            let Some(sty) = self.sty.as_ref() else {
                ui.label("No file loaded.");
                return;
            };
            let fonts = sty.fonts();
            let Some(font) = fonts.get(self.selected_font).copied() else {
                ui.label("This file has no fonts.");
                return;
            };

            let font_index = self.selected_font;
            let glyph = self.selected_glyph;
            let remap = self.font_remap;
            let palette = remap
                .map(SpritePalette::FontRemap)
                .unwrap_or(SpritePalette::Own);
            let char_label = glyph_label(glyph);
            let sprite_index = sty.font_glyph_sprite_index(font_index, glyph);
            let entry = sprite_index.and_then(|index| sty.sprite_entry(index));
            let virtual_palette = self.palettes.as_ref().and_then(|palettes| match remap {
                Some(remap) => Some(palettes.font_remap_virtual_palette(remap)),
                None => sprite_index.map(|index| palettes.sprite_base().wrapping_add(index as u16)),
            });
            let physical_palette = virtual_palette.and_then(|virtual_palette| {
                self.palettes
                    .as_ref()
                    .and_then(|palettes| palettes.physical_palette(virtual_palette))
            });
            let sprite = self.palettes.as_ref().and_then(|palettes| {
                sty.parse_font_glyph_with_palette(palettes, font_index, glyph, palette)
            });

            (
                font,
                font_index,
                glyph,
                remap,
                char_label,
                sprite_index,
                entry,
                virtual_palette,
                physical_palette,
                sprite,
            )
        };

        let (
            font,
            font_index,
            glyph,
            remap,
            char_label,
            sprite_index,
            entry,
            virtual_palette,
            physical_palette,
            sprite,
        ) = metadata;

        ui.label(format!("Font {font_index}  •  glyph {glyph}"));
        ui.label(RichText::new(char_label).heading());
        ui.add_space(4.0);

        egui::Grid::new("glyph-metadata")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label("Glyph slots");
                ui.monospace(font.size.to_string());
                ui.end_row();

                ui.label("Sprite base");
                ui.monospace(font.base.to_string());
                ui.end_row();

                if let Some(remap) = remap {
                    ui.label("Font remap");
                    ui.monospace(remap.to_string());
                    ui.end_row();
                }

                ui.label("Global sprite");
                ui.monospace(
                    sprite_index
                        .map(|index| index.to_string())
                        .unwrap_or_else(|| "out of range".to_string()),
                );
                ui.end_row();

                if let Some(entry) = entry {
                    ui.label("Size");
                    if entry.is_empty() {
                        ui.monospace("empty slot");
                    } else {
                        ui.monospace(format!("{} × {}", entry.width, entry.height));
                    }
                    ui.end_row();

                    ui.label("SPRG offset");
                    ui.monospace(format!("0x{:X}", entry.data_ptr));
                    ui.end_row();
                }

                if let Some(virtual_palette) = virtual_palette {
                    ui.label("Virtual palette");
                    ui.monospace(virtual_palette.to_string());
                    ui.end_row();
                }

                if let Some(physical_palette) = physical_palette {
                    ui.label("Physical palette");
                    ui.monospace(physical_palette.to_string());
                    ui.end_row();
                }
            });

        ui.horizontal(|ui| {
            export_format_selector(ui, self, "glyph-export-format");
            if ui
                .button(format!("Save {}…", self.export_format.label()))
                .clicked()
            {
                self.export_glyph_image(font_index, glyph);
            }
            if let Some(virtual_palette) = virtual_palette {
                if ui.button("Show palette").clicked() {
                    self.palette_mode = PaletteMode::Virtual;
                    self.selected_virtual_palette = virtual_palette;
                    self.tab = Tab::Palettes;
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.zoom, 1.0..=8.0).integer());
        });
        ui.add_space(4.0);

        if let Some(sprite) = sprite.filter(|sprite| sprite.has_visible_pixels()) {
            if let Some(texture) = self.ensure_glyph_texture(ui.ctx(), font_index, glyph, remap) {
                let max_zoom =
                    ((ui.available_width() - 20.0) / sprite.width.max(1) as f32).max(1.0);
                let zoom = self.zoom.min(max_zoom);
                let size = Vec2::new(sprite.width as f32 * zoom, sprite.height as f32 * zoom);
                let area = Vec2::new(
                    ui.available_width().max(size.x + 16.0),
                    (size.y + 16.0).max(80.0),
                );
                let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                let image_rect = Rect::from_center_size(rect.center(), size);
                paint_checkerboard(ui, image_rect.expand(8.0), 8.0);
                egui::Image::from_texture((texture.id(), size))
                    .texture_options(TextureOptions::NEAREST)
                    .paint_at(ui, image_rect);
                ui.painter().rect_stroke(
                    image_rect,
                    0.0,
                    Stroke::new(1.0_f32, Color32::from_gray(110)),
                    StrokeKind::Outside,
                );
                ui.add_space(4.0);
                ui.label(format!(
                    "{} × {} pixels, shown at {:.1}×",
                    sprite.width, sprite.height, zoom
                ));
            }
        } else {
            ui.add_space(8.0);
            ui.label("This glyph is empty or cannot be decoded.");
        }
    }

    fn sprites_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("sprite-inspector")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| self.sprite_inspector(ui));

        egui::CentralPanel::default().show(ui, |ui| self.sprite_grid(ui));
    }

    fn sprite_grid(&mut self, ui: &mut egui::Ui) {
        let gta1 = self.gta1.is_some();
        if self.sty.is_none() && !gta1 {
            ui.heading("No file loaded");
            ui.add_space(8.0);
            ui.label(
                "Open a .sty/.g24/.gry file with the field above, or drag one onto this window.",
            );
            return;
        }

        let total = if gta1 {
            self.gta1.as_ref().map(|g| g.sprite_count()).unwrap_or(0)
        } else {
            self.sty
                .as_ref()
                .map(|sty| sty.sprite_index_count())
                .unwrap_or(0)
        };
        if total == 0 {
            ui.heading("No sprites");
            ui.label("This file has no sprite table.");
            return;
        }

        if self.selected_sprite >= total {
            self.selected_sprite = total - 1;
        }

        ui.horizontal(|ui| {
            ui.heading("Sprites");
            ui.label(format!("{total} total"));
            if !gta1 {
                ui.separator();
                export_format_controls(ui, self);
                ui.separator();
                if ui.button("Export sheet…").clicked() {
                    self.export_sprite_sheet();
                }
            }
        });

        let mut category_filter = self.sprite_category_filter;
        ui.horizontal(|ui| {
            ui.label("Category");
            // GTA2 STY has 6 SPRB categories; GTA1 G24/GRY has 21 sprite types.
            let labels: &[&str] = if gta1 {
                &gta1::GTA1_SPRITE_TYPE_NAMES
            } else {
                &SPRITE_CATEGORY_LABELS
            };
            let selected_label = match category_filter {
                Some(category) => labels.get(category).copied().unwrap_or("?").to_string(),
                None => "All sprites".to_string(),
            };
            egui::ComboBox::from_id_salt("sprite-category-filter")
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut category_filter, None, "All sprites");
                    for (category, label) in labels.iter().enumerate() {
                        ui.selectable_value(&mut category_filter, Some(category), *label);
                    }
                });
            if category_filter.is_some() {
                ui.separator();
                if ui.button("Show all").clicked() {
                    category_filter = None;
                }
            }
        });
        self.sprite_category_filter = category_filter;

        let visible = self.visible_sprite_indices();
        if !visible.is_empty() && !visible.contains(&self.selected_sprite) {
            self.selected_sprite = visible[0];
        }

        ui.label(format!("{} of {total} sprites shown", visible.len()));
        ui.label("Click a sprite to inspect it. Checkerboard = transparency.");
        ui.add_space(4.0);

        if visible.is_empty() {
            ui.label("This category has no sprites.");
            return;
        }

        let columns = ((ui.available_width() / (GLYPH_CELL + 14.0)).floor() as usize).max(1);

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("sprite-grid")
                .num_columns(columns)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (position, index) in visible.iter().enumerate() {
                        if position > 0 && position % columns == 0 {
                            ui.end_row();
                        }
                        self.sprite_cell(ui, *index);
                    }
                });
        });
    }

    fn sprite_cell(&mut self, ui: &mut egui::Ui, index: usize) {
        // (width, height, is_empty) — GTA2 from the SPRX entry, GTA1 from sprite_info.
        let entry = if let Some(gta1) = self.gta1.as_ref() {
            gta1.sprite_info(index)
                .map(|info| (info.width as u16, info.height as u16, info.size == 0))
        } else {
            self.sty
                .as_ref()
                .and_then(|sty| sty.sprite_entry(index))
                .map(|entry| (entry.width, entry.height, entry.is_empty()))
        };

        ui.vertical(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(GLYPH_CELL), Sense::click());
            paint_checkerboard(ui, rect, 7.0);

            match entry {
                Some((width, height, false)) => {
                    if let Some(texture) = self.ensure_sprite_texture(
                        ui.ctx(),
                        index,
                        if index == self.selected_sprite {
                            self.sprite_palette
                        } else {
                            SpritePalette::Own
                        },
                    ) {
                        let scale = fit_scale(
                            width as f32,
                            height as f32,
                            GLYPH_CELL - 8.0,
                            GLYPH_CELL - 8.0,
                        );
                        let size = Vec2::new(width as f32 * scale, height as f32 * scale);
                        let image_rect = Rect::from_center_size(rect.center(), size);
                        egui::Image::from_texture((texture.id(), size))
                            .texture_options(TextureOptions::NEAREST)
                            .paint_at(ui, image_rect);
                    } else {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "transparent",
                            egui::FontId::proportional(9.0),
                            Color32::GRAY,
                        );
                    }
                }
                Some((_, _, true)) => {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "empty",
                        egui::FontId::proportional(10.0),
                        Color32::GRAY,
                    );
                }
                None => {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "?",
                        egui::FontId::proportional(16.0),
                        Color32::GRAY,
                    );
                }
            }

            if self.selected_sprite == index {
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    Stroke::new(2.0_f32, Color32::LIGHT_BLUE),
                    StrokeKind::Inside,
                );
            }

            if response.clicked() {
                self.selected_sprite = index;
            }

            ui.label(RichText::new(index.to_string()).small());
        });
    }

    fn sprite_inspector(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| self.sprite_inspector_inner(ui));
    }

    /// Inspector for a GTA1 G24/GRY sprite.
    fn gta1_sprite_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(gta1) = self.gta1.as_ref() else {
            ui.label("No GTA1 file loaded.");
            return;
        };
        let index = self
            .selected_sprite
            .min(gta1.sprite_count().saturating_sub(1));
        let Some(info) = gta1.sprite_info(index).copied() else {
            ui.label("No sprite selected.");
            return;
        };
        let (category, base) = gta1
            .sprite_type_of(index)
            .map(|(category, base)| (category, base))
            .unwrap_or((usize::MAX, 0));
        let category_name = gta1::GTA1_SPRITE_TYPE_NAMES
            .get(category)
            .copied()
            .unwrap_or("?");

        ui.label(format!("Sprite {index}"));
        ui.add_space(4.0);
        egui::Grid::new("gta1-sprite-metadata")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label("Category");
                ui.monospace(format!(
                    "{category_name} ({}..{})",
                    base,
                    base + gta1.sprite_numbers.get(category).copied().unwrap_or(0) as usize
                ));
                ui.end_row();
                ui.label("Size");
                ui.monospace(format!("{} × {}", info.width, info.height));
                ui.end_row();
                ui.label("Bytes/frame");
                ui.monospace(info.size.to_string());
                ui.end_row();
                ui.label("CLUT");
                ui.monospace(info.clut.to_string());
                ui.end_row();
                ui.label("Page");
                ui.monospace(format!(
                    "{} @ ({}, {})",
                    info.page, info.page_x, info.page_y
                ));
                ui.end_row();
                ui.label("Deltas");
                ui.monospace(info.delta_count.to_string());
                ui.end_row();
            });
        ui.add_space(8.0);

        if let Some(texture) = self.ensure_sprite_texture(ui.ctx(), index, SpritePalette::Own) {
            let size = texture.resolution_vec2() * self.sprite_zoom.max(1.0);
            ui.add(
                egui::Image::from_texture(&texture)
                    .texture_options(TextureOptions::NEAREST)
                    .fit_to_exact_size(size),
            );
        } else {
            ui.label("transparent");
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.sprite_zoom, 1.0..=16.0).logarithmic(true));
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            export_format_controls(ui, self);
            if ui.button("Export image…").clicked() {
                self.export_gta1_sprite_image(index);
            }
        });
    }

    fn export_gta1_sprite_image(&mut self, index: usize) {
        let Some(sprite) = self.gta1.as_ref().and_then(|g| g.decode_sprite(index)) else {
            self.error = Some("This sprite could not be decoded.".to_string());
            return;
        };
        let name = format!("gta1-sprite-{index}.{}", self.export_format.extension());
        let Some(path) = save_image_dialog(&name, "Save sprite image", self.export_format) else {
            return;
        };
        let result = write_image(
            &path,
            sprite.width as u32,
            sprite.height as u32,
            sprite.pixels,
            self.export_format,
        );
        self.report_export(path, result);
    }

    fn sprite_inspector_inner(&mut self, ui: &mut egui::Ui) {
        ui.heading("Sprite inspector");
        ui.add_space(4.0);

        if self.gta1.is_some() {
            self.gta1_sprite_inspector(ui);
            return;
        }

        let metadata = {
            let Some(sty) = self.sty.as_ref() else {
                ui.label("No file loaded.");
                return;
            };
            let index = self.selected_sprite;
            let entry = sty.sprite_entry(index);
            let category = sprite_category(sty, index);
            let car_models = sty.car_models_for_sprite(index);
            let car_details = self
                .car_infos
                .iter()
                .filter(|info| car_models.contains(&info.model))
                .cloned()
                .collect::<Vec<_>>();
            let object_type = sty.object_type_for_sprite(index);
            let object_info = object_type.and_then(|object_type| {
                self.object_infos
                    .iter()
                    .find(|info| info.object_type == object_type)
                    .copied()
            });
            let object_range =
                object_type.and_then(|object_type| sty.object_sprite_range(object_type));
            let available_remaps = if !car_models.is_empty() {
                car_details
                    .iter()
                    .flat_map(|info| info.remaps.iter().copied())
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>()
            } else {
                let category_count = sprite_category_remap_category(category)
                    .and_then(|(index, _)| self.palettes.as_ref().map(|p| p.counts[index]));
                (0..category_count.unwrap_or(0))
                    .map(|remap| remap as u8)
                    .collect()
            };
            let sprite_palette = match self.sprite_palette {
                SpritePalette::Own => SpritePalette::Own,
                SpritePalette::CarRemap(remap) => {
                    if !car_models.is_empty() && available_remaps.contains(&remap) {
                        SpritePalette::CarRemap(remap)
                    } else {
                        SpritePalette::Own
                    }
                }
                palette => {
                    let remap = sprite_palette_remap(palette).unwrap_or(0);
                    let matches_category = sprite_category_remap_category(category)
                        .map(|(index, _)| sprite_palette_category(palette) == Some(index))
                        .unwrap_or(false);
                    if matches_category && (remap as usize) < available_remaps.len() {
                        palette
                    } else {
                        SpritePalette::Own
                    }
                }
            };
            let virtual_palette = self.palettes.as_ref().map(|palettes| match sprite_palette {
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
            });
            let palette_category = virtual_palette
                .and_then(|virtual_palette| {
                    self.palettes
                        .as_ref()
                        .map(|palettes| palettes.palette_category(virtual_palette))
                })
                .unwrap_or(None);
            let physical_palette = virtual_palette.and_then(|virtual_palette| {
                self.palettes
                    .as_ref()
                    .and_then(|palettes| palettes.physical_palette(virtual_palette))
            });
            let sprite = self.palettes.as_ref().and_then(|palettes| {
                sty.parse_sprite_with_palette(palettes, index, sprite_palette)
            });

            (
                index,
                entry,
                category,
                car_models,
                car_details,
                available_remaps.into_iter().collect::<Vec<_>>(),
                object_type,
                object_info,
                object_range,
                sprite_palette,
                virtual_palette,
                palette_category,
                physical_palette,
                sprite,
            )
        };

        let (
            index,
            entry,
            category,
            car_models,
            _car_details,
            _available_remaps,
            object_type,
            object_info,
            object_range,
            sprite_palette,
            virtual_palette,
            palette_category,
            physical_palette,
            sprite,
        ) = metadata;

        self.sprite_palette = sprite_palette;

        ui.label(RichText::new(format!("Sprite {index}")).heading());
        if let Some(category) = category {
            ui.label(format!("Category: {category}"));
        }
        ui.add_space(4.0);

        egui::Grid::new("sprite-metadata")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                if let Some(entry) = entry {
                    ui.label("Size");
                    if entry.is_empty() {
                        ui.monospace("empty slot");
                    } else {
                        ui.monospace(format!("{} × {}", entry.width, entry.height));
                    }
                    ui.end_row();

                    ui.label("SPRG offset");
                    ui.monospace(format!("0x{:X}", entry.data_ptr));
                    ui.end_row();
                } else {
                    ui.label("Entry");
                    ui.monospace("out of range");
                    ui.end_row();
                }

                if let Some(virtual_palette) = virtual_palette {
                    ui.label("Virtual palette");
                    ui.monospace(virtual_palette.to_string());
                    ui.end_row();
                }

                if let Some((category, local_palette)) = palette_category {
                    ui.label("Palette category");
                    ui.monospace(format!("{category} {local_palette}"));
                    ui.end_row();
                }

                if let Some(physical_palette) = physical_palette {
                    ui.label("Physical palette");
                    ui.monospace(physical_palette.to_string());
                    ui.end_row();
                }
            });

        if !car_models.is_empty() {
            ui.add_space(6.0);
            ui.strong("Car link");
            egui::Grid::new("sprite-car-link")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Models");
                    ui.monospace(
                        car_models
                            .iter()
                            .map(|model| car_model_label(*model))
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                    ui.end_row();
                });

            if let Some((vehicle_index, _)) = self
                .car_infos
                .iter()
                .enumerate()
                .find(|(_, info)| car_models.contains(&info.model))
            {
                if ui.button("Open vehicle").clicked() {
                    self.selected_vehicle = vehicle_index;
                    if let Some(info) = self.car_infos.get(vehicle_index) {
                        let model = info.model;
                        self.selected_sprite = self
                            .sty
                            .as_ref()
                            .and_then(|sty| sty.car_sprite_index(model))
                            .unwrap_or(self.selected_sprite);
                    }
                    self.sprite_palette = SpritePalette::Own;
                    self.tab = Tab::Vehicles;
                }
            }
        }

        let shared_remap_category = sprite_category_remap_category(category);
        if let Some((count_index, label)) = shared_remap_category {
            if let Some(palettes) = &self.palettes {
                let count = palettes.counts[count_index];
                if count > 0 {
                    let base = palettes.bases[count_index];
                    ui.add_space(6.0);
                    ui.strong(format!("{label} remaps"));
                    ui.horizontal_wrapped(|ui| {
                        let own_virtual_palette = palettes.sprite_virtual_palette(index);
                        let own_colour = palette_preview_colour(palettes, own_virtual_palette);
                        let own_selected = sprite_palette == SpritePalette::Own;
                        let own_button = egui::Button::new(
                            RichText::new("Original").color(text_colour_for(own_colour)),
                        )
                        .small()
                        .fill(own_colour)
                        .stroke(if own_selected {
                            Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                        } else {
                            Stroke::NONE
                        });
                        if ui.add(own_button).clicked() {
                            self.sprite_palette = SpritePalette::Own;
                        }

                        for remap in 0..count {
                            let virtual_palette = base.wrapping_add(remap);
                            let colour = palette_preview_colour(palettes, virtual_palette);
                            let palette = remap_palette(count_index, remap as u8);
                            let selected = sprite_palette == palette;
                            let button = egui::Button::new(
                                RichText::new(remap.to_string()).color(text_colour_for(colour)),
                            )
                            .small()
                            .fill(colour)
                            .stroke(if selected {
                                Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                            } else {
                                Stroke::NONE
                            });
                            if ui.add(button).clicked() {
                                self.sprite_palette = palette;
                            }
                        }
                    });
                }
            }
        }

        if let Some(object_type) = object_type {
            ui.add_space(6.0);
            ui.strong("Object link");
            egui::Grid::new("object-link")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Object type");
                    ui.monospace(object_type.to_string());
                    ui.end_row();

                    if let Some(info) = object_info {
                        ui.label("Sprite count");
                        ui.monospace(info.sprites.to_string());
                        ui.end_row();
                    }

                    if let Some((start, count)) = object_range {
                        ui.label("Sprite range");
                        if count == 0 {
                            ui.monospace("none");
                        } else {
                            ui.monospace(format!("{start}–{}", start + count - 1));
                        }
                        ui.end_row();
                    }
                });
        }

        ui.horizontal(|ui| {
            export_format_selector(ui, self, "sprite-export-format");
            if ui
                .button(format!("Save {}…", self.export_format.label()))
                .clicked()
            {
                self.export_sprite_image(index, self.sprite_palette);
            }
            if let Some(virtual_palette) = virtual_palette {
                if ui.button("Show palette").clicked() {
                    self.palette_mode = PaletteMode::Virtual;
                    self.selected_virtual_palette = virtual_palette;
                    self.tab = Tab::Palettes;
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.sprite_zoom, 1.0..=8.0).integer());
        });
        ui.add_space(4.0);

        if let Some(sprite) = sprite.filter(|sprite| sprite.has_visible_pixels()) {
            if let Some(texture) = self.ensure_sprite_texture(ui.ctx(), index, self.sprite_palette)
            {
                let max_zoom =
                    ((ui.available_width() - 20.0) / sprite.width.max(1) as f32).max(1.0);
                let zoom = self.sprite_zoom.min(max_zoom);
                let size = Vec2::new(sprite.width as f32 * zoom, sprite.height as f32 * zoom);
                let area = Vec2::new(
                    ui.available_width().max(size.x + 16.0),
                    (size.y + 16.0).max(80.0),
                );
                let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                let image_rect = Rect::from_center_size(rect.center(), size);
                paint_checkerboard(ui, image_rect.expand(8.0), 8.0);
                egui::Image::from_texture((texture.id(), size))
                    .texture_options(TextureOptions::NEAREST)
                    .paint_at(ui, image_rect);
                ui.painter().rect_stroke(
                    image_rect,
                    0.0,
                    Stroke::new(1.0_f32, Color32::from_gray(110)),
                    StrokeKind::Outside,
                );
                ui.add_space(4.0);
                ui.label(format!(
                    "{} × {} pixels, shown at {:.1}×",
                    sprite.width, sprite.height, zoom
                ));
            }
        } else {
            ui.add_space(8.0);
            ui.label("This sprite is empty or cannot be decoded.");
        }
    }

    fn vehicles_tab(&mut self, ui: &mut egui::Ui) {
        if self.gta1.is_some() {
            self.gta1_vehicles_tab(ui);
            return;
        }
        egui::Panel::left("vehicle-list")
            .resizable(true)
            .default_size(230.0)
            .show(ui, |ui| self.vehicle_list(ui));

        egui::Panel::right("vehicle-inspector")
            .resizable(true)
            .default_size(360.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.vehicle_inspector(ui));
            });

        egui::CentralPanel::default().show(ui, |ui| self.vehicle_preview(ui));
    }

    /// Vehicles tab for a GTA1 G24/GRY file: cars from `car_info`, each with
    /// its sprite (category base + spr_num).
    fn gta1_vehicles_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("gta1-vehicle-list")
            .resizable(true)
            .default_size(260.0)
            .show(ui, |ui| self.gta1_vehicle_list(ui));

        egui::Panel::right("gta1-vehicle-inspector")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.gta1_vehicle_inspector(ui));
            });

        egui::CentralPanel::default().show(ui, |ui| self.gta1_vehicle_preview(ui));
    }

    fn gta1_vehicle_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Vehicles");
        ui.add_space(4.0);
        let Some(gta1) = self.gta1.as_ref() else {
            ui.label("No GTA1 file loaded.");
            return;
        };
        if gta1.car_count() == 0 {
            ui.label("This file has no car-info section.");
            return;
        }
        ui.label(format!("{} cars", gta1.car_count()));
        ui.separator();
        if self.selected_vehicle >= gta1.car_count() {
            self.selected_vehicle = gta1.car_count() - 1;
        }
        let scroll_to_selected = self.vehicle_scroll_to_selected;
        let mut selected = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for index in 0..gta1.car_count() {
                let car = &gta1.cars[index];
                let is_selected = self.selected_vehicle == index;
                let sprite = gta1
                    .car_sprite_index(index)
                    .map(|sprite| format!("sprite {sprite}"))
                    .unwrap_or_else(|| "no sprite".to_string());
                let response = selectable_list_row(ui, is_selected, &car.label(), &sprite);
                if is_selected && scroll_to_selected {
                    response.scroll_to_me(Some(egui::Align::Center));
                }
                if response.clicked() {
                    selected = Some(index);
                }
            }
        });
        if scroll_to_selected {
            self.vehicle_scroll_to_selected = false;
        }
        if let Some(index) = selected {
            self.selected_vehicle = index;
            if let Some(gta1) = self.gta1.as_ref() {
                if let Some(sprite) = gta1.car_sprite_index(index) {
                    self.selected_sprite = sprite;
                }
            }
        }
    }

    fn gta1_vehicle_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(gta1) = self.gta1.as_ref() else {
            return;
        };
        let Some(car) = gta1.car(self.selected_vehicle).cloned() else {
            ui.label("No car selected.");
            return;
        };
        let sprite_index = gta1.car_sprite_index(self.selected_vehicle);

        ui.heading(car.label());
        ui.add_space(4.0);
        egui::Grid::new("gta1-vehicle-metadata")
            .num_columns(4)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label("Entry ID");
                ui.monospace(self.selected_vehicle.to_string());
                ui.label("Model ID");
                ui.monospace(car.model.to_string());
                ui.end_row();
                ui.label("Vtype");
                ui.monospace(format!(
                    "{} ({})",
                    gta1::gta1_vtype_name(car.vtype),
                    car.vtype
                ));
                ui.label("Spr num");
                ui.monospace(car.spr_num.to_string());
                ui.end_row();
                ui.label("Sprite ID");
                match sprite_index {
                    Some(sprite) => ui.monospace(format!("{sprite}")),
                    None => ui.monospace("none"),
                };
                ui.label("Dimensions");
                ui.monospace(format!("{} × {} × {}", car.width, car.height, car.depth));
                ui.end_row();
                ui.label("Weight");
                ui.monospace(car.weight.to_string());
                ui.label("Value (cranes)");
                ui.monospace(format!("{:?}", car.value));
                ui.end_row();
                ui.label("Max speed");
                ui.monospace(car.max_speed.to_string());
                ui.label("Min speed");
                ui.monospace(car.min_speed.to_string());
                ui.end_row();
                ui.label("Acceleration");
                ui.monospace(car.acceleration.to_string());
                ui.label("Braking");
                ui.monospace(car.braking.to_string());
                ui.end_row();
                ui.label("Grip");
                ui.monospace(car.grip.to_string());
                ui.label("Handling");
                ui.monospace(car.handling.to_string());
                ui.end_row();
                ui.label("Turning");
                ui.monospace(car.turning.to_string());
                ui.label("Damagable");
                ui.monospace(car.damagable.to_string());
                ui.end_row();
                ui.label("Centre of mass");
                ui.monospace(format!("({}, {})", car.cx, car.cy));
                ui.label("Doors");
                ui.monospace(car.doors.len().to_string());
                ui.end_row();
            });
        if !car.doors.is_empty() {
            ui.add_space(6.0);
            ui.label("Door positions (rpy, rpx, object, delta):");
            for door in &car.doors {
                ui.monospace(format!(
                    "({}, {}, {}, {})",
                    door.rpy, door.rpx, door.object, door.delta
                ));
            }
        }
    }

    fn gta1_vehicle_preview(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::both().show(ui, |ui| {
            ui.heading("Vehicle preview");
            ui.add_space(4.0);
            let Some(gta1) = self.gta1.as_ref() else {
                return;
            };
            let Some(car) = gta1.car(self.selected_vehicle) else {
                ui.label("No car selected.");
                return;
            };
            ui.label(format!("Selected: {}", car.label()));
            ui.horizontal(|ui| {
                ui.label("Zoom");
                ui.add(egui::Slider::new(&mut self.vehicle_zoom, 1.0..=16.0).logarithmic(true));
            });
            ui.add_space(6.0);
            match gta1.car_sprite_index(self.selected_vehicle) {
                Some(sprite_index) => {
                    ui.label(format!("Sprite {sprite_index}"));
                    if let Some(texture) =
                        self.ensure_sprite_texture(ui.ctx(), sprite_index, SpritePalette::Own)
                    {
                        let size = texture.resolution_vec2() * self.vehicle_zoom.max(1.0);
                        ui.add(
                            egui::Image::from_texture(&texture)
                                .texture_options(TextureOptions::NEAREST)
                                .fit_to_exact_size(size),
                        );
                    } else {
                        ui.label("Sprite has no visible pixels.");
                    }
                }
                None => {
                    ui.label("This car has no sprite (unknown vtype).");
                }
            }
        });
    }

    fn vehicle_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Vehicles");
        ui.add_space(4.0);

        if self.sty.is_none() {
            ui.label("No file loaded.");
            return;
        }
        if self.car_infos.is_empty() {
            ui.label("This file has no CARI car-info section.");
            return;
        }

        if self.selected_vehicle >= self.car_infos.len() {
            self.selected_vehicle = self.car_infos.len() - 1;
        }

        let recycled = self.vehicle_recycled_flags();
        let visible = self.visible_vehicle_indices(&recycled);

        ui.label(format!(
            "{} CARI records  •  {} recycled",
            self.car_infos.len(),
            recycled.iter().filter(|value| **value).count()
        ));
        ui.horizontal(|ui| {
            ui.label("Show");
            egui::ComboBox::from_id_salt("vehicle-filter")
                .selected_text(self.vehicle_filter.label())
                .show_ui(ui, |ui| {
                    for filter in [
                        VehicleFilter::All,
                        VehicleFilter::Recycled,
                        VehicleFilter::NotRecycled,
                    ] {
                        ui.selectable_value(&mut self.vehicle_filter, filter, filter.label());
                    }
                });
        });
        ui.small(format!(
            "{} of {} shown",
            visible.len(),
            self.car_infos.len()
        ));
        ui.separator();

        if !visible.contains(&self.selected_vehicle) {
            if let Some(index) = visible.first() {
                self.select_vehicle(*index);
                self.vehicle_scroll_to_selected = true;
            }
        }

        let mut selected = None;
        let scroll_to_selected = self.vehicle_scroll_to_selected;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for index in visible {
                let info = &self.car_infos[index];
                let selected_vehicle = self.selected_vehicle == index;
                let response = selectable_list_row(
                    ui,
                    selected_vehicle,
                    &car_model_label(info.model),
                    &format!("sprite {}", info.sprite),
                );
                let clicked = response.clicked();
                if recycled[index] {
                    response
                        .clone()
                        .on_hover_text("Recycled: appears in singleplayer traffic");
                }
                if selected_vehicle && scroll_to_selected {
                    response.scroll_to_me(Some(egui::Align::Center));
                }
                if clicked {
                    selected = Some(index);
                }
            }
        });
        if scroll_to_selected {
            self.vehicle_scroll_to_selected = false;
        }

        if let Some(index) = selected {
            self.select_vehicle(index);
        }
    }

    /// Whether each vehicle of the list is listed for recycling.
    fn vehicle_recycled_flags(&self) -> Vec<bool> {
        let Some(sty) = self.sty.as_ref() else {
            return Vec::new();
        };
        let recycled = sty.recycled_car_models();
        self.car_infos
            .iter()
            .map(|info| recycled.contains(&info.model))
            .collect()
    }

    /// The vehicle indices that pass the current recycling filter.
    fn visible_vehicle_indices(&self, recycled: &[bool]) -> Vec<usize> {
        (0..self.car_infos.len())
            .filter(|index| {
                self.vehicle_filter
                    .matches(recycled.get(*index).copied().unwrap_or(false))
            })
            .collect()
    }

    fn vehicle_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(metadata) = self.vehicle_metadata() else {
            return;
        };
        let VehicleMetadata {
            info,
            sprite_index,
            recycled,
            available_remaps,
            sprite_palette,
            virtual_palette,
            palette_category,
            physical_palette,
        } = metadata;

        ui.heading(car_model_label(info.model));
        ui.add_space(4.0);

        let vehicle_entry = sprite_index.and_then(|sprite_index| {
            self.sty
                .as_ref()
                .and_then(|sty| sty.sprite_entry(sprite_index))
        });

        egui::Grid::new("vehicle-metadata")
            .num_columns(4)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label("Entry ID");
                ui.monospace(self.selected_vehicle.to_string());

                ui.label("Model ID");
                ui.monospace(info.model.to_string());

                ui.label("Sprite size");
                match vehicle_entry {
                    Some(entry) => ui.monospace(format!("{} × {}", entry.width, entry.height)),
                    None => ui.monospace("unknown"),
                };
                ui.end_row();

                ui.label("Sprite ID");
                match sprite_index {
                    Some(sprite_index) => {
                        ui.monospace(format!("car/{} (global {sprite_index})", info.sprite))
                    }
                    None => ui.monospace(format!("car/{}", info.sprite)),
                };

                ui.label("Turret sprite");
                match car_turret(info.model) {
                    Some(turret) => {
                        let global = self
                            .sty
                            .as_ref()
                            .and_then(|sty| sty.code_object_sprite_index(turret.object_id));
                        ui.monospace(match global {
                            Some(global) => {
                                format!("code_obj/{} (global {global})", turret.object_id)
                            }
                            None => format!("code_obj/{}", turret.object_id),
                        });
                    }
                    None => {
                        ui.monospace("none");
                    }
                };
                ui.end_row();

                {
                    ui.label("Recycled");
                    ui.monospace(if recycled { "yes" } else { "no" });

                    ui.label("Collision");
                    ui.monospace(format!(
                        "{} × {}",
                        info.collision_width, info.collision_height
                    ));
                }
                ui.end_row();

                ui.label("Rating");
                ui.monospace(car_rating_label(info.rating));

                ui.label("Wheel offsets");
                ui.monospace(format!(
                    "front {}, rear {}",
                    info.front_wheel_offset, info.rear_wheel_offset
                ));
                ui.end_row();

                ui.label("Passengers");
                ui.monospace(info.passengers.to_string());

                ui.label("Window offsets");
                ui.monospace(format!(
                    "front {}, rear {}",
                    info.front_window_offset, info.rear_window_offset
                ));
                ui.end_row();

                ui.label("Wreck");
                ui.monospace(info.wreck.to_string());

                if let Some(virtual_palette) = virtual_palette {
                    ui.label("Virtual palette");
                    ui.monospace(virtual_palette.to_string());
                }
                ui.end_row();

                if let Some((category, local_palette)) = palette_category {
                    ui.label("Palette category");
                    ui.monospace(format!("{category} {local_palette}"));

                    if let Some(physical_palette) = physical_palette {
                        ui.label("Physical palette");
                        ui.monospace(physical_palette.to_string());
                    }
                    ui.end_row();
                }
            });

        ui.separator();
        ui.horizontal(|ui| {
            let turret = car_turret(info.model);
            ui.add_enabled(
                turret.is_some(),
                egui::Checkbox::new(&mut self.vehicle_show_turret, "Show turret"),
            )
            .on_hover_text(if turret.is_some() {
                "Overlay the vehicle's known turret sprite."
            } else {
                "This model has no known turret sprite."
            });
            ui.checkbox(&mut self.vehicle_show_hitbox, "Show hitbox")
                .on_hover_text(
                    "Overlay the collision box, wheel and window boxes, and door positions.",
                );
        });

        ui.separator();
        if let Some(palettes) = &self.palettes {
            ui.horizontal_wrapped(|ui| {
                if let Some(sprite_index) = sprite_index {
                    let own_virtual_palette = palettes.sprite_virtual_palette(sprite_index);
                    let own_colour = palette_preview_colour(palettes, own_virtual_palette);
                    let own_selected = sprite_palette == SpritePalette::Own;
                    let own_button = egui::Button::new(
                        RichText::new("Original").color(text_colour_for(own_colour)),
                    )
                    .small()
                    .fill(own_colour)
                    .stroke(if own_selected {
                        Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                    } else {
                        Stroke::NONE
                    });
                    if ui.add(own_button).clicked() {
                        self.sprite_palette = SpritePalette::Own;
                    }
                }

                for remap in available_remaps {
                    let virtual_palette = palettes.car_remap_virtual_palette(remap);
                    let colour = palette_preview_colour(palettes, virtual_palette);
                    let selected = sprite_palette == SpritePalette::CarRemap(remap);
                    let button = egui::Button::new(
                        RichText::new(remap.to_string()).color(text_colour_for(colour)),
                    )
                    .small()
                    .fill(colour)
                    .stroke(if selected {
                        Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                    } else {
                        Stroke::NONE
                    });
                    if ui.add(button).clicked() {
                        self.sprite_palette = SpritePalette::CarRemap(remap);
                    }
                }
            });
        }

        let delta_count = self
            .sty
            .as_ref()
            .map(|sty| sty.car_delta_count(info.sprite.into()))
            .unwrap_or(0);
        ui.separator();
        ui.strong(format!("Deltas ({delta_count})"));
        ui.horizontal_wrapped(|ui| {
            let default_selected = self.vehicle_deltas.is_empty();
            let default_button = egui::Button::new("Default")
                .small()
                .stroke(if default_selected {
                    Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                } else {
                    Stroke::NONE
                });
            if ui.add(default_button).clicked() {
                self.vehicle_deltas.clear();
            }

            for delta_id in 0..delta_count {
                let selected = self.vehicle_deltas.contains(&delta_id);
                let conflicts = self
                    .vehicle_deltas
                    .iter()
                    .any(|selected| car_deltas_conflict(*selected, delta_id));
                let button = egui::Button::new(format!("{delta_id}: {}", car_delta_use(delta_id)))
                    .small()
                    .stroke(if selected {
                        Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                    } else {
                        Stroke::NONE
                    });
                let mut response = ui.add(button);
                if selected {
                    response = response.on_hover_text("Click to remove this delta");
                } else if conflicts {
                    response =
                        response.on_hover_text("Click to replace the conflicting selected delta");
                }
                if response.clicked() {
                    toggle_vehicle_delta(&mut self.vehicle_deltas, delta_id);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add_enabled(
                !self.vehicle_deltas.is_empty(),
                egui::Checkbox::new(&mut self.vehicle_delta_overlay, "Overlay on car"),
            )
            .on_hover_text(
                "Show the selected deltas on the full vehicle. When off, show only their changed pixels.",
            );
        });

        ui.separator();
        ui.label("Doors");
        if info.doors.is_empty() {
            ui.monospace("none");
        } else {
            for (index, door) in info.doors.iter().enumerate() {
                let mut bus = door.bus();
                ui.horizontal(|ui| {
                    ui.monospace(car_door_label(index, door));
                    ui.add_enabled(
                        false,
                        egui::Checkbox::new(&mut bus, RichText::new("bus").monospace()),
                    )
                    .on_hover_text(
                        "Peds enter through this door by walking straight in rather than by using the sit-down/stand-up animation. The raw CARI X is outside ±64; the game adjusts it by ±64.",
                    );
                });
            }
        }

        ui.separator();
        ui.label("Flags");
        egui::Grid::new("vehicle-flags")
            .num_columns(2)
            .spacing([10.0, 3.0])
            .show(ui, |ui| {
                ui.label("Primary");
                ui.horizontal_wrapped(|ui| {
                    for (bit, name, description) in CAR_INFO_FLAGS {
                        let mut selected = info.info_flags & bit != 0;
                        ui.add_enabled(
                            false,
                            egui::Checkbox::new(&mut selected, RichText::new(name).monospace()),
                        )
                        .on_hover_text(format!("{description} (0x{bit:02X})"));
                    }
                });
                ui.end_row();

                ui.label("Secondary");
                ui.horizontal_wrapped(|ui| {
                    for (bit, name, description) in CAR_INFO_FLAGS_2 {
                        let mut selected = info.info_flags_2 & bit != 0;
                        ui.add_enabled(
                            false,
                            egui::Checkbox::new(&mut selected, RichText::new(name).monospace()),
                        )
                        .on_hover_text(format!("{description} (0x{bit:02X})"));
                    }
                });
                ui.end_row();
            });

        ui.separator();
        ui.horizontal(|ui| {
            export_format_selector(ui, self, "vehicle-export-format");
            if ui
                .button(format!("Save {}…", self.export_format.label()))
                .clicked()
            {
                self.export_vehicle_image();
            }
            if ui.button("Show in Sprites").clicked() {
                self.sprite_category_filter = None;
                self.sprite_palette = SpritePalette::Own;
                if let Some(sprite_index) = sprite_index {
                    self.selected_sprite = sprite_index;
                }
                self.tab = Tab::Sprites;
            }
        });
        ui.add_enabled(
            !self.vehicle_deltas.is_empty(),
            egui::Checkbox::new(&mut self.vehicle_export_deltas_only, "Export deltas only"),
        )
        .on_hover_text(
            "Save only the pixels changed by the selected deltas, without the vehicle body.",
        );
    }

    fn select_vehicle(&mut self, index: usize) {
        if self.car_infos.is_empty() {
            return;
        }
        let index = index.min(self.car_infos.len() - 1);
        self.selected_vehicle = index;
        self.sprite_palette = SpritePalette::Own;
        self.vehicle_deltas.clear();
        self.vehicle_scroll_to_selected = true;
        if let Some(info) = self.car_infos.get(index) {
            let model = info.model;
            self.selected_sprite = self
                .sty
                .as_ref()
                .and_then(|sty| sty.car_sprite_index(model))
                .unwrap_or(self.selected_sprite);
        }
    }

    fn vehicle_metadata(&mut self) -> Option<VehicleMetadata> {
        if self.sty.is_none() || self.car_infos.is_empty() {
            return None;
        }
        if self.selected_vehicle >= self.car_infos.len() {
            self.selected_vehicle = self.car_infos.len() - 1;
        }

        let sty = self.sty.as_ref()?;
        let info = self.car_infos.get(self.selected_vehicle)?.clone();
        let sprite_index = sty.car_sprite_index(info.model);
        let recycled = sty.is_car_recycled(info.model);
        let available_remaps = info.remaps.clone();
        let sprite_palette = match self.sprite_palette {
            SpritePalette::CarRemap(remap) if available_remaps.contains(&remap) => {
                self.sprite_palette
            }
            SpritePalette::Own => self.sprite_palette,
            _ => SpritePalette::Own,
        };
        let virtual_palette = self.palettes.as_ref().map(|palettes| match sprite_palette {
            SpritePalette::Own => palettes.sprite_virtual_palette(sprite_index.unwrap_or(0)),
            SpritePalette::CarRemap(remap) => palettes.car_remap_virtual_palette(remap),
            _ => palettes.sprite_virtual_palette(sprite_index.unwrap_or(0)),
        });
        let palette_category = virtual_palette.and_then(|virtual_palette| {
            self.palettes
                .as_ref()
                .and_then(|palettes| palettes.palette_category(virtual_palette))
        });
        let physical_palette = virtual_palette.and_then(|virtual_palette| {
            self.palettes
                .as_ref()
                .and_then(|palettes| palettes.physical_palette(virtual_palette))
        });

        Some(VehicleMetadata {
            info,
            sprite_index,
            recycled,
            available_remaps,
            sprite_palette,
            virtual_palette,
            palette_category,
            physical_palette,
        })
    }

    fn vehicle_preview(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::both().show(ui, |ui| self.vehicle_preview_inner(ui));
    }

    fn vehicle_preview_inner(&mut self, ui: &mut egui::Ui) {
        ui.heading("Vehicle preview");
        ui.add_space(4.0);

        let Some(metadata) = self.vehicle_metadata() else {
            if self.car_infos.is_empty() {
                ui.label("No CARI vehicle data in this file.");
            }
            return;
        };
        let VehicleMetadata {
            info,
            sprite_index,
            recycled: _,
            available_remaps: _,
            sprite_palette,
            virtual_palette: _,
            palette_category,
            physical_palette: _,
        } = metadata;
        self.sprite_palette = sprite_palette;

        ui.label(format!("Selected: {}", car_model_label(info.model)));
        if let Some((category, local_palette)) = palette_category {
            ui.label(format!("Palette: {category} {local_palette}"));
        }
        if self.vehicle_deltas.is_empty() {
            ui.label("Default vehicle");
        } else {
            let labels = self
                .vehicle_deltas
                .iter()
                .map(|delta_id| format!("{delta_id}: {}", car_delta_use(*delta_id)))
                .collect::<Vec<_>>()
                .join(", ");
            ui.label(format!("Deltas: {labels}"));
            if ui.button("Reset to vehicle").clicked() {
                self.vehicle_deltas.clear();
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.vehicle_zoom, 1.0..=8.0).integer());
        });
        ui.add_space(4.0);

        let Some(sprite_index) = sprite_index else {
            ui.label("This vehicle has no sprite mapping.");
            return;
        };
        let deltas = self.vehicle_deltas.clone();
        let show_vehicle_overlays = deltas.is_empty() || self.vehicle_delta_overlay;
        let sprite = if deltas.is_empty() {
            self.palettes.as_ref().and_then(|palettes| {
                self.sty.as_ref()?.parse_sprite_with_palette(
                    palettes,
                    sprite_index,
                    self.sprite_palette,
                )
            })
        } else {
            self.palettes.as_ref().and_then(|palettes| {
                self.sty.as_ref()?.parse_sprite_with_deltas(
                    palettes,
                    sprite_index,
                    self.sprite_palette,
                    &deltas,
                    self.vehicle_delta_overlay,
                )
            })
        };
        let Some(sprite) = sprite else {
            ui.add_space(8.0);
            ui.label("This vehicle delta is empty or cannot be decoded.");
            return;
        };
        let texture = if deltas.is_empty() {
            self.ensure_sprite_texture(ui.ctx(), sprite_index, self.sprite_palette)
        } else {
            self.ensure_vehicle_delta_texture(
                ui.ctx(),
                sprite_index,
                self.sprite_palette,
                &deltas,
                self.vehicle_delta_overlay,
            )
        };
        let Some(texture) = texture else {
            ui.add_space(8.0);
            ui.label("This vehicle preview is empty or cannot be decoded.");
            return;
        };

        {
            let turret_data = if show_vehicle_overlays {
                self.vehicle_show_turret
                    .then(|| car_turret(info.model))
                    .flatten()
                    .and_then(|turret| {
                        let turret_index = self
                            .sty
                            .as_ref()?
                            .code_object_sprite_index(turret.object_id)?;
                        let turret_entry = self.sty.as_ref()?.sprite_entry(turret_index)?;
                        let texture =
                            self.ensure_sprite_texture(ui.ctx(), turret_index, SpritePalette::Own)?;
                        Some((turret, turret_entry, texture))
                    })
            } else {
                None
            };
            let max_zoom = ((ui.available_width() - 20.0) / sprite.width.max(1) as f32).max(1.0);
            let zoom = self.vehicle_zoom.min(max_zoom);
            let base_size = Vec2::new(sprite.width as f32, sprite.height as f32);
            let mut bounds = Rect::from_min_size(Pos2::ZERO, base_size);
            let turret_rect = turret_data.as_ref().map(|(turret, turret_entry, _)| {
                let turret_size = Vec2::new(turret_entry.width as f32, turret_entry.height as f32);
                let turret_min = Vec2::new(
                    ((base_size.x - turret_size.x) / 2.0 + turret.x_offset as f32).floor(),
                    ((base_size.y - turret_size.y) / 2.0 + turret.y_offset as f32).floor(),
                );
                let rect = Rect::from_min_size(Pos2::new(turret_min.x, turret_min.y), turret_size);
                bounds = bounds.union(rect);
                rect
            });

            let content_size = bounds.size() * zoom;
            let area = Vec2::new(
                ui.available_width().max(content_size.x + 16.0),
                (content_size.y + 16.0).max(120.0),
            );
            let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
            let content_rect = Rect::from_center_size(rect.center(), content_size);
            let to_screen = |point: Pos2| content_rect.min + (point - bounds.min) * zoom;

            paint_checkerboard(ui, content_rect.expand(8.0), 8.0);
            let image_rect = Rect::from_min_size(to_screen(Pos2::ZERO), base_size * zoom);
            egui::Image::from_texture((texture.id(), base_size * zoom))
                .texture_options(TextureOptions::NEAREST)
                .paint_at(ui, image_rect);

            if let Some((turret, _, turret_texture)) = turret_data.as_ref() {
                let turret_rect = turret_rect.expect("turret rect should exist");
                let turret_screen =
                    Rect::from_min_size(to_screen(turret_rect.min), turret_rect.size() * zoom);
                egui::Image::from_texture((turret_texture.id(), turret_screen.size()))
                    .texture_options(TextureOptions::NEAREST)
                    .rotate(turret.rotation, Vec2::splat(0.5))
                    .paint_at(ui, turret_screen);
            }

            ui.painter().rect_stroke(
                image_rect,
                0.0,
                Stroke::new(1.0_f32, Color32::from_gray(110)),
                StrokeKind::Outside,
            );

            if show_vehicle_overlays && self.vehicle_show_hitbox {
                let painter = ui.painter();
                let centre = base_size / 2.0;
                let collision_size =
                    Vec2::new(info.collision_width as f32, info.collision_height as f32);
                let collision_rect = Rect::from_center_size(
                    to_screen(Pos2::new(centre.x, centre.y)),
                    collision_size * zoom,
                );
                painter.rect_stroke(
                    collision_rect,
                    0.0,
                    Stroke::new(zoom.max(1.0), Color32::WHITE),
                    StrokeKind::Inside,
                );

                let overlay_box = |front: i8, rear: i8, colour: Color32| {
                    let height = front as f32 - rear as f32;
                    if height <= 0.0 {
                        return;
                    }
                    let rect = Rect::from_min_size(
                        to_screen(Pos2::new(
                            centre.x - collision_size.x / 2.0,
                            centre.y + rear as f32,
                        )),
                        Vec2::new(collision_size.x * zoom, height * zoom),
                    );
                    painter.rect_stroke(
                        rect,
                        0.0,
                        Stroke::new(zoom.max(1.0), colour),
                        StrokeKind::Inside,
                    );
                };
                overlay_box(
                    info.front_wheel_offset,
                    info.rear_wheel_offset,
                    Color32::from_rgb(255, 136, 136),
                );
                overlay_box(
                    info.front_window_offset,
                    info.rear_window_offset,
                    Color32::from_rgb(136, 136, 255),
                );

                for door in &info.doors {
                    painter.circle_filled(
                        to_screen(Pos2::new(
                            centre.x + door.adjusted_x() as f32,
                            centre.y + door.y as f32,
                        )),
                        3.0 * zoom.max(1.0),
                        Color32::from_rgb(0, 255, 136),
                    );
                }
            }

            ui.add_space(4.0);
        }
    }

    fn tiles_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("tile-inspector")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| self.tile_inspector(ui));

        egui::CentralPanel::default().show(ui, |ui| self.tile_grid(ui));
    }

    fn tile_grid(&mut self, ui: &mut egui::Ui) {
        // GTA1 G24/GRY path: tiles come from the decoded atlas.
        if self.gta1.is_some() {
            return self.gta1_tile_grid(ui);
        }
        // GTA1 FON image-set path (cutscene frames, city icons).
        if self.fon.as_ref().is_some_and(|f| f.is_image_set()) {
            return self.fon_image_grid(ui);
        }
        let Some(sty) = &self.sty else {
            ui.heading("No file loaded");
            ui.add_space(8.0);
            ui.label(
                "Open a .sty or .g24/.gry file with the field above, or drag one onto this window.",
            );
            return;
        };
        let total = sty.tile_count();
        if total == 0 {
            ui.heading("No tiles");
            ui.label("This file has no complete TILE pages. This is normal for fstyle.sty.");
            return;
        }
        if self.selected_tile >= total {
            self.selected_tile = total - 1;
        }

        let has_spec = !sty.spec_groups().is_empty();
        let mut group_counts = [0usize; SPEC_GROUP_COUNT + 2];
        for index in 0..total {
            let group = self.tile_groups.get(index).copied().unwrap_or(0) as usize;
            if let Some(count) = group_counts.get_mut(group) {
                *count += 1;
            }
        }

        let (tile_width, tile_height) = sty.tile_size();
        ui.horizontal(|ui| {
            ui.heading("Tiles");
            ui.label(format!(
                "{total} tiles  •  {tile_width} × {tile_height} pixels each"
            ));
        });

        let mut filter = self.tile_group_filter;
        if has_spec {
            ui.horizontal(|ui| {
                ui.label("Material");
                egui::ComboBox::from_id_salt("tile-group-filter")
                    .selected_text(tile_group_label(filter))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut filter, None, format!("All tiles ({total})"));
                        ui.selectable_value(
                            &mut filter,
                            Some(0),
                            format!("Ungrouped ({})", group_counts[0]),
                        );
                        for offset in 0..SPEC_GROUP_COUNT {
                            let group = SPEC_FIRST_GROUP + offset as u8;
                            ui.selectable_value(
                                &mut filter,
                                Some(group),
                                format!(
                                    "{} ({})",
                                    tile_group_label(Some(group)),
                                    group_counts[group as usize]
                                ),
                            );
                        }
                    });
                if filter.is_some() && ui.button("Clear").clicked() {
                    filter = None;
                }
            });
        } else {
            ui.label("No SPEC surface-group section in this file.");
        }
        self.tile_group_filter = filter;

        let filtered: Vec<usize> = (0..total)
            .filter(|index| {
                self.tile_group_filter
                    .is_none_or(|group| self.tile_groups.get(*index).copied().unwrap_or(0) == group)
            })
            .collect();
        if !filtered.is_empty() && !filtered.contains(&self.selected_tile) {
            self.selected_tile = filtered[0];
        }

        ui.label(format!("{} of {total} tiles shown", filtered.len()));
        ui.label("Click a tile to inspect it and its palette. Checkerboard = transparency.");
        ui.add_space(4.0);

        if filtered.is_empty() {
            ui.label("No tiles match this surface group.");
            return;
        }

        let columns = ((ui.available_width() / (GLYPH_CELL + 14.0)).floor() as usize).max(1);
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("tile-grid")
                .num_columns(columns)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (position, index) in filtered.into_iter().enumerate() {
                        if position > 0 && position % columns == 0 {
                            ui.end_row();
                        }
                        self.tile_cell(ui, index);
                    }
                });
        });
    }

    /// Tile grid for a GTA1 G24/GRY file: slots 0..=255 are side tiles,
    /// 256+ are lid tiles. Slot 0 is transparent (face byte 0 = no face).
    fn gta1_tile_grid(&mut self, ui: &mut egui::Ui) {
        let (total, side, lid) = {
            let Some(gta1) = &self.gta1 else {
                ui.heading("No file loaded");
                return;
            };
            (
                gta1.tile_count(),
                gta1.side_tile_count(),
                gta1.lid_tile_count(),
            )
        };
        if total == 0 {
            ui.heading("No tiles");
            return;
        }
        if self.selected_tile >= total {
            self.selected_tile = total - 1;
        }

        ui.horizontal(|ui| {
            ui.heading("Tiles");
            ui.label(format!(
                "{total} slots  •  64 × 64 pixels each  •  {side} side + {lid} lid file tiles"
            ));
        });
        ui.label("Slots 0–255 = side faces, 256+ = lid (top) faces. Slot 0 is transparent.");
        ui.label("Click a tile to inspect it. Checkerboard = transparency.");
        ui.add_space(4.0);

        let columns = ((ui.available_width() / (GLYPH_CELL + 14.0)).floor() as usize).max(1);
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("gta1-tile-grid")
                .num_columns(columns)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (position, index) in (0..total).enumerate() {
                        if position > 0 && position % columns == 0 {
                            ui.end_row();
                        }
                        self.tile_cell(ui, index);
                    }
                });
        });
    }

    /// Image grid for a GTA1 FON image-set file (cutscene frames, city icons).
    fn fon_image_grid(&mut self, ui: &mut egui::Ui) {
        let (total, width, height) = {
            let Some(fon) = &self.fon else {
                ui.heading("No file loaded");
                return;
            };
            (
                usize::from(fon.entry_count),
                fon.entries.first().map(|e| e.width).unwrap_or(0),
                fon.entry_height,
            )
        };
        if total == 0 {
            ui.heading("No images");
            return;
        }
        if self.selected_tile >= total {
            self.selected_tile = total - 1;
        }

        ui.horizontal(|ui| {
            ui.heading("FON images");
            ui.label(format!(
                "{total} entries  •  {width} × {height} pixels each"
            ));
        });
        ui.label("Click an image to inspect it. Checkerboard = transparency.");
        ui.add_space(4.0);

        let columns = ((ui.available_width() / (GLYPH_CELL + 14.0)).floor() as usize).max(1);
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("fon-image-grid")
                .num_columns(columns)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (position, index) in (0..total).enumerate() {
                        if position > 0 && position % columns == 0 {
                            ui.end_row();
                        }
                        self.tile_cell(ui, index);
                    }
                });
        });
    }

    fn tile_cell(&mut self, ui: &mut egui::Ui, index: usize) {
        ui.vertical(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(GLYPH_CELL), Sense::click());
            paint_checkerboard(ui, rect, 7.0);

            let fon_dims = self
                .fon
                .as_ref()
                .filter(|f| f.is_image_set())
                .and_then(|f| {
                    f.entries
                        .get(index)
                        .map(|e| (f32::from(e.width), f32::from(f.entry_height)))
                })
                .unwrap_or((64.0, 64.0));
            if let Some(texture) = self.ensure_tile_texture(ui.ctx(), index) {
                let (tw, th) = fon_dims;
                let scale = fit_scale(tw, th, GLYPH_CELL - 8.0, GLYPH_CELL - 8.0);
                let size = Vec2::new(tw * scale, th * scale);
                let image_rect = Rect::from_center_size(rect.center(), size);
                egui::Image::from_texture((texture.id(), size))
                    .texture_options(TextureOptions::NEAREST)
                    .paint_at(ui, image_rect);
            } else {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "transparent",
                    egui::FontId::proportional(9.0),
                    Color32::GRAY,
                );
            }

            if self.selected_tile == index {
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    Stroke::new(2.0_f32, Color32::LIGHT_BLUE),
                    StrokeKind::Inside,
                );
            }
            if response.clicked() {
                self.selected_tile = index;
            }
            ui.label(RichText::new(index.to_string()).small());
        });
    }

    fn tile_inspector(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| self.tile_inspector_inner(ui));
    }

    fn tile_inspector_inner(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tile inspector");
        ui.add_space(4.0);

        // GTA1 FON image-set path.
        if self.fon.as_ref().is_some_and(|f| f.is_image_set()) {
            let (total, entry_width, entry_height, index) = {
                let fon = self.fon.as_ref().unwrap();
                let total = usize::from(fon.entry_count);
                let index = self.selected_tile.min(total.saturating_sub(1));
                let (w, h) = fon
                    .entries
                    .get(index)
                    .map(|e| (e.width, fon.entry_height))
                    .unwrap_or((0, 0));
                (total, w, h, index)
            };
            if total > 0 {
                ui.label(RichText::new(format!("Image {index}")).heading());
                ui.add_space(4.0);
                egui::Grid::new("fon-image-metadata")
                    .num_columns(2)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        ui.label("Entries");
                        ui.monospace(total.to_string());
                        ui.end_row();
                        ui.label("Size");
                        ui.monospace(format!("{entry_width} × {entry_height}"));
                        ui.end_row();
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Zoom");
                    ui.add(egui::Slider::new(&mut self.tile_zoom, 1.0..=8.0).integer());
                });
                if let Some(texture) = self.ensure_tile_texture(ui.ctx(), index) {
                    let zoom = self.tile_zoom;
                    let size = Vec2::new(
                        f32::from(entry_width) * zoom,
                        f32::from(entry_height) * zoom,
                    );
                    let area = Vec2::new(
                        ui.available_width().max(size.x + 16.0),
                        (size.y + 16.0).max(80.0),
                    );
                    let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                    let image_rect = Rect::from_center_size(rect.center(), size);
                    paint_checkerboard(ui, image_rect.expand(8.0), 8.0);
                    egui::Image::from_texture((texture.id(), size))
                        .texture_options(TextureOptions::NEAREST)
                        .paint_at(ui, image_rect);
                    ui.painter().rect_stroke(
                        image_rect,
                        0.0,
                        Stroke::new(1.0_f32, Color32::from_gray(110)),
                        StrokeKind::Outside,
                    );
                    ui.add_space(4.0);
                    ui.label(format!(
                        "{entry_width} × {entry_height} pixels, shown at {zoom:.1}×"
                    ));
                }
                ui.separator();
                export_format_selector(ui, self, "fon-image-export-format");
                if ui
                    .button(format!("Save {}…", self.export_format.label()))
                    .clicked()
                {
                    self.export_fon_entry_image(index);
                }
                return;
            }
        }

        // GTA1 G24/GRY path.
        if self.gta1.is_some() {
            let (total, side_count, lid_count, aux_count) = {
                let gta1 = self.gta1.as_ref().unwrap();
                (
                    gta1.tile_count(),
                    gta1.side_tile_count(),
                    gta1.lid_tile_count(),
                    gta1.aux_tile_count(),
                )
            };
            let index = self.selected_tile.min(total.saturating_sub(1));
            let kind_label = if index < 256 { "side" } else { "lid" };
            let face_byte = if index < 256 {
                index as u16
            } else {
                (index - 256) as u16
            };
            ui.label(RichText::new(format!("Tile {index}")).heading());
            ui.add_space(4.0);
            egui::Grid::new("gta1-tile-metadata")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Atlas slot");
                    ui.monospace(index.to_string());
                    ui.end_row();
                    ui.label("Face type");
                    ui.monospace(kind_label.to_string());
                    ui.end_row();
                    ui.label("Face byte");
                    ui.monospace(face_byte.to_string());
                    ui.end_row();
                    ui.label("Size");
                    ui.monospace("64 × 64".to_string());
                    ui.end_row();
                    ui.label("Side tiles");
                    ui.monospace(side_count.to_string());
                    ui.end_row();
                    ui.label("Lid tiles");
                    ui.monospace(lid_count.to_string());
                    ui.end_row();
                    ui.label("Aux tiles");
                    ui.monospace(aux_count.to_string());
                    ui.end_row();
                });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Zoom");
                ui.add(egui::Slider::new(&mut self.tile_zoom, 1.0..=8.0).integer());
            });
            let has_tile = self.gta1.as_ref().is_some_and(|g| g.tile(index).is_some());
            if has_tile {
                if let Some(texture) = self.ensure_tile_texture(ui.ctx(), index) {
                    let zoom = self.tile_zoom;
                    let size = Vec2::splat(64.0 * zoom);
                    let area = Vec2::new(
                        ui.available_width().max(size.x + 16.0),
                        (size.y + 16.0).max(80.0),
                    );
                    let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                    let image_rect = Rect::from_center_size(rect.center(), size);
                    paint_checkerboard(ui, image_rect.expand(8.0), 8.0);
                    egui::Image::from_texture((texture.id(), size))
                        .texture_options(TextureOptions::NEAREST)
                        .paint_at(ui, image_rect);
                    ui.painter().rect_stroke(
                        image_rect,
                        0.0,
                        Stroke::new(1.0_f32, Color32::from_gray(110)),
                        StrokeKind::Outside,
                    );
                    ui.add_space(4.0);
                    ui.label(format!("64 × 64 pixels, shown at {:.1}×", zoom));
                }
            }
            ui.separator();
            export_format_selector(ui, self, "gta1-tile-export-format");
            if ui
                .button(format!("Save {}…", self.export_format.label()))
                .clicked()
            {
                self.export_gta1_tile_image(index);
            }
            return;
        }

        let metadata = {
            let Some(sty) = self.sty.as_ref() else {
                ui.label("No file loaded.");
                return;
            };
            let total = sty.tile_count();
            if total == 0 {
                ui.label("No tile graphics in this file.");
                return;
            }
            let index = self.selected_tile.min(total - 1);
            let surface_group = (!sty.spec_groups().is_empty())
                .then(|| self.tile_groups.get(index).copied().unwrap_or(0));
            let virtual_palette = self
                .palettes
                .as_ref()
                .map(|palettes| palettes.tile_virtual_palette(index));
            let physical_palette = virtual_palette.and_then(|virtual_palette| {
                self.palettes
                    .as_ref()
                    .and_then(|palettes| palettes.physical_palette(virtual_palette))
            });
            let tile = self
                .palettes
                .as_ref()
                .and_then(|palettes| sty.parse_tile(palettes, index));
            let (tile_width, tile_height) = sty.tile_size();
            (
                index,
                total,
                surface_group,
                virtual_palette,
                physical_palette,
                tile,
                tile_width,
                tile_height,
            )
        };

        let (
            index,
            total,
            surface_group,
            virtual_palette,
            physical_palette,
            tile,
            tile_width,
            tile_height,
        ) = metadata;
        ui.label(RichText::new(format!("Tile {index}")).heading());
        ui.add_space(4.0);

        egui::Grid::new("tile-metadata")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label("Tile count");
                ui.monospace(total.to_string());
                ui.end_row();

                ui.label("Size");
                ui.monospace(format!("{tile_width} × {tile_height}"));
                ui.end_row();

                if let Some(group) = surface_group {
                    ui.label("Material");
                    ui.monospace(tile_group_label(Some(group)));
                    ui.end_row();
                }

                ui.label("TILE page");
                ui.monospace((index / 16).to_string());
                ui.end_row();

                ui.label("Position in page");
                ui.monospace(format!("{}, {}", index % 4, (index % 16) / 4));
                ui.end_row();

                ui.label("Source offset");
                ui.monospace(format!("0x{:X}", tile_source_offset(index)));
                ui.end_row();

                if let Some(virtual_palette) = virtual_palette {
                    ui.label("Virtual palette");
                    ui.monospace(virtual_palette.to_string());
                    ui.end_row();
                }
                if let Some(physical_palette) = physical_palette {
                    ui.label("Physical palette");
                    ui.monospace(physical_palette.to_string());
                    ui.end_row();
                }
            });

        ui.horizontal(|ui| {
            export_format_selector(ui, self, "tile-export-format");
            if ui
                .button(format!("Save {}…", self.export_format.label()))
                .clicked()
            {
                self.export_tile_image(index);
            }
            if let Some(virtual_palette) = virtual_palette {
                if ui.button("Show palette").clicked() {
                    self.palette_mode = PaletteMode::Virtual;
                    self.selected_virtual_palette = virtual_palette;
                    self.tab = Tab::Palettes;
                }
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.tile_zoom, 1.0..=8.0).integer());
        });
        ui.add_space(4.0);

        if let Some(tile) = tile.filter(|tile| tile.has_visible_pixels()) {
            if let Some(texture) = self.ensure_tile_texture(ui.ctx(), index) {
                let max_zoom = ((ui.available_width() - 20.0) / tile.width.max(1) as f32).max(1.0);
                let zoom = self.tile_zoom.min(max_zoom);
                let size = Vec2::new(tile.width as f32 * zoom, tile.height as f32 * zoom);
                let area = Vec2::new(
                    ui.available_width().max(size.x + 16.0),
                    (size.y + 16.0).max(80.0),
                );
                let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                let image_rect = Rect::from_center_size(rect.center(), size);
                paint_checkerboard(ui, image_rect.expand(8.0), 8.0);
                egui::Image::from_texture((texture.id(), size))
                    .texture_options(TextureOptions::NEAREST)
                    .paint_at(ui, image_rect);
                ui.painter().rect_stroke(
                    image_rect,
                    0.0,
                    Stroke::new(1.0_f32, Color32::from_gray(110)),
                    StrokeKind::Outside,
                );
                ui.add_space(4.0);
                ui.label(format!(
                    "{tile_width} × {tile_height} pixels, shown at {zoom:.1}×"
                ));
            }
        } else {
            ui.add_space(8.0);
            ui.label("This tile is empty or cannot be decoded.");
        }
    }

    fn palettes_tab(&mut self, ui: &mut egui::Ui) {
        if self.gta1.is_some() {
            self.gta1_palettes_tab(ui);
            return;
        }
        egui::Panel::right("palette-info")
            .resizable(true)
            .default_size(300.0)
            .show(ui, |ui| self.palette_info(ui));

        egui::CentralPanel::default().show(ui, |ui| self.palette_grid(ui));
    }

    /// Palettes tab for a GTA1 G24/GRY file: physical CLUTs (G24, 64 per
    /// 64 KiB page) or the single flat 6-bit palette (GRY).
    fn gta1_palettes_tab(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("gta1-palette-info")
            .resizable(true)
            .default_size(300.0)
            .show(ui, |ui| self.gta1_palette_info(ui));

        egui::CentralPanel::default().show(ui, |ui| self.gta1_palette_grid(ui));
    }

    fn gta1_palette_grid(&mut self, ui: &mut egui::Ui) {
        let Some(gta1) = self.gta1.as_ref() else {
            ui.heading("No GTA1 file loaded");
            return;
        };
        let palette_count = gta1.palette_count();
        if palette_count == 0 {
            ui.heading("No palette data");
            return;
        }

        let mut selected = (self.selected_physical_palette as usize).min(palette_count - 1);
        let referenced = gta1.referenced_palettes();

        ui.heading("Palette browser");
        ui.horizontal(|ui| {
            ui.label("Physical palette");
            ui.add(egui::DragValue::new(&mut selected).range(0..=palette_count - 1));
            ui.label(format!(
                "of {palette_count} ({} page(s) of 64)",
                palette_count.div_ceil(64)
            ));
            if referenced.contains(&(selected as u16)) {
                ui.label(
                    RichText::new("referenced")
                        .small()
                        .color(Color32::from_rgb(120, 200, 120)),
                );
            } else {
                ui.label(RichText::new("unused slot").small().color(Color32::GRAY));
            }
        });
        ui.label("Hover a swatch for its RGB value, or click it to inspect the colour below. Index 0 is transparent in sprites.");
        ui.add_space(4.0);

        let colours: Vec<[u8; 3]> = gta1.palette_rgb(selected as u16);
        ui.horizontal(|ui| {
            ui.strong(format!("Physical palette {selected}"));
            ui.separator();
            export_format_controls(ui, self);
            ui.separator();
            if ui.button("Export PNG…").clicked() {
                self.export_gta1_palette_png(selected as u16);
            }
        });

        self.selected_physical_palette = selected as u16;

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("gta1-palette-swatches")
                .num_columns(16)
                .spacing([3.0, 3.0])
                .show(ui, |ui| {
                    for (index, colour) in colours.iter().enumerate() {
                        if index > 0 && index % 16 == 0 {
                            ui.end_row();
                        }
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        let color = Color32::from_rgb(colour[0], colour[1], colour[2]);
                        ui.painter().rect_filled(rect, 2.0, color);
                        ui.painter().rect_stroke(
                            rect,
                            2.0,
                            Stroke::new(
                                if self.selected_palette_item == Some(index as u8) {
                                    2.0_f32
                                } else {
                                    1.0_f32
                                },
                                if self.selected_palette_item == Some(index as u8) {
                                    Color32::LIGHT_BLUE
                                } else {
                                    Color32::from_gray(70)
                                },
                            ),
                            StrokeKind::Inside,
                        );
                        let brightness = colour[0] as u16 + colour[1] as u16 + colour[2] as u16;
                        let text_colour = if brightness > 380 {
                            Color32::BLACK
                        } else {
                            Color32::WHITE
                        };
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            index.to_string(),
                            egui::FontId::monospace(8.0),
                            text_colour,
                        );
                        let clicked = response.clicked();
                        response.on_hover_text(format!(
                            "#{index:03}  #{:02X}{:02X}{:02X}",
                            colour[0], colour[1], colour[2]
                        ));
                        if clicked {
                            self.selected_palette_item = Some(index as u8);
                        }
                    }
                });

            if let Some(item) = self.selected_palette_item {
                let colour = colours.get(item as usize).copied().unwrap_or([0, 0, 0]);
                ui.add_space(6.0);
                ui.separator();
                ui.strong("Selected palette item");
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.horizontal(|ui| {
                        ui.label("Index");
                        ui.monospace(item.to_string());
                    });
                    ui.horizontal(|ui| {
                        ui.label("Color");
                        ui.monospace(format!("rgb({}, {}, {})", colour[0], colour[1], colour[2]));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Hex");
                        ui.monospace(format!(
                            "#{:02x}{:02x}{:02x}",
                            colour[0], colour[1], colour[2]
                        ));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Palette");
                        ui.monospace(format!("Physical {selected}"));
                    });
                });
            }
        });
    }

    fn gta1_palette_info(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Palette data");
            ui.add_space(4.0);
            let Some(gta1) = self.gta1.as_ref() else {
                ui.label("No GTA1 file loaded.");
                return;
            };
            let palette_count = gta1.palette_count();
            let referenced = gta1.referenced_palettes();
            egui::Grid::new("gta1-palette-info-grid")
                .num_columns(2)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Format");
                    ui.monospace(gta1.kind.label().to_string());
                    ui.end_row();
                    ui.label("Physical palettes");
                    ui.monospace(palette_count.to_string());
                    ui.end_row();
                    ui.label("Pages of 64");
                    ui.monospace(palette_count.div_ceil(64).to_string());
                    ui.end_row();
                    if let Some(g24) = &gta1.g24 {
                        ui.label("Tile CLUTs");
                        ui.monospace(g24.tile_clut_count().to_string());
                        ui.end_row();
                        ui.label("Sprite CLUTs");
                        ui.monospace(
                            (g24.header.sprite_clut_size as usize / PALETTE_BYTES_G24).to_string(),
                        );
                        ui.end_row();
                        ui.label("Car remap CLUTs");
                        ui.monospace(
                            (g24.header.newcar_clut_size as usize / PALETTE_BYTES_G24).to_string(),
                        );
                        ui.end_row();
                        ui.label("Font CLUTs");
                        ui.monospace(
                            (g24.header.font_clut_size as usize / PALETTE_BYTES_G24).to_string(),
                        );
                        ui.end_row();
                    }
                    if gta1.remap_table_count() > 0 {
                        ui.label("Remap tables");
                        ui.monospace(gta1.remap_table_count().to_string());
                        ui.end_row();
                    }
                    ui.label("Referenced palettes");
                    ui.monospace(referenced.len().to_string());
                    ui.end_row();
                });

            ui.add_space(6.0);
            ui.separator();
            ui.heading("Palette usage");
            let current = (self.selected_physical_palette as usize).min(palette_count - 1) as u16;
            ui.strong(format!("Palette ID: {current}"));
            if let Some(g24) = &gta1.g24 {
                let tile_cluts = g24.tile_clut_count();
                let sprite_cluts = g24.header.sprite_clut_size as usize / PALETTE_BYTES_G24;
                let tile_refs = g24
                    .palette_indices
                    .iter()
                    .take(tile_cluts)
                    .filter(|&&p| p == current)
                    .count();
                let sprite_refs: Vec<u16> = (0..sprite_cluts)
                    .filter(|&i| g24.palette_indices.get(tile_cluts + i) == Some(&current))
                    .map(|i| i as u16)
                    .collect();
                ui.label(format!("Tile CLUT references: {tile_refs}"));
                if sprite_refs.is_empty() {
                    ui.label("No sprite CLUT uses this palette.");
                } else {
                    ui.label(format!("Sprite CLUTs: {}", ranges_text(&sprite_refs)));
                }
            } else {
                ui.label("GRY uses the single flat palette for all sprites and tiles.");
            }

            ui.add_space(6.0);
            ui.separator();
            ui.heading("Physical palettes");
            ui.label("Button colour is the average of the palette colours.");
            ui.add_space(4.0);
            let pages = palette_count.div_ceil(64);
            let mut clicked = None;
            for page in 0..pages {
                let start = page * 64;
                let end = (start + 64).min(palette_count);
                ui.label(RichText::new(format!("Page {page}")).strong());
                ui.horizontal_wrapped(|ui| {
                    for physical in start..end {
                        let physical = physical as u16;
                        let colours = gta1.palette_rgb(physical);
                        let average = average_colour(&colours);
                        let selected = self.selected_physical_palette == physical;
                        let is_referenced = referenced.contains(&physical);
                        let text = if is_referenced {
                            RichText::new(physical.to_string())
                                .color(text_colour_for(average))
                                .monospace()
                        } else {
                            RichText::new(physical.to_string())
                                .color(Color32::GRAY)
                                .monospace()
                        };
                        let button = egui::Button::new(text)
                            .small()
                            .fill(average)
                            .stroke(if selected {
                                Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                            } else {
                                Stroke::NONE
                            });
                        let response = ui.add(button);
                        if response.clicked() {
                            clicked = Some(physical);
                        }
                        response.on_hover_text(format!(
                            "Physical palette {physical} (page {page})\nAverage colour: #{:02x}{:02x}{:02x}\n{}",
                            average.r(),
                            average.g(),
                            average.b(),
                            if is_referenced {
                                "Referenced by the palette-index table"
                            } else {
                                "Not referenced (unused slot)"
                            }
                        ));
                    }
                });
            }
            if let Some(physical) = clicked {
                self.selected_physical_palette = physical;
                self.selected_palette_item = None;
            }
        });
    }

    fn export_gta1_palette_png(&mut self, palette: u16) {
        let Some(gta1) = self.gta1.as_ref() else {
            return;
        };
        let colours = gta1.palette_rgb(palette);
        let name = format!("gta1-palette-{palette}.{}", self.export_format.extension());
        let Some(path) = save_image_dialog(&name, "Export palette", self.export_format) else {
            return;
        };
        let (width, height, pixels) = palette_png(&colours);
        let result = write_image(&path, width, height, pixels, self.export_format);
        self.report_export(path, result);
    }

    fn palette_grid(&mut self, ui: &mut egui::Ui) {
        let Some(palettes) = self.palettes.as_ref() else {
            ui.heading("No palette data");
            ui.add_space(8.0);
            ui.label("This file has no PALB/PALX/PPAL palette sections.");
            return;
        };

        let virtual_count = palettes.phys_palette.len();
        let physical_count = palettes.physical_palette_count();
        if virtual_count == 0 || physical_count == 0 {
            ui.heading("No palette data");
            return;
        }

        let previous_mode = self.palette_mode;
        let previous_virtual = self.selected_virtual_palette;
        let previous_physical = self.selected_physical_palette;

        let mut mode = self.palette_mode;
        let mut virtual_selected = self
            .selected_virtual_palette
            .min(virtual_count.saturating_sub(1) as u16);
        let mut physical_selected = self
            .selected_physical_palette
            .min(physical_count.saturating_sub(1) as u16);
        let mut export_requested = false;

        ui.heading("Palette browser");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut mode, PaletteMode::Virtual, "Virtual");
            ui.selectable_value(&mut mode, PaletteMode::Physical, "Physical");
            ui.separator();
            match mode {
                PaletteMode::Virtual => {
                    ui.label("Virtual palette");
                    ui.add(
                        egui::DragValue::new(&mut virtual_selected)
                            .range(0..=virtual_count.saturating_sub(1) as u16),
                    );
                    if let Some(physical) = palettes.physical_palette(virtual_selected) {
                        ui.label(format!("→ physical {physical}"));
                    } else {
                        ui.label("→ unmapped");
                    }
                    if let Some((category, local_palette)) =
                        palettes.palette_category(virtual_selected)
                    {
                        ui.label(format!("• {category} {local_palette}"));
                    }
                }
                PaletteMode::Physical => {
                    ui.label("Physical palette");
                    ui.add(
                        egui::DragValue::new(&mut physical_selected)
                            .range(0..=physical_count.saturating_sub(1) as u16),
                    );
                    ui.label(format!("of {} pages", physical_count.div_ceil(64)));
                }
            }
        });
        ui.label("Hover a swatch for its RGB value, or click it to inspect the colour below. Index 0 is transparent in sprites.");
        ui.add_space(4.0);

        let colours: Vec<[u8; 3]> = match mode {
            PaletteMode::Virtual => palettes.rgb_palette(virtual_selected).into_iter().collect(),
            PaletteMode::Physical => (0..256)
                .map(|index| palettes.colour(physical_selected, index))
                .collect(),
        };
        let title = match mode {
            PaletteMode::Virtual => format!("Virtual palette {virtual_selected}"),
            PaletteMode::Physical => format!("Physical palette {physical_selected}"),
        };
        ui.horizontal(|ui| {
            ui.strong(title);
            ui.separator();
            if ui.button("Export PNG…").clicked() {
                export_requested = true;
            }
        });

        if previous_mode != mode
            || previous_virtual != virtual_selected
            || previous_physical != physical_selected
        {
            self.selected_palette_item = None;
        }
        self.palette_mode = mode;
        self.selected_virtual_palette = virtual_selected;
        self.selected_physical_palette = physical_selected;

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("palette-swatches")
                .num_columns(16)
                .spacing([3.0, 3.0])
                .show(ui, |ui| {
                    for (index, colour) in colours.iter().enumerate() {
                        if index > 0 && index % 16 == 0 {
                            ui.end_row();
                        }
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        let color = Color32::from_rgb(colour[0], colour[1], colour[2]);
                        ui.painter().rect_filled(rect, 2.0, color);
                        ui.painter().rect_stroke(
                            rect,
                            2.0,
                            Stroke::new(
                                if self.selected_palette_item == Some(index as u8) {
                                    2.0_f32
                                } else {
                                    1.0_f32
                                },
                                if self.selected_palette_item == Some(index as u8) {
                                    Color32::LIGHT_BLUE
                                } else {
                                    Color32::from_gray(70)
                                },
                            ),
                            StrokeKind::Inside,
                        );
                        let brightness = colour[0] as u16 + colour[1] as u16 + colour[2] as u16;
                        let text_colour = if brightness > 380 {
                            Color32::BLACK
                        } else {
                            Color32::WHITE
                        };
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            index.to_string(),
                            egui::FontId::monospace(8.0),
                            text_colour,
                        );
                        let clicked = response.clicked();
                        response.on_hover_text(format!(
                            "#{index:03}  #{:02X}{:02X}{:02X}",
                            colour[0], colour[1], colour[2]
                        ));
                        if clicked {
                            self.selected_palette_item = Some(index as u8);
                        }
                    }
                });

            if let Some(item) = self.selected_palette_item {
                let colour = colours.get(item as usize).copied().unwrap_or([0, 0, 0]);
                ui.add_space(6.0);
                ui.separator();
                ui.strong("Selected palette item");
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.horizontal(|ui| {
                        ui.label("Index");
                        ui.monospace(item.to_string());
                    });
                    ui.horizontal(|ui| {
                        ui.label("Color");
                        ui.monospace(format!(
                            "rgba({}, {}, {}, 255)",
                            colour[0], colour[1], colour[2]
                        ));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Hex");
                        ui.monospace(format!(
                            "#{:02x}{:02x}{:02x}{:02x}",
                            colour[0], colour[1], colour[2], 255
                        ));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Palette");
                        ui.monospace(match mode {
                            PaletteMode::Virtual => format!("Virtual {virtual_selected}"),
                            PaletteMode::Physical => format!("Physical {physical_selected}"),
                        });
                    });
                });
            }
        });

        if export_requested {
            self.export_palette_png();
        }
    }

    fn palette_info(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| self.palette_info_inner(ui));
    }

    fn palette_info_inner(&mut self, ui: &mut egui::Ui) {
        ui.heading("Palette data");
        ui.add_space(4.0);

        let Some(palettes) = &self.palettes else {
            ui.label("No PALB/PALX/PPAL palette data.");
            return;
        };

        egui::Grid::new("palette-info-grid")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label("PALB counts");
                ui.monospace(format!("{:?}", palettes.counts));
                ui.end_row();

                ui.label("Cumulative bases");
                ui.monospace(format!("{:?}", palettes.bases));
                ui.end_row();

                ui.label("PALX mappings");
                ui.monospace(palettes.phys_palette.len().to_string());
                ui.end_row();

                ui.label("Physical palettes");
                ui.monospace(palettes.physical_palette_count().to_string());
                ui.end_row();
            });

        let mut used: Vec<u16> = palettes.phys_palette.to_vec();
        used.sort_unstable();
        used.dedup();

        let physical_count = palettes.physical_palette_count();
        let pages = physical_count.div_ceil(64);

        ui.add_space(6.0);
        ui.separator();
        ui.heading("Palette usage");
        let current_physical = if self.palette_mode == PaletteMode::Physical {
            Some(self.selected_physical_palette)
        } else {
            palettes.physical_palette(self.selected_virtual_palette)
        };
        match current_physical {
            Some(physical) => {
                ui.strong(format!("Palette ID: {physical}"));
                let usage = palettes.virtual_palettes_using_physical(physical);
                if usage.is_empty() {
                    ui.label("No virtual palette maps to this physical palette.");
                } else {
                    ui.label("Used by:");
                    for (category, ids) in usage {
                        ui.indent(category, |ui| {
                            ui.label(format!("{category}: {}", ranges_text(&ids)));
                        });
                    }
                    ui.small("Sprite numbers are global sprite indices; the other categories use their own local numbers.");
                }
            }
            None => {
                ui.label("The selected virtual palette is not mapped.");
            }
        }

        ui.add_space(6.0);
        ui.separator();
        ui.heading("Physical palettes");
        ui.label(format!(
            "{physical_count} palettes in {pages} page(s) of 64; {} are referenced by PALX.",
            used.len()
        ));
        ui.label("Button colour is the average of the palette colours.");
        ui.add_space(4.0);

        let mut clicked = None;
        for page in 0..pages {
            let start = page * 64;
            let end = (start + 64).min(physical_count);
            ui.label(RichText::new(format!("Page {page}")).strong());
            ui.horizontal_wrapped(|ui| {
                for physical in start..end {
                    let physical = physical as u16;
                    let average = physical_palette_average_colour(palettes, physical);
                    let selected = self.palette_mode == PaletteMode::Physical
                        && self.selected_physical_palette == physical;
                    let referenced = palettes.physical_palette_is_used(physical);
                    let text = if referenced {
                        RichText::new(physical.to_string())
                            .color(text_colour_for(average))
                            .monospace()
                    } else {
                        RichText::new(physical.to_string())
                            .color(Color32::GRAY)
                            .monospace()
                    };
                    let button = egui::Button::new(text)
                        .small()
                        .fill(average)
                        .stroke(if selected {
                            Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                        } else {
                            Stroke::NONE
                        });
                    let response = ui.add(button);
                    let was_clicked = response.clicked();
                    response.on_hover_text(format!(
                        "Physical palette {physical} (page {page})\nAverage colour: #{:02x}{:02x}{:02x}\n{}",
                        average.r(),
                        average.g(),
                        average.b(),
                        if referenced {
                            "Referenced by PALX"
                        } else {
                            "Not referenced by PALX (unused slot)"
                        }
                    ));
                    if was_clicked {
                        clicked = Some(physical);
                    }
                }
            });
        }

        if let Some(physical) = clicked {
            self.palette_mode = PaletteMode::Physical;
            self.selected_physical_palette = physical;
            self.selected_palette_item = None;
        }

        ui.add_space(6.0);
        ui.separator();
        if self.palette_mode == PaletteMode::Virtual {
            if let Some(physical) = palettes.physical_palette(self.selected_virtual_palette) {
                ui.label(format!(
                    "Virtual palette {} maps to physical palette {physical}.",
                    self.selected_virtual_palette
                ));
            } else {
                ui.label(format!(
                    "Virtual palette {} is not mapped.",
                    self.selected_virtual_palette
                ));
            }
        }
    }

    fn text_tab(&mut self, ui: &mut egui::Ui) {
        // GTA1 FON font path: simpler preview using the FON glyph set.
        if self.fon.is_some() {
            return self.fon_text_tab(ui);
        }
        self.validate_font_remap();
        let fonts = match &self.sty {
            Some(sty) => sty.fonts(),
            None => {
                ui.heading("No file loaded");
                ui.add_space(8.0);
                ui.label("Open a .sty file with the field above, or drag one onto this window.");
                return;
            }
        };

        if fonts.is_empty() {
            ui.heading("No fonts");
            ui.label("This file has no FONB font section.");
            return;
        }
        if self.selected_font >= fonts.len() {
            self.selected_font = fonts.len() - 1;
        }

        ui.heading("Text preview");
        ui.label("Render a line of text with the original bitmap font. Lower case is drawn as upper case when enabled.");
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label("Font");
            egui::ComboBox::from_id_salt("text-font")
                .selected_text(format!("Font {}", self.selected_font))
                .show_ui(ui, |ui| {
                    for (index, font) in fonts.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.selected_font,
                            index,
                            format!("Font {index} ({} slots)", font.size),
                        );
                    }
                });
            ui.separator();
            ui.label("Alignment");
            egui::ComboBox::from_id_salt("text-alignment")
                .selected_text(self.text_alignment.label())
                .width(85.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.text_alignment, TextAlignment::Left, "Left");
                    ui.selectable_value(&mut self.text_alignment, TextAlignment::Centre, "Centre");
                    ui.selectable_value(&mut self.text_alignment, TextAlignment::Right, "Right");
                });
            ui.separator();
            ui.checkbox(&mut self.text_uppercase, "Upper case");
            ui.checkbox(&mut self.text_checkerboard, "Checkerboard");
        });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Palette");
            if let Some(palettes) = self.palettes.as_ref() {
                font_remap_controls(ui, palettes, &mut self.font_remap);
            } else {
                ui.label("No palette data");
            }
        });

        let font_space_advance = self
            .sty
            .as_ref()
            .and_then(|sty| sty.font_space_advance(self.selected_font));
        let font_line_height = self
            .sty
            .as_ref()
            .and_then(|sty| sty.font_line_height(self.selected_font));

        ui.horizontal(|ui| {
            ui.add(
                egui::Slider::new(&mut self.text_scale, 1.0..=6.0)
                    .text("Scale")
                    .fixed_decimals(1),
            );
            ui.separator();
            ui.checkbox(&mut self.text_use_font_metrics, "Font metrics");
            if self.text_use_font_metrics {
                if let Some(advance) = font_space_advance {
                    ui.label(format!("space {advance:.0} px (glyph 77)"));
                }
                if let Some(height) = font_line_height {
                    ui.label(format!("line {height:.0} px (glyph 32)"));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add_enabled(
                !self.text_use_font_metrics,
                egui::Slider::new(&mut self.text_space_advance, 1.0..=32.0)
                    .text("Space advance")
                    .fixed_decimals(1),
            );
            ui.separator();
            ui.add_enabled(
                !self.text_use_font_metrics,
                egui::Slider::new(&mut self.text_line_spacing, 1.0..=64.0)
                    .text("Line spacing")
                    .fixed_decimals(1),
            );
        });

        ui.add(
            egui::TextEdit::multiline(&mut self.preview_text)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Type text to preview"),
        );
        ui.add_space(6.0);

        let font_index = self.selected_font;
        let scale = self.text_scale;
        let (space_advance, line_spacing, fallback_size) = if self.text_use_font_metrics {
            (
                font_space_advance.unwrap_or(self.text_space_advance),
                font_line_height.unwrap_or(self.text_line_spacing),
                font_line_height
                    .map(|height| height * scale)
                    .unwrap_or(14.0 * scale),
            )
        } else {
            (
                self.text_space_advance,
                self.text_line_spacing,
                14.0 * scale,
            )
        };
        let lines = self.layout_text(
            ui,
            font_index,
            TextLayoutOptions {
                scale,
                uppercase: self.text_uppercase,
                space_advance,
                line_spacing,
                fallback_size,
            },
        );
        let content_width = lines.iter().map(|line| line.width).fold(0.0f32, f32::max);
        let content_height = lines.iter().map(|line| line.height).sum::<f32>();

        let padding = 16.0;
        let canvas_width = (content_width + padding * 2.0).max(ui.available_width());
        let canvas_height = (content_height + padding * 2.0).max(120.0);
        let remap = self.font_remap;

        ui.horizontal(|ui| {
            export_format_controls(ui, self);
            if ui
                .button(format!("Export preview {}…", self.export_format.label()))
                .clicked()
            {
                self.export_text_preview(&lines);
            }
        });

        egui::ScrollArea::both().show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(canvas_width, canvas_height), Sense::hover());
            if self.text_checkerboard {
                paint_checkerboard(ui, rect, 8.0);
            } else {
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_rgb(24, 24, 24));
            }

            let mut y = rect.top() + padding;
            for line in &lines {
                let mut x = match self.text_alignment {
                    TextAlignment::Left => rect.left() + padding,
                    TextAlignment::Centre => rect.center().x - line.width / 2.0,
                    TextAlignment::Right => rect.right() - padding - line.width,
                };
                for piece in &line.pieces {
                    match piece {
                        TextPiece::Glyph { font, glyph, size } => {
                            if let Some(texture) =
                                self.ensure_glyph_texture(ui.ctx(), *font, *glyph, remap)
                            {
                                let piece_y = y + (line.height - size.y).max(0.0);
                                let image_rect = Rect::from_min_size(egui::pos2(x, piece_y), *size);
                                egui::Image::from_texture((texture.id(), *size))
                                    .texture_options(TextureOptions::NEAREST)
                                    .paint_at(ui, image_rect);
                            }
                            x += size.x;
                        }
                        TextPiece::Space { width } => x += width,
                        TextPiece::Fallback {
                            text,
                            font_id,
                            size,
                        } => {
                            let piece_y = y + (line.height - size.y).max(0.0);
                            ui.painter().text(
                                egui::pos2(x, piece_y),
                                egui::Align2::LEFT_TOP,
                                text,
                                font_id.clone(),
                                Color32::from_gray(200),
                            );
                            x += size.x;
                        }
                    }
                }
                y += line.height;
            }
        });
    }

    /// Text preview using a GTA1 FON glyph set. Glyph 0 = '!' (0x21);
    /// space advances by glyph 0's width; line height = entry height.
    fn fon_text_tab(&mut self, ui: &mut egui::Ui) {
        let (count, height, space_width) = {
            let Some(fon) = &self.fon else {
                ui.heading("No file loaded");
                return;
            };
            (
                usize::from(fon.entry_count),
                f32::from(fon.entry_height),
                fon.entries
                    .first()
                    .map(|e| f32::from(e.width))
                    .unwrap_or(8.0),
            )
        };

        ui.heading("Text preview");
        ui.label(format!(
            "Render text with the FON font ({count} glyphs, {height:.0} px tall). Glyph 0 = '!'."
        ));
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label("Alignment");
            egui::ComboBox::from_id_salt("fon-text-alignment")
                .selected_text(self.text_alignment.label())
                .width(85.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.text_alignment, TextAlignment::Left, "Left");
                    ui.selectable_value(&mut self.text_alignment, TextAlignment::Centre, "Centre");
                    ui.selectable_value(&mut self.text_alignment, TextAlignment::Right, "Right");
                });
            ui.separator();
            ui.checkbox(&mut self.text_uppercase, "Upper case");
            ui.checkbox(&mut self.text_checkerboard, "Checkerboard");
            ui.separator();
            ui.add(
                egui::Slider::new(&mut self.text_scale, 1.0..=6.0)
                    .text("Scale")
                    .fixed_decimals(1),
            );
        });

        ui.add(
            egui::TextEdit::multiline(&mut self.preview_text)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Type text to preview"),
        );
        ui.add_space(6.0);

        // Lay out lines.
        let scale = self.text_scale;
        let line_height = height * scale;
        let space_advance = space_width * scale;
        let mut lines: Vec<Vec<(usize, f32)>> = Vec::new(); // (glyph_index, width)
        let mut line_widths = Vec::new();
        for raw_line in self.preview_text.split('\n') {
            let mut pieces = Vec::new();
            let mut width = 0.0f32;
            for raw in raw_line.chars() {
                let ch = if self.text_uppercase {
                    raw.to_ascii_uppercase()
                } else {
                    raw
                };
                if ch == ' ' {
                    width += space_advance;
                    pieces.push((usize::MAX, space_advance)); // space marker
                    continue;
                }
                if ch == '\t' {
                    width += space_advance * 4.0;
                    continue;
                }
                let byte = ch as u32;
                if byte > 0xFF {
                    continue;
                }
                let Some(index) = FonFile::glyph_index(byte as u8) else {
                    continue;
                };
                if index >= count {
                    continue;
                }
                let w = self
                    .fon
                    .as_ref()
                    .map(|fon| f32::from(fon.entries[index].width) * scale)
                    .unwrap_or(space_advance);
                width += w;
                pieces.push((index, w));
            }
            line_widths.push(width);
            lines.push(pieces);
        }

        let content_width = line_widths.iter().copied().fold(0.0f32, f32::max);
        let content_height = lines.len() as f32 * line_height;
        let padding = 16.0;
        let canvas_width = (content_width + padding * 2.0).max(ui.available_width());
        let canvas_height = (content_height + padding * 2.0).max(120.0);

        ui.horizontal(|ui| {
            export_format_controls(ui, self);
            if ui
                .button(format!("Export preview {}…", self.export_format.label()))
                .clicked()
            {
                self.export_fon_text_preview(&lines, line_height, padding);
            }
        });

        egui::ScrollArea::both().show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(canvas_width, canvas_height), Sense::hover());
            if self.text_checkerboard {
                paint_checkerboard(ui, rect, 8.0);
            } else {
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_rgb(24, 24, 24));
            }

            let mut y = rect.top() + padding;
            for (line_index, line) in lines.iter().enumerate() {
                let line_width = line_widths[line_index];
                let mut x = match self.text_alignment {
                    TextAlignment::Left => rect.left() + padding,
                    TextAlignment::Centre => rect.center().x - line_width / 2.0,
                    TextAlignment::Right => rect.right() - padding - line_width,
                };
                for (glyph, w) in line {
                    if *glyph != usize::MAX {
                        if let Some(texture) = self.ensure_fon_texture(ui.ctx(), *glyph) {
                            let size = Vec2::new(*w, line_height);
                            let image_rect = Rect::from_min_size(egui::pos2(x, y), size);
                            egui::Image::from_texture((texture.id(), size))
                                .texture_options(TextureOptions::NEAREST)
                                .paint_at(ui, image_rect);
                        }
                    }
                    x += *w;
                }
                y += line_height;
            }
        });
    }

    fn export_fon_text_preview(
        &mut self,
        lines: &[Vec<(usize, f32)>],
        line_height: f32,
        padding: f32,
    ) {
        let Some(fon) = &self.fon else {
            return;
        };
        let scale = self.text_scale;
        let content_width = lines
            .iter()
            .map(|line| line.iter().map(|(_, w)| *w).sum::<f32>())
            .fold(0.0f32, f32::max);
        let width = (content_width + padding * 2.0).ceil().max(1.0) as u32;
        let height = ((lines.len() as f32 * line_height) + padding * 2.0)
            .ceil()
            .max(1.0) as u32;
        let mut pixels = vec![0u8; width as usize * height as usize * 4];

        for (line_index, line) in lines.iter().enumerate() {
            let line_width: f32 = line.iter().map(|(_, w)| *w).sum();
            let mut x = match self.text_alignment {
                TextAlignment::Left => padding,
                TextAlignment::Centre => (width as f32 - line_width) / 2.0,
                TextAlignment::Right => width as f32 - padding - line_width,
            };
            let y = padding + line_index as f32 * line_height;
            for (glyph, w) in line {
                if *glyph == usize::MAX {
                    x += *w;
                    continue;
                }
                let Some(sprite) = fon.decode_entry(*glyph) else {
                    x += *w;
                    continue;
                };
                let gw = (sprite.width as f32 * scale).ceil().max(1.0) as usize;
                let gh = (sprite.height as f32 * scale).ceil().max(1.0) as usize;
                let x0 = x as usize;
                let y0 = y as usize;
                for py in 0..gh {
                    for px in 0..gw {
                        let sx = px * sprite.width as usize / gw;
                        let sy = py * sprite.height as usize / gh;
                        let src = (sy * sprite.width as usize + sx) * 4;
                        let dst_x = x0 + px;
                        let dst_y = y0 + py;
                        if dst_x < width as usize && dst_y < height as usize {
                            let dst = (dst_y * width as usize + dst_x) * 4;
                            if sprite.pixels[src + 3] != 0 {
                                pixels[dst] = sprite.pixels[src];
                                pixels[dst + 1] = sprite.pixels[src + 1];
                                pixels[dst + 2] = sprite.pixels[src + 2];
                                pixels[dst + 3] = 255;
                            }
                        }
                    }
                }
                x += *w;
            }
        }

        apply_sheet_background(&mut pixels, self.sheet_background, self.export_format);
        let Some(path) = save_image_dialog(
            &format!("fon-text-preview.{}", self.export_format.extension()),
            "Save text preview",
            self.export_format,
        ) else {
            return;
        };
        let result = write_image(&path, width, height, pixels, self.export_format);
        self.report_export(path, result);
    }

    fn layout_text(&self, ui: &egui::Ui, font: usize, options: TextLayoutOptions) -> Vec<TextLine> {
        let TextLayoutOptions {
            scale,
            uppercase,
            space_advance,
            line_spacing,
            fallback_size,
        } = options;
        let Some(sty) = &self.sty else {
            return Vec::new();
        };
        let fallback_font = egui::FontId::proportional(fallback_size);
        let mut lines = Vec::new();

        for raw_line in self.preview_text.split('\n') {
            let mut pieces = Vec::new();
            let mut width = 0.0f32;
            let mut height = 0.0f32;

            for raw in raw_line.chars() {
                // The game's `ß` has its own glyph; expanding it to `SS`
                // would be wrong, so leave it alone.
                let ch = if uppercase && raw != 'ß' {
                    raw.to_uppercase().next().unwrap_or(raw)
                } else {
                    raw
                };

                if ch == ' ' {
                    let advance = space_advance * scale;
                    pieces.push(TextPiece::Space { width: advance });
                    width += advance;
                    continue;
                }
                if ch == '\t' {
                    let advance = space_advance * scale * 4.0;
                    pieces.push(TextPiece::Space { width: advance });
                    width += advance;
                    continue;
                }

                let glyph = sty
                    .font_char_glyph(font, ch)
                    .filter(|glyph| {
                        sty.font_glyph_sprite_index(font, *glyph)
                            .and_then(|index| sty.sprite_entry(index))
                            .map(|entry| !entry.is_empty())
                            .unwrap_or(false)
                    })
                    .filter(|glyph| self.glyph_is_visible(font, *glyph));

                if let Some(glyph) = glyph {
                    let entry = sty
                        .font_glyph_sprite_index(font, glyph)
                        .and_then(|index| sty.sprite_entry(index));
                    if let Some(entry) = entry {
                        let size =
                            Vec2::new(entry.width as f32 * scale, entry.height as f32 * scale);
                        width += size.x;
                        height = height.max(size.y);
                        pieces.push(TextPiece::Glyph { font, glyph, size });
                        continue;
                    }
                }

                let text = ch.to_string();
                let size = ui
                    .painter()
                    .layout_no_wrap(text.clone(), fallback_font.clone(), Color32::GRAY)
                    .size();
                width += size.x;
                height = height.max(size.y);
                pieces.push(TextPiece::Fallback {
                    text,
                    font_id: fallback_font.clone(),
                    size,
                });
            }

            lines.push(TextLine {
                pieces,
                width,
                height: height.max(fallback_size).max(line_spacing * scale),
            });
        }

        lines
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        // GTA1 FON overview.
        if let Some(fon) = &self.fon {
            let image_set = fon.is_image_set();
            let widths: Vec<u8> = fon.entries.iter().map(|e| e.width).collect();
            ui.heading("File overview");
            ui.add_space(4.0);
            egui::Grid::new("fon-overview")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    ui.label("Path");
                    ui.monospace(
                        self.loaded_path
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_default(),
                    );
                    ui.end_row();
                    ui.label("Format");
                    ui.monospace(if image_set { "FON images" } else { "FON font" }.to_string());
                    ui.end_row();
                    ui.label("File size");
                    ui.monospace(format_bytes(self.file_size));
                    ui.end_row();
                    ui.label("Entries");
                    ui.monospace(fon.entry_count.to_string());
                    ui.end_row();
                    ui.label("Entry height");
                    ui.monospace(fon.entry_height.to_string());
                    ui.end_row();
                    ui.label("Width range");
                    ui.monospace(format!(
                        "{}–{}",
                        widths.iter().min().copied().unwrap_or(0),
                        widths.iter().max().copied().unwrap_or(0)
                    ));
                    ui.end_row();
                    ui.label("Palette");
                    ui.monospace("256 × RGB (8-bit)".to_string());
                    ui.end_row();
                    ui.label("Base char");
                    ui.monospace("'!' (0x21)".to_string());
                    ui.end_row();
                });
            return;
        }
        // GTA1 G24/GRY overview.
        if let Some(gta1) = &self.gta1 {
            ui.heading("File overview");
            ui.add_space(4.0);
            egui::Grid::new("gta1-overview")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    ui.label("Path");
                    ui.monospace(
                        self.loaded_path
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_default(),
                    );
                    ui.end_row();
                    ui.label("Format");
                    ui.monospace(gta1.kind.label().to_string());
                    ui.end_row();
                    ui.label("File size");
                    ui.monospace(format_bytes(self.file_size));
                    ui.end_row();
                    ui.label("Side tiles");
                    ui.monospace(gta1.side_tile_count().to_string());
                    ui.end_row();
                    ui.label("Lid tiles");
                    ui.monospace(gta1.lid_tile_count().to_string());
                    ui.end_row();
                    ui.label("Aux tiles");
                    ui.monospace(gta1.aux_tile_count().to_string());
                    ui.end_row();
                    ui.label("Atlas slots");
                    ui.monospace(gta1.tile_count().to_string());
                    ui.end_row();
                    ui.label("Sprites");
                    ui.monospace(gta1.sprite_count().to_string());
                    ui.end_row();
                    ui.label("Cars");
                    ui.monospace(gta1.car_count().to_string());
                    ui.end_row();
                    ui.label("Palettes");
                    ui.monospace(gta1.palette_count().to_string());
                    ui.end_row();
                });
            return;
        }
        let Some(sty) = &self.sty else {
            ui.heading("No file loaded");
            ui.add_space(8.0);
            ui.label(
                "Open a .sty or .g24/.gry file with the field above, or drag one onto this window.",
            );
            return;
        };

        ui.heading("File overview");
        ui.add_space(4.0);

        let overview_left = |ui: &mut egui::Ui| {
            egui::Grid::new("file-overview-left")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    ui.label("Path");
                    ui.monospace(
                        self.loaded_path
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_default(),
                    );
                    ui.end_row();

                    ui.label("Format");
                    ui.monospace(sty_format_label(sty));
                    ui.end_row();

                    ui.label("File size");
                    ui.monospace(format_bytes(self.file_size));
                    ui.end_row();

                    ui.label(if sty.kind() == StyKind::PlayStation {
                        "Tables"
                    } else {
                        "Sections"
                    });
                    ui.monospace(if sty.kind() == StyKind::PlayStation {
                        sty.table_summary()
                    } else {
                        sty.sections.len().to_string()
                    });
                    ui.end_row();

                    ui.label("Sprite entries");
                    ui.monospace(sty.sprite_index_count().to_string());
                    ui.end_row();

                    ui.label("Car models");
                    ui.monospace(self.car_infos.len().to_string());
                    ui.end_row();
                });
        };
        let overview_right = |ui: &mut egui::Ui| {
            egui::Grid::new("file-overview-right")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    ui.label("Object types");
                    ui.monospace(self.object_infos.len().to_string());
                    ui.end_row();

                    ui.label("Tiles");
                    ui.monospace(sty.tile_count().to_string());
                    ui.end_row();

                    ui.label("Fonts");
                    ui.monospace(sty.fonts().len().to_string());
                    ui.end_row();
                });
        };

        egui::Grid::new("overview-columns")
            .num_columns(2)
            .spacing([30.0, 18.0])
            .show(ui, |ui| {
                ui.vertical(overview_left);
                ui.vertical(overview_right);
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.separator();
        if sty.kind() == StyKind::PlayStation {
            let tables = playstation_table_rows(sty);
            ui.heading("Tables");
            ui.add_space(4.0);
            egui::Grid::new("playstation-tables")
                .num_columns(2)
                .striped(true)
                .spacing([20.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Table");
                    ui.strong("Contents");
                    ui.end_row();
                    for (name, contents) in tables {
                        ui.monospace(name);
                        ui.monospace(contents);
                        ui.end_row();
                    }
                });

            ui.add_space(8.0);
            ui.separator();
            ui.label(
                "This is a PlayStation city style file (BIL.STY, STE.STY or WIL.STY from \
                 the PS1 discs). It has no GBST header and no chunks; the viewer reads its \
                 tables and normalises them to the PC model. Tiles are 32 × 32 and the \
                 front-end menu font of fstyle.sty is not part of these files.",
            );
            return;
        }

        let sections_left = |ui: &mut egui::Ui| {
            ui.heading("Sections");
            ui.add_space(4.0);

            egui::Grid::new("section-table")
                .num_columns(2)
                .striped(true)
                .spacing([20.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Type");
                    ui.strong("Size");
                    ui.end_row();
                    for section in sty.sections.iter().take(sty.sections.len().div_ceil(2)) {
                        ui.monospace(section.name());
                        ui.monospace(format_bytes(section.data.len()));
                        ui.end_row();
                    }
                });
        };
        let sections_right = |ui: &mut egui::Ui| {
            ui.heading("Sections (continued)");
            ui.add_space(4.0);

            egui::Grid::new("section-table-right")
                .num_columns(2)
                .striped(true)
                .spacing([20.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Type");
                    ui.strong("Size");
                    ui.end_row();
                    for section in sty.sections.iter().skip(sty.sections.len().div_ceil(2)) {
                        ui.monospace(section.name());
                        ui.monospace(format_bytes(section.data.len()));
                        ui.end_row();
                    }
                });
        };
        egui::Grid::new("section-columns")
            .num_columns(2)
            .spacing([30.0, 18.0])
            .show(ui, |ui| {
                ui.vertical(sections_left);
                ui.vertical(sections_right);
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.separator();
        let sprite_ranges_left = |ui: &mut egui::Ui| {
            ui.heading("Sprite ranges");
            ui.add_space(4.0);

            if let (Some(counts), Some(bases)) =
                (sty.sprite_graphic_counts(), sty.sprite_graphic_bases())
            {
                let names = ["Car", "Ped", "Code object", "Map object", "User", "Font"];
                egui::Grid::new("sprite-ranges")
                    .num_columns(3)
                    .striped(true)
                    .spacing([20.0, 4.0])
                    .show(ui, |ui| {
                        ui.strong("Category");
                        ui.strong("Count");
                        ui.strong("Base");
                        ui.end_row();
                        for (index, name) in names.iter().take(3).enumerate() {
                            ui.label(*name);
                            ui.monospace(counts[index].to_string());
                            ui.monospace(bases[index].to_string());
                            ui.end_row();
                        }
                    });
            } else {
                ui.label("No SPRB sprite section.");
            }
        };
        let sprite_ranges_right = |ui: &mut egui::Ui| {
            ui.heading("Sprite ranges (continued)");
            ui.add_space(4.0);

            if let (Some(counts), Some(bases)) =
                (sty.sprite_graphic_counts(), sty.sprite_graphic_bases())
            {
                let names = ["Car", "Ped", "Code object", "Map object", "User", "Font"];
                egui::Grid::new("sprite-ranges-right")
                    .num_columns(3)
                    .striped(true)
                    .spacing([20.0, 4.0])
                    .show(ui, |ui| {
                        ui.strong("Category");
                        ui.strong("Count");
                        ui.strong("Base");
                        ui.end_row();
                        for (index, name) in names.iter().skip(3).enumerate() {
                            ui.label(*name);
                            ui.monospace(counts[index + 3].to_string());
                            ui.monospace(bases[index + 3].to_string());
                            ui.end_row();
                        }
                    });
            } else {
                ui.label("No SPRB sprite section.");
            }
        };
        egui::Grid::new("sprite-range-columns")
            .num_columns(2)
            .spacing([30.0, 18.0])
            .show(ui, |ui| {
                ui.vertical(sprite_ranges_left);
                ui.vertical(sprite_ranges_right);
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.separator();
        let fonts_left = |ui: &mut egui::Ui| {
            ui.heading("Fonts");
            ui.add_space(4.0);

            let fonts = sty.fonts();
            if fonts.is_empty() {
                ui.label("No FONB font section.");
                return;
            }
            egui::Grid::new("font-table")
                .num_columns(3)
                .striped(true)
                .spacing([20.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Font");
                    ui.strong("Base");
                    ui.strong("Glyph slots");
                    ui.end_row();
                    for (index, font) in fonts.iter().take(fonts.len().div_ceil(2)).enumerate() {
                        ui.label(format!("Font {index}"));
                        ui.monospace(font.base.to_string());
                        ui.monospace(font.size.to_string());
                        ui.end_row();
                    }
                });
        };
        let fonts_right = |ui: &mut egui::Ui| {
            ui.heading("Fonts (continued)");
            ui.add_space(4.0);

            let fonts = sty.fonts();
            if fonts.is_empty() {
                return;
            }
            egui::Grid::new("font-table-right")
                .num_columns(3)
                .striped(true)
                .spacing([20.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Font");
                    ui.strong("Base");
                    ui.strong("Glyph slots");
                    ui.end_row();
                    for (index, font) in fonts.iter().skip(fonts.len().div_ceil(2)).enumerate() {
                        ui.label(format!("Font {}", index + fonts.len().div_ceil(2)));
                        ui.monospace(font.base.to_string());
                        ui.monospace(font.size.to_string());
                        ui.end_row();
                    }
                });
        };
        egui::Grid::new("font-columns")
            .num_columns(2)
            .spacing([30.0, 18.0])
            .show(ui, |ui| {
                ui.vertical(fonts_left);
                ui.vertical(fonts_right);
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.separator();
        let palettes_left = |ui: &mut egui::Ui| {
            ui.heading("Palettes");
            ui.add_space(4.0);

            if let Some(palettes) = &self.palettes {
                egui::Grid::new("palette-table")
                    .num_columns(2)
                    .spacing([20.0, 4.0])
                    .show(ui, |ui| {
                        ui.label("PALB counts");
                        ui.monospace(format!("{:?}", palettes.counts));
                        ui.end_row();

                        ui.label("Cumulative bases");
                        ui.monospace(format!("{:?}", palettes.bases));
                        ui.end_row();
                    });
            } else {
                ui.label("No PALB/PALX/PPAL palette data.");
            }
        };
        let palettes_right = |ui: &mut egui::Ui| {
            ui.heading("Palettes (continued)");
            ui.add_space(4.0);

            if let Some(palettes) = &self.palettes {
                egui::Grid::new("palette-table-right")
                    .num_columns(2)
                    .spacing([20.0, 4.0])
                    .show(ui, |ui| {
                        ui.label("PALX mappings");
                        ui.monospace(palettes.phys_palette.len().to_string());
                        ui.end_row();

                        ui.label("PPAL size");
                        ui.monospace(format_bytes(palettes.ppal.len()));
                        ui.end_row();
                    });
            } else {
                ui.label("No PALB/PALX/PPAL palette data.");
            }
        };
        egui::Grid::new("palette-columns")
            .num_columns(2)
            .spacing([30.0, 18.0])
            .show(ui, |ui| {
                ui.vertical(palettes_left);
                ui.vertical(palettes_right);
                ui.end_row();
            });
    }
    fn view_state(&self) -> ViewState {
        ViewState {
            tab: self.tab,
            selected_font: self.selected_font,
            selected_glyph: self.selected_glyph,
            font_remap: self.font_remap,
            selected_sprite: self.selected_sprite,
            sprite_category_filter: self.sprite_category_filter,
            selected_vehicle: self.selected_vehicle,
            vehicle_deltas: self.vehicle_deltas.clone(),
            vehicle_filter: self.vehicle_filter,
            selected_tile: self.selected_tile,
            tile_group_filter: self.tile_group_filter,
            palette_mode: self.palette_mode,
            selected_virtual_palette: self.selected_virtual_palette,
            selected_physical_palette: self.selected_physical_palette,
            selected_palette_item: self.selected_palette_item,
        }
    }

    fn restore_view(&mut self, state: ViewState) {
        self.tab = state.tab;
        self.selected_font = state.selected_font;
        self.selected_glyph = state.selected_glyph;
        self.font_remap = state.font_remap;
        self.selected_sprite = state.selected_sprite;
        self.sprite_category_filter = state.sprite_category_filter;
        self.selected_vehicle = state.selected_vehicle;
        self.vehicle_deltas = state.vehicle_deltas.clone();
        self.vehicle_filter = state.vehicle_filter;
        self.selected_tile = state.selected_tile;
        self.tile_group_filter = state.tile_group_filter;
        self.palette_mode = state.palette_mode;
        self.selected_virtual_palette = state.selected_virtual_palette;
        self.selected_physical_palette = state.selected_physical_palette;
        self.selected_palette_item = state.selected_palette_item;
        if self.tab == Tab::Vehicles {
            self.vehicle_scroll_to_selected = true;
        }
    }

    fn go_back(&mut self) {
        let Some(previous) = self.view_history.pop() else {
            return;
        };
        if let Some(current) = self.current_view.take() {
            self.view_future.push(current);
        }
        self.restore_view(previous.clone());
        self.current_view = Some(previous);
    }

    fn go_forward(&mut self) {
        let Some(next) = self.view_future.pop() else {
            return;
        };
        if let Some(current) = self.current_view.take() {
            self.view_history.push(current);
        }
        self.restore_view(next.clone());
        self.current_view = Some(next);
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }

        if self.tab == Tab::Vehicles {
            let typed = ctx.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::Text(text) => Some(text.clone()),
                        _ => None,
                    })
                    .collect::<String>()
            });
            if let Some(character) = typed
                .chars()
                .find(|character| character.is_alphanumeric() && !character.is_control())
            {
                self.jump_to_vehicle_letter(character);
                return;
            }
        }

        let input = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.modifiers.command || input.modifiers.ctrl,
            )
        });
        let (left, right, up, down, tab_modifier) = input;

        if tab_modifier {
            let tab = match ctx.input(|input| input.key_pressed(egui::Key::Num1)) {
                true => Some(Tab::Fonts),
                false => match ctx.input(|input| input.key_pressed(egui::Key::Num2)) {
                    true => Some(Tab::Sprites),
                    false => match ctx.input(|input| input.key_pressed(egui::Key::Num3)) {
                        true => Some(Tab::Vehicles),
                        false => match ctx.input(|input| input.key_pressed(egui::Key::Num4)) {
                            true => Some(Tab::Tiles),
                            false => match ctx.input(|input| input.key_pressed(egui::Key::Num5)) {
                                true => Some(Tab::Palettes),
                                false => {
                                    match ctx.input(|input| input.key_pressed(egui::Key::Num6)) {
                                        true => Some(Tab::Text),
                                        false => match ctx
                                            .input(|input| input.key_pressed(egui::Key::Num7))
                                        {
                                            true => Some(Tab::Overview),
                                            false => None,
                                        },
                                    }
                                }
                            },
                        },
                    },
                },
            };
            if let Some(tab) = tab {
                self.tab = tab;
                self.clamp_tab();
            }
        }

        if left || right || up || down {
            self.navigate(left || up, right || down);
        }
    }

    fn jump_to_vehicle_letter(&mut self, character: char) {
        let target = character.to_lowercase().next().unwrap_or(character);
        let recycled = self.vehicle_recycled_flags();
        let visible = self.visible_vehicle_indices(&recycled);
        let best = visible
            .iter()
            .filter_map(|index| {
                let info = &self.car_infos[*index];
                let label = car_model_name(info.model).unwrap_or("").to_lowercase();
                label.starts_with(target).then_some((label, *index))
            })
            .min_by_key(|(label, index)| (label.clone(), *index));

        if let Some((_, index)) = best {
            self.select_vehicle(index);
        }
    }

    fn navigate(&mut self, previous: bool, next: bool) {
        if !previous && !next {
            return;
        }
        let step: isize = if next { 1 } else { -1 };

        match self.tab {
            Tab::Fonts => {
                let count = self
                    .fon
                    .as_ref()
                    .map(|fon| usize::from(fon.entry_count))
                    .or_else(|| self.sty.as_ref().map(|sty| sty.fonts().len()))
                    .unwrap_or(0);
                if self.fon.is_some() {
                    if count > 0 {
                        self.selected_glyph = (self.selected_glyph as isize + step)
                            .rem_euclid(count as isize)
                            as usize;
                    }
                } else if count > 0 {
                    self.selected_font =
                        (self.selected_font as isize + step).rem_euclid(count as isize) as usize;
                    self.selected_glyph = 0;
                }
            }
            Tab::Sprites => {
                let indices = self.visible_sprite_indices();
                if indices.is_empty() {
                    return;
                }
                let position = indices
                    .iter()
                    .position(|index| *index == self.selected_sprite)
                    .unwrap_or(0);
                let next_position =
                    (position as isize + step).rem_euclid(indices.len() as isize) as usize;
                self.selected_sprite = indices[next_position];
                self.sprite_palette = SpritePalette::Own;
            }
            Tab::Vehicles => {
                if self.car_infos.is_empty() {
                    return;
                }
                let recycled = self.vehicle_recycled_flags();
                let visible = self.visible_vehicle_indices(&recycled);
                if visible.is_empty() {
                    return;
                }
                let position = visible
                    .iter()
                    .position(|index| *index == self.selected_vehicle)
                    .unwrap_or(0);
                let next_position =
                    (position as isize + step).rem_euclid(visible.len() as isize) as usize;
                self.select_vehicle(visible[next_position]);
            }
            Tab::Tiles => {
                let count = self
                    .gta1
                    .as_ref()
                    .map(|gta1| gta1.tile_count())
                    .or_else(|| {
                        self.fon
                            .as_ref()
                            .filter(|f| f.is_image_set())
                            .map(|fon| usize::from(fon.entry_count))
                    })
                    .or_else(|| self.sty.as_ref().map(|sty| sty.tile_count()))
                    .unwrap_or(0);
                if count > 0 {
                    self.selected_tile =
                        (self.selected_tile as isize + step).rem_euclid(count as isize) as usize;
                    self.tile_group_filter = None;
                }
            }
            Tab::Palettes => {
                let Some(palettes) = &self.palettes else {
                    return;
                };
                match self.palette_mode {
                    PaletteMode::Virtual => {
                        let count = palettes.phys_palette.len() as isize;
                        if count == 0 {
                            return;
                        }
                        self.selected_virtual_palette =
                            (self.selected_virtual_palette as isize + step).rem_euclid(count)
                                as u16;
                    }
                    PaletteMode::Physical => {
                        let count = palettes.physical_palette_count() as isize;
                        if count == 0 {
                            return;
                        }
                        self.selected_physical_palette =
                            (self.selected_physical_palette as isize + step).rem_euclid(count)
                                as u16;
                    }
                }
            }
            Tab::Text | Tab::Overview => {}
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            self.load_path(path);
        }

        if self.current_view.is_none() {
            self.current_view = Some(self.view_state());
        }

        self.handle_keyboard(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.toolbar(ui);

        match self.tab {
            Tab::Fonts => self.fonts_tab(ui),
            Tab::Sprites => self.sprites_tab(ui),
            Tab::Vehicles => self.vehicles_tab(ui),
            Tab::Tiles => self.tiles_tab(ui),
            Tab::Palettes => self.palettes_tab(ui),
            Tab::Text => {
                egui::CentralPanel::default().show(ui, |ui| self.text_tab(ui));
            }
            Tab::Overview => {
                egui::CentralPanel::default().show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.overview(ui));
                });
            }
        }

        let next_view = self.view_state();
        if self.current_view.as_ref() != Some(&next_view) {
            if let Some(previous) = self.current_view.take() {
                self.view_history.push(previous);
                self.view_future.clear();
            }
            self.current_view = Some(next_view);
        }
    }
}

const SPRITE_CATEGORIES: [&str; 6] = ["Car", "Ped", "Code object", "Map object", "User", "Font"];

/// The one-line format description shown in the toolbar and overview.
fn sty_format_label(sty: &StyFile) -> String {
    match sty.kind() {
        StyKind::Pc => format!("GBST v{}", sty.version),
        StyKind::PlayStation => "PlayStation".to_string(),
    }
}

/// The table inventory rows of a PlayStation style file, for the overview.
fn playstation_table_rows(sty: &StyFile) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    if let Some(counts) = sty.sprite_graphic_counts() {
        let total: u16 = counts.iter().sum();
        rows.push((
            "Sprite counts".to_string(),
            format!("6 categories, {total} sprites"),
        ));
    }
    rows.push((
        "Font table".to_string(),
        format!("{} fonts", sty.fonts().len()),
    ));
    let material_tiles: usize = sty.spec_groups().iter().map(|group| group.len()).sum();
    rows.push((
        "Materials".to_string(),
        format!("9 lists, {material_tiles} tiles"),
    ));
    rows.push((
        "Recycled models".to_string(),
        format!("{} models", sty.recycled_car_models().len()),
    ));
    rows.push((
        "Sprite index".to_string(),
        format!("{} entries", sty.sprite_index_count()),
    ));
    if let Some(pieces) = sty.delta_piece_count() {
        rows.push(("Delta pieces".to_string(), format!("{pieces} pieces")));
    }
    rows.push((
        "Car info".to_string(),
        format!("{} cars", sty.car_infos().len()),
    ));
    if let Some(palettes) = sty.extract_palette_data() {
        let tile_palettes = sty.tile_count();
        rows.push((
            "Palettes".to_string(),
            format!(
                "{} palettes, plus {} tile palettes",
                palettes.physical_palette_count() - tile_palettes,
                tile_palettes
            ),
        ));
    }
    let (width, height) = sty.tile_size();
    rows.push((
        "Tiles".to_string(),
        format!("{} tiles of {width} × {height} pixels", sty.tile_count()),
    ));
    rows
}

fn export_format_selector(ui: &mut egui::Ui, app: &mut App, id: &str) {
    ui.label("Format");
    egui::ComboBox::from_id_salt(id)
        .selected_text(app.export_format.label())
        .width(70.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut app.export_format, ExportFormat::Png, "PNG");
            ui.selectable_value(&mut app.export_format, ExportFormat::Bmp, "BMP");
        });
}

fn export_format_controls(ui: &mut egui::Ui, app: &mut App) {
    export_format_selector(ui, app, "sheet-format");

    ui.label("Background");
    egui::ComboBox::from_id_salt("sheet-background")
        .selected_text(app.sheet_background.label())
        .width(105.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut app.sheet_background,
                SheetBackground::Transparent,
                "Transparent",
            );
            ui.selectable_value(&mut app.sheet_background, SheetBackground::White, "White");
            ui.selectable_value(&mut app.sheet_background, SheetBackground::Black, "Black");
            ui.selectable_value(
                &mut app.sheet_background,
                SheetBackground::Magenta,
                "Magenta",
            );
        });
}

fn font_remap_controls(ui: &mut egui::Ui, palettes: &PaletteData, selected: &mut Option<u8>) {
    let original_selected = selected.is_none();
    let original = egui::Button::new("Original")
        .small()
        .stroke(if original_selected {
            Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
        } else {
            Stroke::NONE
        });
    if ui.add(original).clicked() {
        *selected = None;
    }

    let count = palettes.counts[7] as usize;
    if count == 0 {
        ui.label("No font remaps");
        return;
    }

    for remap in 0..count {
        let virtual_palette = palettes.font_remap_virtual_palette(remap as u8);
        let colour = palette_preview_colour(palettes, virtual_palette);
        let is_selected = *selected == Some(remap as u8);
        let button =
            egui::Button::new(RichText::new(remap.to_string()).color(text_colour_for(colour)))
                .small()
                .fill(colour)
                .stroke(if is_selected {
                    Stroke::new(2.0_f32, Color32::LIGHT_BLUE)
                } else {
                    Stroke::NONE
                });
        if ui.add(button).clicked() {
            *selected = Some(remap as u8);
        }
    }
}

fn toggle_vehicle_delta(selected: &mut Vec<usize>, delta_id: usize) {
    if let Some(position) = selected.iter().position(|selected| *selected == delta_id) {
        selected.remove(position);
        return;
    }

    selected.retain(|selected| !car_deltas_conflict(*selected, delta_id));
    selected.push(delta_id);
}

/// Whether a vehicle export should draw the selected deltas over the car body.
///
/// Exporting deltas only is an export-time choice, independent of the preview's
/// "Overlay on car" toggle.
fn vehicle_export_overlay(
    deltas: &[usize],
    preview_overlay: bool,
    export_deltas_only: bool,
) -> bool {
    deltas.is_empty() || (preview_overlay && !export_deltas_only)
}

fn blend_pixel(destination: &mut [u8], source: &[u8]) {
    let source_alpha = u32::from(source[3]);
    if source_alpha == 0 {
        return;
    }
    if source_alpha == 255 {
        destination.copy_from_slice(source);
        return;
    }

    let destination_alpha = u32::from(destination[3]);
    let inverse = 255 - source_alpha;
    let output_alpha = source_alpha + destination_alpha * inverse / 255;
    if output_alpha == 0 {
        destination.fill(0);
        return;
    }
    for channel in 0..3 {
        let source_value = u32::from(source[channel]) * source_alpha;
        let destination_value = u32::from(destination[channel]) * destination_alpha * inverse / 255;
        destination[channel] = ((source_value + destination_value) / output_alpha) as u8;
    }
    destination[3] = output_alpha as u8;
}

struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u8; width as usize * height as usize * 4],
        }
    }

    fn draw_sprite(&mut self, sprite: &StySprite, x: i64, y: i64) {
        for source_y in 0..sprite.height as i64 {
            let destination_y = y + source_y;
            if destination_y < 0 || destination_y >= self.height as i64 {
                continue;
            }
            for source_x in 0..sprite.width as i64 {
                let destination_x = x + source_x;
                if destination_x < 0 || destination_x >= self.width as i64 {
                    continue;
                }
                let source_offset =
                    ((source_y as usize * sprite.width as usize) + source_x as usize) * 4;
                let destination_offset =
                    ((destination_y as usize * self.width as usize) + destination_x as usize) * 4;
                blend_pixel(
                    &mut self.pixels[destination_offset..destination_offset + 4],
                    &sprite.pixels[source_offset..source_offset + 4],
                );
            }
        }
    }

    fn draw_scaled_sprite(
        &mut self,
        sprite: &StySprite,
        x: i64,
        y: i64,
        target_width: u32,
        target_height: u32,
    ) {
        if target_width == 0 || target_height == 0 || sprite.width == 0 || sprite.height == 0 {
            return;
        }
        for target_y in 0..target_height {
            let source_y = (target_y as usize * sprite.height as usize / target_height as usize)
                .min(sprite.height as usize - 1);
            let destination_y = y + target_y as i64;
            if destination_y < 0 || destination_y >= self.height as i64 {
                continue;
            }
            for target_x in 0..target_width {
                let source_x = (target_x as usize * sprite.width as usize / target_width as usize)
                    .min(sprite.width as usize - 1);
                let destination_x = x + target_x as i64;
                if destination_x < 0 || destination_x >= self.width as i64 {
                    continue;
                }
                let source_offset = (source_y * sprite.width as usize + source_x) * 4;
                let destination_offset =
                    ((destination_y as usize * self.width as usize) + destination_x as usize) * 4;
                blend_pixel(
                    &mut self.pixels[destination_offset..destination_offset + 4],
                    &sprite.pixels[source_offset..source_offset + 4],
                );
            }
        }
    }

    fn draw_filled_rect(&mut self, x: i64, y: i64, width: u32, height: u32, colour: [u8; 4]) {
        for line in 0..height as i64 {
            let destination_y = y + line;
            if destination_y < 0 || destination_y >= self.height as i64 {
                continue;
            }
            for column in 0..width as i64 {
                let destination_x = x + column;
                if destination_x < 0 || destination_x >= self.width as i64 {
                    continue;
                }
                let offset =
                    ((destination_y as usize * self.width as usize) + destination_x as usize) * 4;
                blend_pixel(&mut self.pixels[offset..offset + 4], &colour);
            }
        }
    }
}

fn rotate_sprite_180(sprite: &StySprite) -> StySprite {
    let width = sprite.width as usize;
    let height = sprite.height as usize;
    let mut pixels = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let source = (y * width + x) * 4;
            let destination = ((height - 1 - y) * width + (width - 1 - x)) * 4;
            pixels[destination..destination + 4]
                .copy_from_slice(&sprite.pixels[source..source + 4]);
        }
    }
    StySprite {
        width: sprite.width,
        height: sprite.height,
        pixels,
    }
}

fn compose_vehicle_sprites(
    vehicle: &StySprite,
    turret: Option<&(&StyCarTurret, StySprite)>,
) -> (u32, u32, Vec<u8>) {
    let vehicle_width = vehicle.width as i64;
    let vehicle_height = vehicle.height as i64;
    let mut min_x = 0i64;
    let mut min_y = 0i64;
    let mut max_x = vehicle_width;
    let mut max_y = vehicle_height;
    let mut turret_rect = None;

    if let Some((info, sprite)) = turret {
        let width = sprite.width as i64;
        let height = sprite.height as i64;
        let x = ((vehicle_width - width) as f32 / 2.0 + f32::from(info.x_offset)).floor() as i64;
        let y = ((vehicle_height - height) as f32 / 2.0 + f32::from(info.y_offset)).floor() as i64;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + width);
        max_y = max_y.max(y + height);
        turret_rect = Some((x, y));
    }

    let width = (max_x - min_x).max(1) as u32;
    let height = (max_y - min_y).max(1) as u32;
    let mut canvas = Canvas::new(width, height);
    canvas.draw_sprite(vehicle, -min_x, -min_y);

    if let (Some((info, sprite)), Some((x, y))) = (turret, turret_rect) {
        let rotated;
        let sprite = if (info.rotation.abs() - std::f32::consts::PI).abs() < 0.01 {
            rotated = rotate_sprite_180(sprite);
            &rotated
        } else {
            sprite
        };
        canvas.draw_sprite(sprite, x - min_x, y - min_y);
    }

    (canvas.width, canvas.height, canvas.pixels)
}

fn render_text_preview(
    sty: &StyFile,
    palettes: &PaletteData,
    lines: &[TextLine],
    palette: SpritePalette,
    alignment: TextAlignment,
) -> Option<(u32, u32, Vec<u8>)> {
    const PADDING: f32 = 16.0;

    let content_width = lines.iter().map(|line| line.width).fold(0.0_f32, f32::max);
    let content_height = lines.iter().map(|line| line.height).sum::<f32>();
    if !content_width.is_finite() || !content_height.is_finite() || content_height <= 0.0 {
        return None;
    }
    let width = (content_width + PADDING * 2.0).ceil().max(1.0) as u32;
    let height = (content_height + PADDING * 2.0).ceil().max(1.0) as u32;
    if width > 16384 || height > 16384 {
        return None;
    }

    let mut canvas = Canvas::new(width, height);
    let mut drew = false;
    let mut y = PADDING;
    for line in lines {
        let x = match alignment {
            TextAlignment::Left => PADDING,
            TextAlignment::Centre => PADDING + (content_width - line.width) / 2.0,
            TextAlignment::Right => PADDING + content_width - line.width,
        };
        let mut piece_x = x;
        for piece in &line.pieces {
            match piece {
                TextPiece::Glyph { font, glyph, size } => {
                    if let Some(sprite) =
                        sty.parse_font_glyph_with_palette(palettes, *font, *glyph, palette)
                    {
                        if sprite.has_visible_pixels() {
                            let piece_y = y + (line.height - size.y).max(0.0);
                            canvas.draw_scaled_sprite(
                                &sprite,
                                piece_x.round() as i64,
                                piece_y.round() as i64,
                                size.x.round().max(1.0) as u32,
                                size.y.round().max(1.0) as u32,
                            );
                            drew = true;
                        }
                    }
                    piece_x += size.x;
                }
                TextPiece::Space { width } => piece_x += width,
                TextPiece::Fallback { size, .. } => {
                    let piece_y = y + (line.height - size.y).max(0.0);
                    canvas.draw_filled_rect(
                        piece_x.round() as i64,
                        piece_y.round() as i64,
                        size.x.round().max(1.0) as u32,
                        size.y.round().max(1.0) as u32,
                        [150, 150, 150, 255],
                    );
                    drew = true;
                    piece_x += size.x;
                }
            }
        }
        y += line.height;
    }

    drew.then_some((canvas.width, canvas.height, canvas.pixels))
}

fn tile_source_offset(index: usize) -> usize {
    let page = index / 16;
    let in_page = index % 16;
    page * 65536 + (in_page / 4) * 64 * 256 + (in_page % 4) * 64
}

/// Integer types that can be listed as ranges in the UI.
trait RangeValue: Copy {
    fn to_u64(self) -> u64;
}

impl RangeValue for u16 {
    fn to_u64(self) -> u64 {
        u64::from(self)
    }
}

impl RangeValue for usize {
    fn to_u64(self) -> u64 {
        self as u64
    }
}

fn ranges_text<T: RangeValue>(values: &[T]) -> String {
    if values.is_empty() {
        return "none".to_string();
    }

    let values: Vec<u64> = values.iter().map(|value| value.to_u64()).collect();
    let mut ranges = Vec::new();
    let mut start = values[0];
    let mut previous = values[0];
    for &value in &values[1..] {
        if value == previous + 1 {
            previous = value;
            continue;
        }
        if start == previous {
            ranges.push(start.to_string());
        } else {
            ranges.push(format!("{start}-{previous}"));
        }
        start = value;
        previous = value;
    }
    if start == previous {
        ranges.push(start.to_string());
    } else {
        ranges.push(format!("{start}-{previous}"));
    }
    ranges.join(", ")
}

fn palette_preview_colour(palettes: &PaletteData, virtual_palette: u16) -> Color32 {
    // Palette index 0 is transparent and is left out of the average.
    average_palette_colour(palettes.rgb_palette(virtual_palette).into_iter().skip(1))
}

/// Average colour of a palette.
fn average_palette_colour(colours: impl Iterator<Item = [u8; 3]>) -> Color32 {
    let (red, green, blue, count) = colours.fold(
        (0_u32, 0_u32, 0_u32, 0_u32),
        |(red, green, blue, count), colour| {
            (
                red + u32::from(colour[0]),
                green + u32::from(colour[1]),
                blue + u32::from(colour[2]),
                count + 1,
            )
        },
    );
    if count == 0 {
        return Color32::GRAY;
    }
    Color32::from_rgb(
        (red / count) as u8,
        (green / count) as u8,
        (blue / count) as u8,
    )
}

/// Average colour of a physical palette, used as the button background.
fn physical_palette_average_colour(palettes: &PaletteData, physical: u16) -> Color32 {
    // Palette index 0 is transparent and is left out of the average.
    average_palette_colour((1..256).map(|index| palettes.colour(physical, index)))
}

fn text_colour_for(background: Color32) -> Color32 {
    let brightness =
        u16::from(background.r()) + u16::from(background.g()) + u16::from(background.b());
    if brightness > 380 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

fn car_model_label(model: u8) -> String {
    match car_model_name(model) {
        Some(codename) => format!("{codename} ({model})"),
        None => format!("Model {model}"),
    }
}

fn car_rating_label(rating: u8) -> String {
    match car_rating_name(rating) {
        Some(name) => format!("{name} ({rating})"),
        None => format!("Rating {rating}"),
    }
}

fn selectable_list_row(
    ui: &mut egui::Ui,
    selected: bool,
    primary: &str,
    secondary: &str,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    let visuals = &ui.style().visuals;
    let fill = if selected {
        visuals.selection.bg_fill
    } else if response.hovered() {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.widgets.inactive.bg_fill
    };
    ui.painter()
        .rect_filled(rect, visuals.menu_corner_radius, fill);

    let text_colour = if selected {
        visuals.selection.stroke.color
    } else {
        visuals.text_color()
    };
    let secondary_colour = if selected {
        visuals.selection.stroke.color
    } else {
        visuals.weak_text_color()
    };
    ui.painter().text(
        rect.left_top() + Vec2::new(8.0, 7.0),
        egui::Align2::LEFT_TOP,
        primary,
        egui::FontId::proportional(14.0),
        text_colour,
    );
    ui.painter().text(
        rect.left_bottom() + Vec2::new(8.0, -7.0),
        egui::Align2::LEFT_BOTTOM,
        secondary,
        egui::FontId::proportional(11.0),
        secondary_colour,
    );

    response
}

fn car_door_label(index: usize, door: &StyCarDoor) -> String {
    let suffix = if door.bus() { " walk-in" } else { "" };
    format!("#{index}: ({}, {}){suffix}", door.adjusted_x(), door.y)
}

fn tile_group_label(group: Option<u8>) -> String {
    match group {
        None => "All tiles".to_string(),
        Some(0) => "Ungrouped".to_string(),
        Some(group) => match spec_material_name(group) {
            Some(material) => format!("{material} ({group})"),
            None => format!("Group {group}"),
        },
    }
}

fn sprite_category(sty: &StyFile, index: usize) -> Option<&'static str> {
    let bases = sty.sprite_graphic_bases()?;
    let counts = sty.sprite_graphic_counts()?;
    for category in 0..6 {
        let count = counts[category] as usize;
        if count == 0 {
            continue;
        }
        let start = bases[category] as usize;
        if index >= start && index < start + count {
            return Some(SPRITE_CATEGORIES[category]);
        }
    }
    None
}

fn glyph_label(glyph: usize) -> String {
    match char_for_glyph(glyph) {
        Some(ch) => format!("{glyph}  {ch}"),
        None if glyph == 94 => format!("{glyph}  (unused)"),
        None => glyph.to_string(),
    }
}

/// The `PALB` palette category that holds the shared remaps of a sprite
/// category, with the label used in the inspector.
fn sprite_category_remap_category(category: Option<&str>) -> Option<(usize, &'static str)> {
    match category {
        Some("Ped") => Some((3, "Ped")),
        Some("Code object") => Some((4, "Code object")),
        Some("Map object") => Some((5, "Map object")),
        Some("User") => Some((6, "User")),
        Some("Font") => Some((7, "Font")),
        _ => None,
    }
}

/// The shared remap palette of a `PALB` category.
fn remap_palette(category: usize, remap: u8) -> SpritePalette {
    match category {
        2 => SpritePalette::CarRemap(remap),
        3 => SpritePalette::PedRemap(remap),
        4 => SpritePalette::CodeObjectRemap(remap),
        5 => SpritePalette::MapObjectRemap(remap),
        6 => SpritePalette::UserRemap(remap),
        _ => SpritePalette::FontRemap(remap),
    }
}

/// The `PALB` palette category of a shared remap palette.
fn sprite_palette_category(palette: SpritePalette) -> Option<usize> {
    match palette {
        SpritePalette::Own => None,
        SpritePalette::CarRemap(_) => Some(2),
        SpritePalette::PedRemap(_) => Some(3),
        SpritePalette::CodeObjectRemap(_) => Some(4),
        SpritePalette::MapObjectRemap(_) => Some(5),
        SpritePalette::UserRemap(_) => Some(6),
        SpritePalette::FontRemap(_) => Some(7),
    }
}

/// The remap number of a shared remap palette.
fn sprite_palette_remap(palette: SpritePalette) -> Option<u8> {
    match palette {
        SpritePalette::Own => None,
        SpritePalette::CarRemap(remap)
        | SpritePalette::PedRemap(remap)
        | SpritePalette::CodeObjectRemap(remap)
        | SpritePalette::MapObjectRemap(remap)
        | SpritePalette::UserRemap(remap)
        | SpritePalette::FontRemap(remap) => Some(remap),
    }
}

fn fit_scale(width: f32, height: f32, max_width: f32, max_height: f32) -> f32 {
    let scale = (max_width / width.max(1.0)).min(max_height / height.max(1.0));
    if scale >= 1.0 {
        scale.floor().min(6.0)
    } else {
        scale.max(0.1)
    }
}

fn paint_checkerboard(ui: &egui::Ui, rect: Rect, square: f32) {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, CHECKER_DARK);

    let mut y = rect.top();
    let mut row = 0;
    while y < rect.bottom() {
        let mut x = rect.left();
        let mut column = 0;
        while x < rect.right() {
            if (row + column) % 2 == 0 {
                let cell = Rect::from_min_max(
                    egui::pos2(x, y),
                    egui::pos2(
                        (x + square).min(rect.right()),
                        (y + square).min(rect.bottom()),
                    ),
                );
                painter.rect_filled(cell, 0.0, CHECKER_LIGHT);
            }
            x += square;
            column += 1;
        }
        y += square;
        row += 1;
    }
}

fn format_bytes(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;

    let bytes = bytes as f64;
    if bytes >= MIB {
        format!("{:.1} MiB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes / KIB)
    } else {
        format!("{} B", bytes as usize)
    }
}

/// Read an environment variable, preferring the new `GTA_STYLE_VIEWER_*`
/// name and falling back to the legacy `STY_VIEWER_*` name.
fn env_var(new_name: &str, old_name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(new_name).or_else(|| std::env::var_os(old_name))
}

fn config_file() -> Option<PathBuf> {
    if let Some(path) = env_var("GTA_STYLE_VIEWER_CONFIG", "STY_VIEWER_CONFIG") {
        return Some(PathBuf::from(path));
    }

    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));

    base.map(|base| base.join("gta-style-viewer").join("last-file"))
}

fn restore_last_path() -> Option<PathBuf> {
    let saved = std::fs::read_to_string(config_file()?).ok()?;
    let path = PathBuf::from(saved.trim());
    path.is_file().then_some(path)
}

fn remember_last_path(path: &Path) {
    let Some(config) = config_file() else {
        return;
    };
    if let Some(parent) = config.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(config, path.to_string_lossy().as_bytes());
}

fn save_png_dialog(default_name: &str, title: &str) -> Option<PathBuf> {
    save_image_dialog(default_name, title, ExportFormat::Png)
}

fn save_image_dialog(default_name: &str, title: &str, format: ExportFormat) -> Option<PathBuf> {
    let (description, extension) = match format {
        ExportFormat::Png => ("PNG image", "png"),
        ExportFormat::Bmp => ("BMP image", "bmp"),
    };
    let path = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(description, &[extension])
        .set_file_name(default_name)
        .save_file()?;
    Some(if path.extension().is_none() {
        path.with_extension(extension)
    } else {
        path
    })
}

fn write_png(path: &Path, width: u32, height: u32, pixels: Vec<u8>) -> Result<(), String> {
    write_image(path, width, height, pixels, ExportFormat::Png)
}

fn write_image(
    path: &Path,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    format: ExportFormat,
) -> Result<(), String> {
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| "invalid image buffer".to_string())?;
    image
        .save_with_format(path, format.image_format())
        .map_err(|error| error.to_string())
}

fn apply_sheet_background(pixels: &mut [u8], background: SheetBackground, format: ExportFormat) {
    let Some(colour) = background.colour() else {
        return;
    };
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = pixel[3];
        if format == ExportFormat::Bmp || alpha != 255 {
            let alpha = f32::from(alpha) / 255.0;
            for channel in 0..3 {
                let source = f32::from(pixel[channel]) * alpha;
                let background = f32::from(colour[channel]);
                pixel[channel] = (source + background * (1.0 - alpha)).round() as u8;
            }
            pixel[3] = 255;
        }
    }
}

#[derive(Default)]
struct SheetRow {
    items: Vec<usize>,
    height: u32,
}

fn build_sheet(items: &[(u16, u16, Vec<u8>)]) -> Option<(u32, u32, Vec<u8>)> {
    if items.is_empty() {
        return None;
    }

    const PADDING: u32 = 2;
    const TARGET_WIDTH: u32 = 1024;

    let mut rows: Vec<SheetRow> = Vec::new();
    let mut current = SheetRow {
        items: Vec::new(),
        height: 0,
    };
    let mut current_width = 0u32;

    for (index, (width, height, _)) in items.iter().enumerate() {
        let width = *width as u32;
        let height = *height as u32;
        if width == 0 || height == 0 {
            continue;
        }
        if !current.items.is_empty() && current_width + PADDING + width > TARGET_WIDTH {
            rows.push(std::mem::take(&mut current));
            current_width = 0;
        }
        current_width += if current.items.is_empty() {
            width
        } else {
            PADDING + width
        };
        current.height = current.height.max(height);
        current.items.push(index);
    }
    if !current.items.is_empty() {
        rows.push(current);
    }
    if rows.is_empty() {
        return None;
    }

    let content_width = rows
        .iter()
        .map(|row| {
            row.items
                .iter()
                .map(|index| items[*index].0 as u32)
                .sum::<u32>()
                + PADDING * row.items.len().saturating_sub(1) as u32
        })
        .max()
        .unwrap_or(0);
    let width = content_width + PADDING * 2;
    let height = rows.iter().map(|row| row.height).sum::<u32>() + PADDING * (rows.len() as u32 + 1);
    let mut sheet = vec![0u8; (width * height * 4) as usize];

    let mut y = PADDING;
    for row in &rows {
        let mut x = PADDING;
        for index in &row.items {
            let (item_width, item_height, pixels) = &items[*index];
            let item_width = *item_width as u32;
            let item_height = *item_height as u32;
            if pixels.len() < (item_width * item_height * 4) as usize {
                continue;
            }

            for line in 0..item_height {
                let source = (line * item_width * 4) as usize;
                let destination = ((y + line) * width + x) as usize * 4;
                let length = (item_width * 4) as usize;
                sheet[destination..destination + length]
                    .copy_from_slice(&pixels[source..source + length]);
            }
            x += item_width + PADDING;
        }
        y += row.height + PADDING;
    }

    Some((width, height, sheet))
}

/// GTA1 CLUT entry size in bytes (256 entries × 4 bytes BGRA).
const PALETTE_BYTES_G24: usize = 256 * 4;

/// Average colour of a palette, for the palette-page buttons.
fn average_colour(colours: &[[u8; 3]]) -> Color32 {
    let mut r = 0u32;
    let mut g = 0u32;
    let mut b = 0u32;
    for colour in colours {
        r += colour[0] as u32;
        g += colour[1] as u32;
        b += colour[2] as u32;
    }
    let n = colours.len().max(1) as u32;
    Color32::from_rgb((r / n) as u8, (g / n) as u8, (b / n) as u8)
}

fn palette_png(colours: &[[u8; 3]]) -> (u32, u32, Vec<u8>) {
    const CELL: u32 = 16;
    const COLUMNS: u32 = 16;
    let rows = (colours.len() as u32).div_ceil(COLUMNS).max(1);
    let width = COLUMNS * CELL;
    let height = rows * CELL;
    let mut pixels = vec![0u8; (width * height * 4) as usize];

    for (index, colour) in colours.iter().enumerate() {
        let column = index as u32 % COLUMNS;
        let row = index as u32 / COLUMNS;
        for y in 0..CELL {
            for x in 0..CELL {
                let offset = (((row * CELL + y) * width + column * CELL + x) * 4) as usize;
                pixels[offset] = colour[0];
                pixels[offset + 1] = colour[1];
                pixels[offset + 2] = colour[2];
                pixels[offset + 3] = 255;
            }
        }
    }

    (width, height, pixels)
}

#[cfg(test)]
mod ui_tests {
    use super::*;

    fn run_frame(ctx: &egui::Context, mut add_contents: impl FnMut(&mut egui::Ui)) {
        ctx.run_ui(egui::RawInput::default(), &mut add_contents)
            .drop_without_applying_deltas();
    }

    fn push_section(data: &mut Vec<u8>, kind: &[u8; 4], section_data: &[u8]) {
        data.extend_from_slice(kind);
        data.extend_from_slice(&(section_data.len() as u32).to_le_bytes());
        data.extend_from_slice(section_data);
    }

    fn synthetic_sty() -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"GBST");
        file.extend_from_slice(&700u16.to_le_bytes());

        let mut ppal = vec![0u8; 65536];
        ppal[256 + 2] = 255; // colour 1 is red
        ppal[256 + 3] = 255;
        push_section(&mut file, b"PPAL", &ppal);

        // One user sprite and one font glyph.
        let mut sprb = Vec::new();
        for count in [0u16, 0, 0, 0, 1, 1] {
            sprb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"SPRB", &sprb);

        let mut fonb = Vec::new();
        fonb.extend_from_slice(&1u16.to_le_bytes());
        fonb.extend_from_slice(&1u16.to_le_bytes());
        push_section(&mut file, b"FONB", &fonb);

        push_section(&mut file, b"PALX", &vec![0u8; 32768]);

        let mut sprg = vec![0u8; 512];
        sprg[0] = 1;
        sprg[256] = 1;
        push_section(&mut file, b"SPRG", &sprg);

        let mut sprx = Vec::new();
        for data_ptr in [0u32, 256] {
            sprx.extend_from_slice(&data_ptr.to_le_bytes());
            sprx.push(1);
            sprx.push(1);
            sprx.extend_from_slice(&[0, 0]);
        }
        push_section(&mut file, b"SPRX", &sprx);

        let mut palb = Vec::new();
        for count in [0u16, 2, 0, 0, 0, 0, 0, 0] {
            palb.extend_from_slice(&count.to_le_bytes());
        }
        push_section(&mut file, b"PALB", &palb);

        file
    }

    fn pixel(sheet: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * width + x) * 4) as usize;
        [
            sheet[offset],
            sheet[offset + 1],
            sheet[offset + 2],
            sheet[offset + 3],
        ]
    }

    #[test]
    fn embeds_a_valid_app_icon() {
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("icon.png")).unwrap();
        assert!(icon.width > 0 && icon.height > 0);
        assert_eq!(
            icon.rgba.len(),
            icon.width as usize * icon.height as usize * 4
        );
    }

    #[test]
    fn pack_sheet_items_without_overlap() {
        let items = vec![
            (1u16, 1u16, vec![255, 0, 0, 255]),
            (1u16, 1u16, vec![0, 0, 255, 255]),
        ];
        let (width, height, sheet) = build_sheet(&items).unwrap();
        assert_eq!((width, height), (8, 5));
        assert_eq!(pixel(&sheet, width, 2, 2), [255, 0, 0, 255]);
        assert_eq!(pixel(&sheet, width, 5, 2), [0, 0, 255, 255]);
    }

    #[test]
    fn palette_png_has_16_by_16_cells() {
        let colours = (0..256)
            .map(|index| [index as u8, 0, 0])
            .collect::<Vec<_>>();
        let (width, height, sheet) = palette_png(&colours);
        assert_eq!((width, height), (256, 256));
        assert_eq!(pixel(&sheet, width, 0, 0), [0, 0, 0, 255]);
        assert_eq!(pixel(&sheet, width, 16, 0), [1, 0, 0, 255]);
        assert_eq!(pixel(&sheet, width, 0, 16), [16, 0, 0, 255]);
    }

    #[test]
    fn writes_exported_png_files() {
        let directory =
            std::env::temp_dir().join(format!("gta-style-viewer-png-test-{}", std::process::id()));
        let path = directory.join("export.png");
        std::fs::create_dir_all(&directory).unwrap();

        write_png(&path, 2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn writes_exported_bmp_files() {
        let directory =
            std::env::temp_dir().join(format!("gta-style-viewer-bmp-test-{}", std::process::id()));
        let path = directory.join("export.bmp");
        std::fs::create_dir_all(&directory).unwrap();

        write_image(
            &path,
            2,
            1,
            vec![255, 0, 0, 255, 0, 255, 0, 255],
            ExportFormat::Bmp,
        )
        .unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], b"BM");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn composites_sheet_backgrounds() {
        let mut transparent = vec![10, 20, 30, 0, 200, 100, 50, 128];
        apply_sheet_background(&mut transparent, SheetBackground::White, ExportFormat::Png);
        assert_eq!(transparent[0..4], [255, 255, 255, 255]);
        assert_eq!(transparent[4..8], [227, 177, 152, 255]);

        let mut opaque = vec![10, 20, 30, 255];
        apply_sheet_background(&mut opaque, SheetBackground::Black, ExportFormat::Bmp);
        assert_eq!(opaque, [10, 20, 30, 255]);
    }

    #[test]
    fn remembers_and_restores_the_last_file() {
        let directory =
            std::env::temp_dir().join(format!("gta-style-viewer-test-{}", std::process::id()));
        let config = directory.join("last-file");
        let sty = directory.join("example.sty");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(&sty, synthetic_sty()).unwrap();
        std::env::set_var("GTA_STYLE_VIEWER_CONFIG", &config);

        remember_last_path(&sty);
        assert_eq!(restore_last_path(), Some(sty.clone()));

        let app = App::new_inner(None, true);
        assert_eq!(app.loaded_path, Some(sty));
        assert!(app.sty.is_some());

        std::env::remove_var("GTA_STYLE_VIEWER_CONFIG");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn city_tiles_render_without_panicking() {
        let mut data = synthetic_sty();
        let mut tiles = vec![0u8; 65536];
        tiles[0] = 1;
        tiles[64] = 1;
        push_section(&mut data, b"TILE", &tiles);
        let sty = StyFile::parse(&data).unwrap();

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.palettes = sty.extract_palette_data();
        assert_eq!(sty.tile_count(), 16);
        app.tile_groups = sty.tile_groups();
        app.sty = Some(sty);
        app.selected_tile = 1;

        let ctx = egui::Context::default();
        run_frame(&ctx, |ui| app.tiles_tab(ui));
        assert!(app.tile_textures.contains_key(&1));
    }

    #[test]
    fn spec_group_filter_limits_visible_tiles() {
        let mut data = synthetic_sty();
        let mut tiles = vec![0u8; 65536];
        tiles[0] = 1;
        tiles[64] = 1;
        push_section(&mut data, b"TILE", &tiles);

        let mut spec = Vec::new();
        for group in SPEC_FIRST_GROUP..=10 {
            if group == 4 {
                spec.extend_from_slice(&1u16.to_le_bytes());
            }
            spec.extend_from_slice(&0u16.to_le_bytes());
        }
        push_section(&mut data, b"SPEC", &spec);
        let sty = StyFile::parse(&data).unwrap();

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.palettes = sty.extract_palette_data();
        app.tile_groups = sty.tile_groups();
        app.sty = Some(sty);
        app.selected_tile = 0;
        app.tile_group_filter = Some(4);

        let ctx = egui::Context::default();
        run_frame(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.tile_grid(ui));
        });
        assert_eq!(app.selected_tile, 1);
        assert!(app.tile_textures.contains_key(&1));
        assert!(!app.tile_textures.contains_key(&0));
        assert_eq!(tile_group_label(Some(4)), "WATER (4)");
    }

    #[test]
    fn sprite_category_filters_render_without_panicking() {
        fn car_record(model: u8, raw_sprite: u8, remaps: &[u8]) -> Vec<u8> {
            let mut record = vec![
                model,
                raw_sprite,
                24,
                48,
                remaps.len() as u8,
                0,
                0,
                20,
                0,
                0,
                0,
                0,
                0,
                0,
            ];
            record.extend_from_slice(remaps);
            record.push(0);
            record
        }

        let mut data = synthetic_sty();
        let mut cari = Vec::new();
        cari.extend(car_record(10, 1, &[1, 2]));
        cari.extend(car_record(11, 0, &[]));
        push_section(&mut data, b"CARI", &cari);
        push_section(&mut data, b"OBJI", &[7u8, 1u8]);
        let sty = StyFile::parse(&data).unwrap();

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.palettes = sty.extract_palette_data();
        app.car_infos = sty.car_infos();
        app.object_infos = sty.object_infos();
        app.sty = Some(sty);
        app.selected_sprite = 0;
        app.sprite_category_filter = Some(5);

        let ctx = egui::Context::default();
        app.sprite_palette = SpritePalette::CarRemap(99);
        run_frame(&ctx, |ui| app.sprites_tab(ui));
        assert_eq!(app.selected_sprite, 1);
        assert_eq!(app.sprite_palette, SpritePalette::Own);

        app.sprite_category_filter = Some(3);
        run_frame(&ctx, |ui| app.sprites_tab(ui));
        assert_eq!(app.selected_sprite, 1);

        app.selected_vehicle = 0;
        app.selected_sprite = 0;
        app.tab = Tab::Vehicles;
        run_frame(&ctx, |ui| app.vehicles_tab(ui));
        assert_eq!(app.selected_sprite, 0);
    }

    #[test]
    fn recycling_filter_limits_the_vehicle_list() {
        fn car_record(model: u8, raw_sprite: u8) -> Vec<u8> {
            vec![model, raw_sprite, 24, 48, 0, 0, 0, 20, 0, 0, 0, 0, 0, 0, 0]
        }

        let mut data = synthetic_sty();
        let mut cari = Vec::new();
        cari.extend(car_record(10, 1));
        cari.extend(car_record(11, 0));
        cari.extend(car_record(12, 0));
        push_section(&mut data, b"CARI", &cari);
        push_section(&mut data, b"RECY", &[10, 12, 255]);
        let sty = StyFile::parse(&data).unwrap();

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.palettes = sty.extract_palette_data();
        app.car_infos = sty.car_infos();
        app.sty = Some(sty);
        app.tab = Tab::Vehicles;

        let recycled = app.vehicle_recycled_flags();
        assert_eq!(recycled, vec![true, false, true]);
        assert_eq!(app.visible_vehicle_indices(&recycled), vec![0, 1, 2]);

        app.vehicle_filter = VehicleFilter::Recycled;
        assert_eq!(app.visible_vehicle_indices(&recycled), vec![0, 2]);

        app.vehicle_filter = VehicleFilter::NotRecycled;
        assert_eq!(app.visible_vehicle_indices(&recycled), vec![1]);

        // Selecting a recycled vehicle keeps the filter working.
        app.vehicle_filter = VehicleFilter::Recycled;
        app.selected_vehicle = 0;
        let ctx = egui::Context::default();
        run_frame(&ctx, |ui| app.vehicles_tab(ui));
        assert_eq!(app.selected_vehicle, 0);

        // Switching to the filter that hides it moves the selection.
        app.vehicle_filter = VehicleFilter::NotRecycled;
        run_frame(&ctx, |ui| app.vehicles_tab(ui));
        assert_eq!(app.selected_vehicle, 1);
    }

    #[test]
    fn toggling_vehicle_deltas_replaces_conflicting_selection() {
        let mut selected = Vec::new();
        toggle_vehicle_delta(&mut selected, 7);
        assert_eq!(selected, vec![7]);

        // Another state of the same door replaces the current one.
        toggle_vehicle_delta(&mut selected, 8);
        assert_eq!(selected, vec![8]);

        // A dent is a different part and can be combined.
        toggle_vehicle_delta(&mut selected, 2);
        assert_eq!(selected, vec![8, 2]);

        // Selecting a conflicting door replaces only the door.
        toggle_vehicle_delta(&mut selected, 7);
        assert_eq!(selected, vec![2, 7]);

        // Clicking a selected delta removes it.
        toggle_vehicle_delta(&mut selected, 2);
        assert_eq!(selected, vec![7]);
        toggle_vehicle_delta(&mut selected, 7);
        assert!(selected.is_empty());
    }

    #[test]
    fn export_deltas_only_omits_the_vehicle_body() {
        // Without a delta selection, the normal vehicle is exported.
        assert!(vehicle_export_overlay(&[], true, true));
        assert!(vehicle_export_overlay(&[], false, true));

        // With deltas selected, the export checkbox overrides the preview toggle.
        assert!(!vehicle_export_overlay(&[2], true, true));
        assert!(!vehicle_export_overlay(&[2], false, true));
        assert!(vehicle_export_overlay(&[2], true, false));
        assert!(!vehicle_export_overlay(&[2], false, false));
    }

    #[test]
    fn font_remap_selection_is_validated_against_the_file() {
        let sty = StyFile::parse(&synthetic_sty()).unwrap();
        let mut palettes = sty.extract_palette_data().unwrap();

        let mut app = App::new_inner(None, false);
        app.font_remap = Some(3);
        app.palettes = Some(palettes.clone());
        app.validate_font_remap();
        assert_eq!(app.font_remap, None);
        assert_eq!(app.font_palette(), SpritePalette::Own);

        palettes.counts[7] = 2;
        app.palettes = Some(palettes);
        app.font_remap = Some(1);
        app.validate_font_remap();
        assert_eq!(app.font_remap, Some(1));
        assert_eq!(app.font_palette(), SpritePalette::FontRemap(1));

        app.font_remap = Some(2);
        app.validate_font_remap();
        assert_eq!(app.font_remap, None);
    }

    #[test]
    fn renders_text_lines_to_a_rgba_image() {
        let sty = StyFile::parse(&synthetic_sty()).unwrap();
        let palettes = sty.extract_palette_data().unwrap();
        let lines = vec![TextLine {
            pieces: vec![TextPiece::Glyph {
                font: 0,
                glyph: 0,
                size: Vec2::new(4.0, 4.0),
            }],
            width: 4.0,
            height: 4.0,
        }];

        let (width, height, pixels) = render_text_preview(
            &sty,
            &palettes,
            &lines,
            SpritePalette::Own,
            TextAlignment::Left,
        )
        .expect("text should render");
        assert_eq!((width, height), (36, 36));
        assert_eq!(pixel(&pixels, width, 16, 16), [255, 0, 0, 255]);
        assert_eq!(pixel(&pixels, width, 0, 0), [0, 0, 0, 0]);

        let fallback = vec![TextLine {
            pieces: vec![TextPiece::Fallback {
                text: "?".to_string(),
                font_id: egui::FontId::proportional(4.0),
                size: Vec2::new(4.0, 4.0),
            }],
            width: 4.0,
            height: 4.0,
        }];
        let (width, _, pixels) = render_text_preview(
            &sty,
            &palettes,
            &fallback,
            SpritePalette::Own,
            TextAlignment::Left,
        )
        .expect("fallback should render");
        assert_eq!(pixel(&pixels, width, 18, 18), [150, 150, 150, 255]);

        assert!(render_text_preview(
            &sty,
            &palettes,
            &[TextLine {
                pieces: Vec::new(),
                width: 0.0,
                height: 0.0,
            }],
            SpritePalette::Own,
            TextAlignment::Left,
        )
        .is_none());
    }

    #[test]
    fn composes_vehicle_and_turret_sprites() {
        let vehicle = StySprite {
            width: 2,
            height: 2,
            pixels: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
            ],
        };
        let (width, height, pixels) = compose_vehicle_sprites(&vehicle, None);
        assert_eq!((width, height), (2, 2));
        assert_eq!(pixels, vehicle.pixels);

        let turret_info = StyCarTurret {
            model: 17,
            object_id: 278,
            x_offset: 0,
            y_offset: 0,
            rotation: std::f32::consts::PI,
        };
        let turret = StySprite {
            width: 2,
            height: 1,
            pixels: vec![255, 0, 0, 255, 0, 255, 0, 255],
        };
        let (width, height, pixels) =
            compose_vehicle_sprites(&vehicle, Some(&(&turret_info, turret)));
        assert_eq!((width, height), (2, 2));
        // The turret is rotated by 180° and drawn over the top-left of the car.
        assert_eq!(pixel(&pixels, width, 0, 0), [0, 255, 0, 255]);
        assert_eq!(pixel(&pixels, width, 1, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn every_tab_renders_without_panicking() {
        let data = synthetic_sty();
        let sty = StyFile::parse(&data).unwrap();

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.palettes = sty.extract_palette_data();
        app.sty = Some(sty);
        app.preview_text = "! !\n!?".to_string();

        let ctx = egui::Context::default();
        for tab in [
            Tab::Fonts,
            Tab::Sprites,
            Tab::Vehicles,
            Tab::Tiles,
            Tab::Palettes,
            Tab::Text,
            Tab::Overview,
        ] {
            app.tab = tab;
            run_frame(&ctx, |ui| match tab {
                Tab::Fonts => app.fonts_tab(ui),
                Tab::Sprites => app.sprites_tab(ui),
                Tab::Vehicles => app.vehicles_tab(ui),
                Tab::Tiles => app.tiles_tab(ui),
                Tab::Palettes => app.palettes_tab(ui),
                Tab::Text => {
                    egui::CentralPanel::default().show(ui, |ui| app.text_tab(ui));
                }
                Tab::Overview => {
                    egui::CentralPanel::default().show(ui, |ui| app.overview(ui));
                }
            });
        }
    }

    #[test]
    fn every_tab_renders_with_playstation_data() {
        let data = sty::synthetic_ps1();
        let sty = StyFile::parse(&data).unwrap();
        assert_eq!(sty.kind(), StyKind::PlayStation);

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.palettes = sty.extract_palette_data();
        app.car_infos = sty.car_infos();
        app.object_infos = sty.object_infos();
        app.tile_groups = sty.tile_groups();
        app.sty = Some(sty);
        app.preview_text = "! !\n!?".to_string();

        let ctx = egui::Context::default();
        for tab in [
            Tab::Fonts,
            Tab::Sprites,
            Tab::Vehicles,
            Tab::Tiles,
            Tab::Palettes,
            Tab::Text,
            Tab::Overview,
        ] {
            app.tab = tab;
            run_frame(&ctx, |ui| match tab {
                Tab::Fonts => app.fonts_tab(ui),
                Tab::Sprites => app.sprites_tab(ui),
                Tab::Vehicles => app.vehicles_tab(ui),
                Tab::Tiles => app.tiles_tab(ui),
                Tab::Palettes => app.palettes_tab(ui),
                Tab::Text => {
                    egui::CentralPanel::default().show(ui, |ui| app.text_tab(ui));
                }
                Tab::Overview => {
                    egui::CentralPanel::default().show(ui, |ui| app.overview(ui));
                }
            });
        }
    }

    #[test]
    fn gta1_tabs_render_without_panicking() {
        // Build a synthetic G24 via the gta1 module's test helper path:
        // parse a synthetic GRY (smaller) through the public API.
        let data = gta1_test_synthetic_gry();
        let style = gta1::parse_style(&data).unwrap();
        assert_eq!(style.kind, gta1::Gta1Kind::Gry);
        assert!(style.tile_count() > 256);
        assert_eq!(style.car_count(), 1);
        assert_eq!(style.sprite_count(), 1);
        assert_eq!(style.car_sprite_index(0), Some(0));
        let sprite = style.decode_sprite(0).unwrap();
        assert_eq!((sprite.width, sprite.height), (8, 8));
        assert!(sprite.has_visible_pixels());

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.gta1 = Some(style);
        app.tab = Tab::Tiles;

        let ctx = egui::Context::default();
        for tab in [
            Tab::Tiles,
            Tab::Sprites,
            Tab::Vehicles,
            Tab::Palettes,
            Tab::Overview,
        ] {
            app.tab = tab;
            run_frame(&ctx, |ui| match tab {
                Tab::Tiles => app.tiles_tab(ui),
                Tab::Sprites => app.sprites_tab(ui),
                Tab::Vehicles => app.vehicles_tab(ui),
                Tab::Palettes => app.palettes_tab(ui),
                Tab::Overview => {
                    egui::CentralPanel::default().show(ui, |ui| app.overview(ui));
                }
                _ => {}
            });
        }
    }

    /// Build a small synthetic GRY file for UI tests (mirrors gta1::tests).
    fn gta1_test_synthetic_gry() -> Vec<u8> {
        const TILE_BYTES: usize = 4096;
        let side_tiles = 4usize;
        let lid_tiles = 2usize;
        let total_blocks = side_tiles + lid_tiles;
        let extra = (4 - (total_blocks % 4)) % 4;
        let tile_data_size = (total_blocks + extra) * TILE_BYTES;

        // One car (vtype 4 = standard car, model 1, one door) and one 8x8
        // sprite in the Car category (sprite_numbers[5] = 1).
        let mut car = vec![0u8; 174 + 8];
        car[0..6].copy_from_slice(&[32i16, 64i16, 10i16].map(|v| v.to_le_bytes()).concat());
        car[6..8].copy_from_slice(&0i16.to_le_bytes()); // spr_num
        car[106] = 4; // vtype: standard car
        car[107] = 1; // model: Bug
        car[172..174].copy_from_slice(&1i16.to_le_bytes()); // one door
        let car_size = car.len() as u32;

        let mut sprite_info = vec![0u8; 12];
        sprite_info[0] = 8; // width
        sprite_info[1] = 8; // height
        sprite_info[2] = 0; // delta count
        sprite_info[4..6].copy_from_slice(&64u16.to_le_bytes()); // size
        let sprite_info_size = sprite_info.len() as u32;

        let sprite_graphics = vec![200u8; 64];
        let sprite_graphics_size = sprite_graphics.len() as u32;

        let mut sprite_numbers = vec![0u16; 21];
        sprite_numbers[5] = 1; // Car category
        let sprite_numbers_size = (sprite_numbers.len() * 2) as u32;

        let mut data = Vec::new();
        let fields: [u32; 13] = [
            gta1::GRY_VERSION,
            (side_tiles * TILE_BYTES) as u32,
            (lid_tiles * TILE_BYTES) as u32,
            0,
            0,
            768,
            65536,
            1024,
            0,
            car_size,
            sprite_info_size,
            sprite_graphics_size,
            sprite_numbers_size,
        ];
        for field in &fields {
            data.extend_from_slice(&field.to_le_bytes());
        }
        let tile_data = vec![1u8; tile_data_size];
        data.extend_from_slice(&tile_data);
        data.extend_from_slice(&vec![32u8; 768]); // palette: all mid-grey 6-bit
        let mut remaps = vec![0u8; 65536];
        for (i, byte) in remaps.iter_mut().enumerate().take(256) {
            *byte = i as u8;
        }
        data.extend_from_slice(&remaps);
        data.extend_from_slice(&[0u8; 1024]);
        data.extend_from_slice(&car);
        data.extend_from_slice(&sprite_info);
        data.extend_from_slice(&sprite_graphics);
        for number in &sprite_numbers {
            data.extend_from_slice(&number.to_le_bytes());
        }
        data
    }

    #[test]
    fn fon_font_tabs_render_without_panicking() {
        let data = synthetic_fon();
        let fon = fon::parse(&data).unwrap();
        assert!(!fon.is_image_set());

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.fon = Some(fon);
        app.preview_text = "HELLO\n123!?".to_string();

        let ctx = egui::Context::default();
        for tab in [Tab::Fonts, Tab::Text, Tab::Overview] {
            app.tab = tab;
            run_frame(&ctx, |ui| match tab {
                Tab::Fonts => app.fonts_tab(ui),
                Tab::Text => {
                    egui::CentralPanel::default().show(ui, |ui| app.text_tab(ui));
                }
                Tab::Overview => {
                    egui::CentralPanel::default().show(ui, |ui| app.overview(ui));
                }
                _ => {}
            });
        }
    }

    #[test]
    fn fon_image_set_tabs_render_without_panicking() {
        // Two 64×64 entries → image set.
        let mut data = vec![2u8, 64u8];
        for _ in 0..2 {
            data.push(64u8);
            data.extend(std::iter::repeat_n(1u8, 64 * 64));
        }
        data.extend_from_slice(&vec![200u8; 768]);
        let fon = fon::parse(&data).unwrap();
        assert!(fon.is_image_set());

        let mut app = App::new_inner(None, false);
        app.file_size = data.len();
        app.fon = Some(fon);
        app.tab = Tab::Tiles;

        let ctx = egui::Context::default();
        for tab in [
            Tab::Tiles,
            Tab::Sprites,
            Tab::Vehicles,
            Tab::Palettes,
            Tab::Overview,
        ] {
            app.tab = tab;
            run_frame(&ctx, |ui| match tab {
                Tab::Tiles => app.tiles_tab(ui),
                Tab::Sprites => app.sprites_tab(ui),
                Tab::Vehicles => app.vehicles_tab(ui),
                Tab::Palettes => app.palettes_tab(ui),
                Tab::Overview => {
                    egui::CentralPanel::default().show(ui, |ui| app.overview(ui));
                }
                _ => {}
            });
        }
    }

    /// Build a small synthetic FON font: 4 entries of height 4.
    fn synthetic_fon() -> Vec<u8> {
        let height = 4u8;
        let widths = [2u8, 3, 3, 2];
        let mut data = vec![widths.len() as u8, height];
        for (i, w) in widths.iter().enumerate() {
            data.push(*w);
            data.extend(std::iter::repeat_n(
                (i + 1) as u8,
                usize::from(*w) * usize::from(height),
            ));
        }
        let mut palette = [0u8; 768];
        for i in 1..=4usize {
            palette[i * 3] = 255;
        }
        data.extend_from_slice(&palette);
        data
    }
}
