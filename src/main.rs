//! A small, standalone viewer for GTA2 STY style files.
//!
//! Phase 1 focuses on the frontend style `fstyle.sty`: load a file, show its
//! sections, list the fonts and browse their glyphs. The viewer reads a file
//! chosen by the user and never contains or downloads game data.

mod sty;

use eframe::egui::{
    self, Color32, ColorImage, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::path::PathBuf;
use sty::{char_for_glyph, PaletteData, StyFile};

const GLYPH_CELL: f32 = 84.0;
const CHECKER_LIGHT: Color32 = Color32::from_rgb(67, 67, 67);
const CHECKER_DARK: Color32 = Color32::from_rgb(48, 48, 48);

fn main() -> eframe::Result {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 820.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "GTA2 STY Viewer",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(initial_path)))),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Fonts,
    Overview,
}

struct App {
    path_field: String,
    loaded_path: Option<PathBuf>,
    file_size: usize,
    sty: Option<StyFile>,
    palettes: Option<PaletteData>,
    error: Option<String>,
    tab: Tab,
    selected_font: usize,
    selected_glyph: usize,
    zoom: f32,
    hide_empty: bool,
    glyph_textures: HashMap<(usize, usize), TextureHandle>,
    glyph_visibility: HashMap<(usize, usize), bool>,
}

impl App {
    fn new(initial_path: Option<PathBuf>) -> Self {
        let mut app = Self {
            path_field: String::new(),
            loaded_path: None,
            file_size: 0,
            sty: None,
            palettes: None,
            error: None,
            tab: Tab::Fonts,
            selected_font: 0,
            selected_glyph: 0,
            zoom: 3.0,
            hide_empty: false,
            glyph_textures: HashMap::new(),
            glyph_visibility: HashMap::new(),
        };

        let default_path = PathBuf::from("data/fstyle.sty");
        let path = initial_path.or_else(|| default_path.exists().then_some(default_path));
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
                self.palettes = None;
                self.glyph_textures.clear();
                self.glyph_visibility.clear();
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
                    "Palette sections are missing; sprites cannot be decoded.".to_string()
                });
                self.sty = Some(sty);
                self.palettes = palettes;
                self.loaded_path = Some(path);
                self.selected_font = 0;
                self.selected_glyph = 0;
                self.glyph_textures.clear();
                self.glyph_visibility.clear();
            }
            Err(error) => {
                self.sty = None;
                self.palettes = None;
                self.glyph_textures.clear();
                self.glyph_visibility.clear();
                self.loaded_path = Some(path);
                self.error = Some(error);
            }
        }
    }

    fn ensure_glyph_texture(
        &mut self,
        ctx: &egui::Context,
        font: usize,
        glyph: usize,
    ) -> Option<TextureHandle> {
        let key = (font, glyph);
        if let Some(texture) = self.glyph_textures.get(&key) {
            return Some(texture.clone());
        }

        let sprite = self
            .sty
            .as_ref()?
            .parse_font_glyph(self.palettes.as_ref()?, font, glyph)?;
        let image = ColorImage::from_rgba_unmultiplied(
            [sprite.width as usize, sprite.height as usize],
            &sprite.pixels,
        );
        let texture = ctx.load_texture(
            format!("glyph-{font}-{glyph}"),
            image,
            TextureOptions::NEAREST,
        );
        self.glyph_textures.insert(key, texture.clone());
        Some(texture)
    }

    fn glyph_visible(&mut self, font: usize, glyph: usize) -> bool {
        let key = (font, glyph);
        if let Some(visible) = self.glyph_visibility.get(&key) {
            return *visible;
        }

        let visible = match (&self.sty, &self.palettes) {
            (Some(sty), Some(palettes)) => sty
                .parse_font_glyph(palettes, font, glyph)
                .map(|sprite| sprite.has_visible_pixels())
                .unwrap_or(false),
            _ => false,
        };
        self.glyph_visibility.insert(key, visible);
        visible
    }

    fn toolbar(&mut self, ctx: &egui::Context) {
        let mut load_requested = false;

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.label("STY file");
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.path_field)
                        .hint_text("Path to fstyle.sty or another .sty file")
                        .desired_width((ui.available_width() - 90.0).max(220.0)),
                );
                let entered =
                    edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if ui.button("Load").clicked() || entered {
                    load_requested = true;
                }
            });

            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Fonts, "Fonts");
                ui.selectable_value(&mut self.tab, Tab::Overview, "Overview");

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
                            .map(|sty| format!("GBST v{}", sty.version))
                            .unwrap_or_else(|| "not parsed".to_string()),
                    ));
                }
            });

            if let Some(error) = &self.error {
                ui.colored_label(Color32::from_rgb(235, 110, 110), error);
            }
            ui.add_space(3.0);
        });

        if load_requested {
            let path = self.path_field.trim().to_string();
            if path.is_empty() {
                self.error = Some("Enter the path to a .sty file.".to_string());
            } else {
                self.load_path(PathBuf::from(path));
            }
        }
    }

    fn fonts_tab(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("font-list")
            .resizable(true)
            .default_width(190.0)
            .show(ctx, |ui| self.font_list(ui));

        egui::SidePanel::right("glyph-inspector")
            .resizable(true)
            .default_width(320.0)
            .show(ctx, |ui| self.glyph_inspector(ui));

        egui::CentralPanel::default().show(ctx, |ui| self.glyph_grid(ui));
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
                let label = if font.size <= 2 {
                    format!("Font {index}\n{} slot (placeholder)", font.size)
                } else {
                    format!("Font {index}\n{} glyph slots", font.size)
                };
                if ui
                    .add_sized(
                        [ui.available_width(), 40.0],
                        egui::SelectableLabel::new(self.selected_font == index, label),
                    )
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

        ui.horizontal(|ui| {
            ui.heading(format!("Font {}", self.selected_font));
            ui.label(format!(
                "{} glyph slots  •  sprite base {}",
                font.size, font.base
            ));
            ui.separator();
            ui.checkbox(&mut self.hide_empty, "Hide empty slots");
        });
        ui.label("Click a glyph to inspect it. Checkerboard = transparency.");
        ui.add_space(4.0);

        let font_index = self.selected_font;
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
                    if let Some(texture) = self.ensure_glyph_texture(ui.ctx(), font, glyph) {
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
            let char_label = glyph_label(glyph);
            let sprite_index = sty.font_glyph_sprite_index(font_index, glyph);
            let entry = sprite_index.and_then(|index| sty.sprite_entry(index));
            let virtual_palette = sprite_index.and_then(|index| {
                self.palettes
                    .as_ref()
                    .map(|palettes| palettes.sprite_base().wrapping_add(index as u16))
            });
            let physical_palette = virtual_palette.and_then(|virtual_palette| {
                self.palettes
                    .as_ref()
                    .and_then(|palettes| palettes.physical_palette(virtual_palette))
            });
            let sprite = self
                .palettes
                .as_ref()
                .and_then(|palettes| sty.parse_font_glyph(palettes, font_index, glyph));

            (
                font,
                font_index,
                glyph,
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

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.zoom, 1.0..=8.0).integer());
        });
        ui.add_space(4.0);

        if let Some(sprite) = sprite.filter(|sprite| sprite.has_visible_pixels()) {
            if let Some(texture) = self.ensure_glyph_texture(ui.ctx(), font_index, glyph) {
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

    fn overview(&mut self, ui: &mut egui::Ui) {
        let Some(sty) = &self.sty else {
            ui.heading("No file loaded");
            ui.add_space(8.0);
            ui.label("Open a .sty file with the field above, or drag one onto this window.");
            return;
        };

        ui.heading("File overview");
        ui.add_space(4.0);

        egui::Grid::new("file-overview")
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

                ui.label("Version");
                ui.monospace(format!("GBST v{}", sty.version));
                ui.end_row();

                ui.label("File size");
                ui.monospace(format_bytes(self.file_size));
                ui.end_row();

                ui.label("Sections");
                ui.monospace(sty.sections.len().to_string());
                ui.end_row();

                ui.label("Sprite entries");
                ui.monospace(sty.sprite_index_count().to_string());
                ui.end_row();

                ui.label("Fonts");
                ui.monospace(sty.fonts().len().to_string());
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.separator();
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
                for section in &sty.sections {
                    ui.monospace(section.name());
                    ui.monospace(format_bytes(section.data.len()));
                    ui.end_row();
                }
            });

        ui.add_space(8.0);
        ui.separator();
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
                    for (index, name) in names.iter().enumerate() {
                        ui.label(*name);
                        ui.monospace(counts[index].to_string());
                        ui.monospace(bases[index].to_string());
                        ui.end_row();
                    }
                });
        } else {
            ui.label("No SPRB sprite section.");
        }

        ui.add_space(8.0);
        ui.separator();
        ui.heading("Fonts");
        ui.add_space(4.0);

        let fonts = sty.fonts();
        if fonts.is_empty() {
            ui.label("No FONB font section.");
        } else {
            egui::Grid::new("font-table")
                .num_columns(3)
                .striped(true)
                .spacing([20.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Font");
                    ui.strong("Base");
                    ui.strong("Glyph slots");
                    ui.end_row();
                    for (index, font) in fonts.iter().enumerate() {
                        ui.label(format!("Font {index}"));
                        ui.monospace(font.base.to_string());
                        ui.monospace(font.size.to_string());
                        ui.end_row();
                    }
                });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.heading("Palettes");
        ui.add_space(4.0);

        if let Some(palettes) = &self.palettes {
            egui::Grid::new("palette-table")
                .num_columns(3)
                .spacing([20.0, 4.0])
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

                    ui.label("PPAL size");
                    ui.monospace(format_bytes(palettes.ppal.len()));
                    ui.end_row();
                });
        } else {
            ui.label("No PALB/PALX/PPAL palette data.");
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .find_map(|file| file.path.clone())
        });
        if let Some(path) = dropped {
            self.load_path(path);
        }

        self.toolbar(ctx);

        match self.tab {
            Tab::Fonts => self.fonts_tab(ctx),
            Tab::Overview => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.overview(ui));
                });
            }
        }
    }
}

fn glyph_label(glyph: usize) -> String {
    match char_for_glyph(glyph) {
        Some(ch) => format!("{glyph}  {ch}"),
        None if glyph == 94 => format!("{glyph}  (unused)"),
        None => glyph.to_string(),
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
