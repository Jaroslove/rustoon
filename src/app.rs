use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, Sense, TextureHandle, Vec2};
use std::collections::VecDeque;

use crate::animation::{Animation, Layer};
use crate::export::{
    export_gif, export_mp4, export_png_sequence, ffmpeg_version, load_project, save_project,
    Mp4Settings,
};
use crate::rig::{Piece, Rig};
use crate::tools::{
    draw_ellipse, draw_line, draw_rect, erase_line, flood_fill, PixelSnapshot, Tool,
};

const UNDO_LIMIT: usize = 50;

pub struct RustoonApp {
    anim: Animation,
    current_frame: usize,
    current_layer: usize,

    // Tool state
    tool: Tool,
    color: [f32; 4], // RGBA 0..1
    brush_size: f32,

    // Stroke tracking
    last_pos: Option<(i32, i32)>,
    stroke_start: Option<(i32, i32)>,
    preview_pixels: Option<Vec<u8>>, // for line/rect/ellipse preview

    // Undo stack per frame (outer vec = frame index)
    undo_stacks: Vec<VecDeque<PixelSnapshot>>,
    redo_stacks: Vec<VecDeque<PixelSnapshot>>,

    // Playback
    playing: bool,
    play_time: f64,

    // Onion skin
    onion_skin: bool,
    onion_prev_count: usize,
    onion_next_count: usize,
    onion_opacity: f32,

    // Cached textures [frame_idx]
    textures: Vec<Option<TextureHandle>>,
    dirty: Vec<bool>,

    // Canvas view
    zoom: f32,
    pan: Vec2,

    // UI state
    status_msg: String,
    show_new_dialog: bool,
    new_width: u32,
    new_height: u32,
    new_fps: f32,
    new_name: String,

    // MP4 export dialog
    show_mp4_dialog: bool,
    mp4_settings: Mp4Settings,
    mp4_ffmpeg_version: String, // cached on dialog open
    mp4_export_error: String,

    // Rigging system
    rig_mode: bool, // false = drawing mode, true = rigging mode
    rig: Option<Rig>,
    selected_piece: Option<usize>,     // Selected piece in library
    selected_transform: Option<usize>, // Selected instance in current frame
    transform_mode: TransformMode,
}

#[derive(PartialEq, Clone, Copy)]
enum TransformMode {
    Move,
    Rotate,
    Scale,
}

impl RustoonApp {
    pub fn new(_cc: &eframe::CreationContext) -> Self {
        let anim = Animation::new("Untitled", 480, 270, 12.0);
        let frame_count = anim.frame_count();
        Self {
            anim,
            current_frame: 0,
            current_layer: 0,
            tool: Tool::Pen,
            color: [0.0, 0.0, 0.0, 1.0],
            brush_size: 3.0,
            last_pos: None,
            stroke_start: None,
            preview_pixels: None,
            undo_stacks: vec![VecDeque::new(); frame_count],
            redo_stacks: vec![VecDeque::new(); frame_count],
            playing: false,
            play_time: 0.0,
            onion_skin: true,
            onion_prev_count: 2,
            onion_next_count: 1,
            onion_opacity: 0.35,
            textures: vec![None; frame_count],
            dirty: vec![true; frame_count],
            zoom: 1.0,
            pan: Vec2::ZERO,
            status_msg: String::from("Welcome to Rustoon!"),
            show_new_dialog: false,
            new_width: 480,
            new_height: 270,
            new_fps: 12.0,
            new_name: String::from("Untitled"),
            show_mp4_dialog: false,
            mp4_settings: Mp4Settings::default(),
            mp4_ffmpeg_version: String::new(),
            mp4_export_error: String::new(),
            rig_mode: false,
            rig: None,
            selected_piece: None,
            selected_transform: None,
            transform_mode: TransformMode::Move,
        }
    }

    fn push_undo(&mut self) {
        let fi = self.current_frame;
        let li = self.current_layer;
        if fi < self.anim.frames.len() && li < self.anim.frames[fi].layers.len() {
            let snap = PixelSnapshot::capture(&self.anim.frames[fi].layers[li]);
            if self.undo_stacks[fi].len() >= UNDO_LIMIT {
                self.undo_stacks[fi].pop_front();
            }
            self.undo_stacks[fi].push_back(snap);
            self.redo_stacks[fi].clear();
        }
    }

    fn undo(&mut self) {
        let fi = self.current_frame;
        let li = self.current_layer;
        if let Some(snap) = self.undo_stacks[fi].pop_back() {
            if fi < self.anim.frames.len() && li < self.anim.frames[fi].layers.len() {
                let cur = PixelSnapshot::capture(&self.anim.frames[fi].layers[li]);
                self.redo_stacks[fi].push_back(cur);
                snap.restore(&mut self.anim.frames[fi].layers[li]);
                self.dirty[fi] = true;
            }
        }
    }

    fn redo(&mut self) {
        let fi = self.current_frame;
        let li = self.current_layer;
        if let Some(snap) = self.redo_stacks[fi].pop_back() {
            if fi < self.anim.frames.len() && li < self.anim.frames[fi].layers.len() {
                let cur = PixelSnapshot::capture(&self.anim.frames[fi].layers[li]);
                self.undo_stacks[fi].push_back(cur);
                snap.restore(&mut self.anim.frames[fi].layers[li]);
                self.dirty[fi] = true;
            }
        }
    }

    fn sync_frame_count(&mut self) {
        let n = self.anim.frame_count();
        self.textures.resize(n, None);
        self.dirty.resize(n, true);
        self.undo_stacks.resize(n, VecDeque::new());
        self.redo_stacks.resize(n, VecDeque::new());
        if self.current_frame >= n {
            self.current_frame = n.saturating_sub(1);
        }
    }

    fn draw_color(&self) -> [u8; 4] {
        [
            (self.color[0] * 255.0) as u8,
            (self.color[1] * 255.0) as u8,
            (self.color[2] * 255.0) as u8,
            (self.color[3] * 255.0) as u8,
        ]
    }

    fn update_texture(&mut self, ctx: &egui::Context) {
        let w = self.anim.width as usize;
        let h = self.anim.height as usize;
        let fi = self.current_frame;

        if !self.dirty[fi] && self.textures[fi].is_some() {
            return;
        }

        // Build composited image: white background + onion + current frame
        let mut composite = vec![255u8; w * h * 4];

        // Onion skin: previous frames (red tint)
        if self.onion_skin {
            for back in 1..=self.onion_prev_count {
                if fi >= back {
                    let pf = &self.anim.frames[fi - back];
                    let pix = pf.flatten(self.anim.width, self.anim.height);
                    let alpha = self.onion_opacity / back as f32;
                    blend_tinted(&mut composite, &pix, [255, 80, 80], alpha);
                }
            }
            // Next frames (blue tint)
            for fwd in 1..=self.onion_next_count {
                if fi + fwd < self.anim.frame_count() {
                    let nf = &self.anim.frames[fi + fwd];
                    let pix = nf.flatten(self.anim.width, self.anim.height);
                    let alpha = self.onion_opacity / fwd as f32;
                    blend_tinted(&mut composite, &pix, [80, 80, 255], alpha);
                }
            }
        }

        // Current frame flat (with optional preview overlay)
        let current_flat = if let Some(ref prev) = self.preview_pixels {
            prev.clone()
        } else {
            self.anim.frames[fi].flatten(self.anim.width, self.anim.height)
        };
        blend_normal(&mut composite, &current_flat);

        let color_image = ColorImage::from_rgba_unmultiplied([w, h], &composite);
        let tex = ctx.load_texture("canvas", color_image, egui::TextureOptions::NEAREST);
        self.textures[fi] = Some(tex);
        self.dirty[fi] = false;
    }

    fn canvas_to_pixel(&self, canvas_rect: Rect, screen_pos: Pos2) -> (i32, i32) {
        let local = screen_pos - canvas_rect.min;
        let px = (local.x / (canvas_rect.width() / self.anim.width as f32)) as i32;
        let py = (local.y / (canvas_rect.height() / self.anim.height as f32)) as i32;
        (px, py)
    }

    fn show_new_project_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_new_dialog {
            return;
        }
        egui::Window::new("New project")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("new_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Name");
                        ui.text_edit_singleline(&mut self.new_name);
                        ui.end_row();
                        ui.label("Width");
                        ui.add(egui::DragValue::new(&mut self.new_width).range(64..=3840));
                        ui.end_row();
                        ui.label("Height");
                        ui.add(egui::DragValue::new(&mut self.new_height).range(64..=2160));
                        ui.end_row();
                        ui.label("FPS");
                        ui.add(
                            egui::DragValue::new(&mut self.new_fps)
                                .range(1.0..=60.0)
                                .speed(0.5),
                        );
                        ui.end_row();
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Create").clicked() {
                        self.anim = Animation::new(
                            self.new_name.clone(),
                            self.new_width,
                            self.new_height,
                            self.new_fps,
                        );
                        self.current_frame = 0;
                        self.current_layer = 0;
                        self.undo_stacks = vec![VecDeque::new()];
                        self.redo_stacks = vec![VecDeque::new()];
                        self.textures = vec![None];
                        self.dirty = vec![true];
                        self.show_new_dialog = false;
                        self.status_msg = format!("New project '{}' created", self.new_name);
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_new_dialog = false;
                    }
                });
            });
    }

    fn show_mp4_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_mp4_dialog {
            return;
        }

        let mut open = true;
        egui::Window::new("Export MP4")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .min_width(420.0)
            .open(&mut open)
            .show(ctx, |ui| {
                // ffmpeg availability banner
                if self.mp4_ffmpeg_version.is_empty() {
                    ui.colored_label(
                        egui::Color32::from_rgb(200, 80, 40),
                        "⚠ ffmpeg not detected on PATH",
                    );
                } else {
                    ui.colored_label(
                        egui::Color32::from_rgb(40, 160, 80),
                        format!("✔ {}", self.mp4_ffmpeg_version),
                    );
                }
                ui.add_space(6.0);

                egui::Grid::new("mp4_grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Codec");
                        egui::ComboBox::from_id_source("codec_cb")
                            .selected_text(&self.mp4_settings.codec)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.mp4_settings.codec,
                                    "libx264".into(),
                                    "libx264 — H.264 (broadest compatibility)",
                                );
                                ui.selectable_value(
                                    &mut self.mp4_settings.codec,
                                    "libx265".into(),
                                    "libx265 — H.265 / HEVC (smaller file)",
                                );
                                ui.selectable_value(
                                    &mut self.mp4_settings.codec,
                                    "libvpx-vp9".into(),
                                    "libvpx-vp9 — VP9 (open, good quality)",
                                );
                            });
                        ui.end_row();

                        ui.label("Quality (CRF)");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Slider::new(&mut self.mp4_settings.crf, 0..=51)
                                    .show_value(true),
                            );
                            ui.label(if self.mp4_settings.crf <= 18 {
                                "🟢 high"
                            } else if self.mp4_settings.crf <= 28 {
                                "🟡 medium"
                            } else {
                                "🔴 low"
                            });
                        });
                        ui.end_row();

                        ui.label("Pixel format");
                        egui::ComboBox::from_id_source("pixfmt_cb")
                            .selected_text(&self.mp4_settings.pix_fmt)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.mp4_settings.pix_fmt,
                                    "yuv420p".into(),
                                    "yuv420p — best compatibility",
                                );
                                ui.selectable_value(
                                    &mut self.mp4_settings.pix_fmt,
                                    "yuv444p".into(),
                                    "yuv444p — no chroma subsampling",
                                );
                                ui.selectable_value(
                                    &mut self.mp4_settings.pix_fmt,
                                    "yuv420p10le".into(),
                                    "yuv420p10le — 10-bit",
                                );
                            });
                        ui.end_row();

                        ui.label("Background");
                        ui.horizontal(|ui| {
                            // Inline hex color edit + live swatch
                            ui.add(
                                egui::TextEdit::singleline(&mut self.mp4_settings.bg_color)
                                    .desired_width(80.0)
                                    .hint_text("ffffff"),
                            );
                            // Render a small swatch
                            if let Some([r, g, b]) = parse_hex_swatch(&self.mp4_settings.bg_color) {
                                let (swatch_rect, _) = ui.allocate_exact_size(
                                    egui::Vec2::new(24.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    swatch_rect,
                                    3.0,
                                    egui::Color32::from_rgb(r, g, b),
                                );
                                ui.painter().rect_stroke(
                                    swatch_rect,
                                    3.0,
                                    egui::Stroke::new(0.5, egui::Color32::from_gray(120)),
                                );
                            }
                            ui.label("hex (composited under transparent pixels)");
                        });
                        ui.end_row();

                        ui.label("Extra flags");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.mp4_settings.extra_flags)
                                .desired_width(260.0)
                                .hint_text("-movflags +faststart"),
                        );
                        ui.end_row();
                    });

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);

                // Info line
                let total_ticks: u32 = self.anim.frames.iter().map(|f| f.hold).sum();
                ui.label(format!(
                    "{} animation frames  ·  {} total ticks  ·  {:.2}s  ·  {}×{}  ·  {}fps",
                    self.anim.frame_count(),
                    total_ticks,
                    self.anim.total_duration(),
                    self.anim.width,
                    self.anim.height,
                    self.anim.fps,
                ));
                ui.add_space(6.0);

                if !self.mp4_export_error.is_empty() {
                    egui::ScrollArea::vertical()
                        .max_height(100.0)
                        .show(ui, |ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(200, 60, 40),
                                &self.mp4_export_error,
                            );
                        });
                    ui.add_space(4.0);
                }

                ui.horizontal(|ui| {
                    let export_enabled = !self.mp4_ffmpeg_version.is_empty();
                    if ui
                        .add_enabled(export_enabled, egui::Button::new("🎬 Export…"))
                        .clicked()
                    {
                        let settings = self.mp4_settings.clone();
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("MP4 video", &["mp4"])
                            .set_file_name(format!("{}.mp4", self.anim.name))
                            .save_file()
                        {
                            match export_mp4(&self.anim, &path, &settings) {
                                Ok(_) => {
                                    self.status_msg = format!("MP4 exported → {:?}", path);
                                    self.mp4_export_error.clear();
                                    self.show_mp4_dialog = false;
                                }
                                Err(e) => {
                                    self.mp4_export_error = e.0;
                                }
                            }
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_mp4_dialog = false;
                        self.mp4_export_error.clear();
                    }
                });
            });

        if !open {
            self.show_mp4_dialog = false;
            self.mp4_export_error.clear();
        }
    }

    fn show_toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            // Tools
            for t in [
                Tool::Pen,
                Tool::Brush,
                Tool::Eraser,
                Tool::Fill,
                Tool::Line,
                Tool::Rectangle,
                Tool::Ellipse,
                Tool::Eyedropper,
            ] {
                let selected = self.tool == t;
                let btn = egui::Button::new(
                    egui::RichText::new(format!("{} {}", t.icon(), t.name())).size(12.0),
                )
                .selected(selected);
                if ui.add(btn).clicked() {
                    self.tool = t;
                }
            }

            ui.separator();

            // Color picker
            let mut c32 = Color32::from_rgba_unmultiplied(
                (self.color[0] * 255.0) as u8,
                (self.color[1] * 255.0) as u8,
                (self.color[2] * 255.0) as u8,
                (self.color[3] * 255.0) as u8,
            );
            if ui.color_edit_button_srgba(&mut c32).changed() {
                self.color = [
                    c32.r() as f32 / 255.0,
                    c32.g() as f32 / 255.0,
                    c32.b() as f32 / 255.0,
                    c32.a() as f32 / 255.0,
                ];
            }

            ui.separator();

            ui.label("Size:");
            ui.add(egui::Slider::new(&mut self.brush_size, 1.0..=40.0).show_value(true));

            ui.separator();

            // Zoom
            ui.label("Zoom:");
            if ui.small_button("−").clicked() {
                self.zoom = (self.zoom - 0.25).max(0.25);
            }
            ui.label(format!("{:.0}%", self.zoom * 100.0));
            if ui.small_button("+").clicked() {
                self.zoom = (self.zoom + 0.25).min(8.0);
            }
            if ui.small_button("Fit").clicked() {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }

            ui.separator();

            // Undo / Redo
            let can_undo = !self.undo_stacks[self.current_frame].is_empty();
            let can_redo = !self.redo_stacks[self.current_frame].is_empty();
            if ui
                .add_enabled(can_undo, egui::Button::new("↩ Undo"))
                .clicked()
                || ctx.input(|i| i.key_pressed(egui::Key::Z) && i.modifiers.ctrl)
            {
                self.undo();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("↪ Redo"))
                .clicked()
                || ctx.input(|i| i.key_pressed(egui::Key::Y) && i.modifiers.ctrl)
            {
                self.redo();
            }
        });
    }

    fn show_timeline(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // Playback controls
            let play_label = if self.playing {
                "⏸ Pause"
            } else {
                "▶ Play"
            };
            if ui.button(play_label).clicked() {
                self.playing = !self.playing;
                if self.playing {
                    self.play_time = self.current_frame as f64 / self.anim.fps as f64;
                }
            }
            if ui.button("⏮ First").clicked() {
                self.current_frame = 0;
                self.playing = false;
            }
            if ui.button("⏭ Last").clicked() {
                self.current_frame = self.anim.frame_count().saturating_sub(1);
                self.playing = false;
            }

            ui.separator();
            ui.label(format!(
                "Frame {}/{} | {:.1}s",
                self.current_frame + 1,
                self.anim.frame_count(),
                self.anim.total_duration()
            ));

            ui.separator();
            ui.label("FPS:");
            ui.add(
                egui::DragValue::new(&mut self.anim.fps)
                    .range(1.0..=60.0)
                    .speed(0.5),
            );

            ui.separator();
            ui.checkbox(&mut self.onion_skin, "Onion skin");
            if self.onion_skin {
                ui.label("Prev:");
                ui.add(egui::DragValue::new(&mut self.onion_prev_count).range(0..=5));
                ui.label("Next:");
                ui.add(egui::DragValue::new(&mut self.onion_next_count).range(0..=5));
                ui.label("α:");
                ui.add(egui::Slider::new(&mut self.onion_opacity, 0.05..=0.8).show_value(false));
            }
        });

        ui.add_space(4.0);

        // Frame strip (scrollable)
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for fi in 0..self.anim.frame_count() {
                    let is_current = fi == self.current_frame;
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(64.0, 48.0), Sense::click());

                    let painter = ui.painter_at(rect);
                    let bg = if is_current {
                        Color32::from_rgb(80, 130, 220)
                    } else {
                        Color32::from_rgb(60, 60, 60)
                    };
                    painter.rect_filled(rect, 4.0, bg);

                    // Tiny thumbnail
                    if let Some(tex) = &self.textures[fi] {
                        painter.image(
                            tex.id(),
                            rect.shrink(2.0),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }

                    painter.text(
                        rect.left_bottom() + Vec2::new(2.0, -2.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{}", fi + 1),
                        egui::FontId::monospace(9.0),
                        Color32::WHITE,
                    );

                    if resp.clicked() {
                        self.current_frame = fi;
                        self.playing = false;
                    }
                }

                // Add frame button
                if ui.button("＋ Frame").clicked() {
                    let fi = self.current_frame;
                    self.anim.add_frame_after(fi);
                    self.current_frame = fi + 1;
                    self.sync_frame_count();
                }
                if ui.button("⧉ Dupe").clicked() {
                    let fi = self.current_frame;
                    self.anim.duplicate_frame(fi);
                    self.current_frame = fi + 1;
                    self.sync_frame_count();
                }
                if ui.button("🗑 Del").clicked() {
                    let fi = self.current_frame;
                    self.anim.remove_frame(fi);
                    self.sync_frame_count();
                    self.dirty[self.current_frame] = true;
                }
            });
        });
    }

    fn show_layer_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Layers");
        let fi = self.current_frame;
        let n_layers = self.anim.frames[fi].layers.len();

        for li in (0..n_layers).rev() {
            let is_cur = li == self.current_layer;
            let layer = &mut self.anim.frames[fi].layers[li];
            ui.horizontal(|ui| {
                let sel = ui.selectable_label(is_cur, &layer.name);
                if sel.clicked() {
                    self.current_layer = li;
                }
                if ui.checkbox(&mut layer.visible, "").changed() {
                    self.dirty[fi] = true;
                }
                ui.label("👁");
            });
        }

        ui.add_space(4.0);
        if ui.button("＋ Layer").clicked() {
            let fi = self.current_frame;
            self.anim.add_layer(fi);
            self.current_layer = self.anim.frames[fi].layers.len() - 1;
        }
        if ui.button("🗑 Layer").clicked() {
            let fi = self.current_frame;
            let li = self.current_layer;
            self.anim.remove_layer(fi, li);
            if self.current_layer >= self.anim.frames[fi].layers.len() {
                self.current_layer = self.anim.frames[fi].layers.len().saturating_sub(1);
            }
            self.dirty[fi] = true;
        }
    }

    fn show_canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.update_texture(ctx);

        let available = ui.available_size();
        let canvas_w = self.anim.width as f32 * self.zoom;
        let canvas_h = self.anim.height as f32 * self.zoom;

        // Center the canvas in the available space
        let offset = Vec2::new(
            ((available.x - canvas_w) * 0.5 + self.pan.x).max(0.0),
            ((available.y - canvas_h) * 0.5 + self.pan.y).max(0.0),
        );

        let canvas_rect =
            Rect::from_min_size(ui.min_rect().min + offset, Vec2::new(canvas_w, canvas_h));

        let (resp, painter) = ui.allocate_painter(available, Sense::click_and_drag());

        // Checkerboard background
        let checker_size = 16.0;
        let cols = (canvas_w / checker_size).ceil() as usize + 1;
        let rows = (canvas_h / checker_size).ceil() as usize + 1;
        for row in 0..rows {
            for col in 0..cols {
                let c = if (row + col) % 2 == 0 {
                    Color32::from_gray(200)
                } else {
                    Color32::from_gray(160)
                };
                let r = Rect::from_min_size(
                    canvas_rect.min
                        + Vec2::new(col as f32 * checker_size, row as f32 * checker_size),
                    Vec2::splat(checker_size),
                )
                .intersect(canvas_rect);
                if r.is_positive() {
                    painter.rect_filled(r, 0.0, c);
                }
            }
        }

        // Draw canvas texture
        if let Some(tex) = &self.textures[self.current_frame] {
            painter.image(
                tex.id(),
                canvas_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        // Border around canvas
        painter.rect_stroke(
            canvas_rect,
            0.0,
            egui::Stroke::new(1.0, Color32::from_gray(100)),
        );

        // Handle pan with middle mouse or space+drag
        let is_panning = ctx.input(|i| i.key_down(egui::Key::Space));
        if is_panning && resp.dragged() {
            self.pan += resp.drag_delta();
        }

        // Scroll to zoom
        let scroll_delta = ctx.input(|i| i.smooth_scroll_delta.y);
        if resp.hovered() && scroll_delta.abs() > 0.1 {
            let factor = 1.0 + scroll_delta * 0.01;
            self.zoom = (self.zoom * factor).clamp(0.1, 16.0);
        }

        // Drawing
        if !is_panning && resp.hovered() {
            if let Some(pos) = resp.hover_pos() {
                if canvas_rect.contains(pos) {
                    let (px, py) = self.canvas_to_pixel(canvas_rect, pos);
                    let fi = self.current_frame;
                    let li = self.current_layer;
                    let w = self.anim.width;
                    let h = self.anim.height;
                    let color = self.draw_color();
                    let size = self.brush_size;

                    if resp.drag_started() {
                        self.push_undo();
                        self.stroke_start = Some((px, py));
                        self.last_pos = Some((px, py));

                        match self.tool {
                            Tool::Fill => {
                                flood_fill(
                                    &mut self.anim.frames[fi].layers[li],
                                    px,
                                    py,
                                    w,
                                    h,
                                    color,
                                );
                                self.dirty[fi] = true;
                            }
                            Tool::Eyedropper => {
                                let idx = ((py.max(0) as u32 * w + px.max(0) as u32) * 4) as usize;
                                let pix = &self.anim.frames[fi].layers[li].pixels;
                                if idx + 3 < pix.len() {
                                    self.color = [
                                        pix[idx] as f32 / 255.0,
                                        pix[idx + 1] as f32 / 255.0,
                                        pix[idx + 2] as f32 / 255.0,
                                        pix[idx + 3] as f32 / 255.0,
                                    ];
                                }
                            }
                            Tool::Pen | Tool::Brush => {
                                draw_line(
                                    &mut self.anim.frames[fi].layers[li],
                                    px,
                                    py,
                                    px,
                                    py,
                                    w,
                                    h,
                                    color,
                                    size,
                                );
                                self.dirty[fi] = true;
                            }
                            Tool::Eraser => {
                                erase_line(
                                    &mut self.anim.frames[fi].layers[li],
                                    px,
                                    py,
                                    px,
                                    py,
                                    w,
                                    h,
                                    size,
                                );
                                self.dirty[fi] = true;
                            }
                            _ => {}
                        }
                    }

                    if resp.dragged() {
                        if let Some((lx, ly)) = self.last_pos {
                            match self.tool {
                                Tool::Pen | Tool::Brush => {
                                    draw_line(
                                        &mut self.anim.frames[fi].layers[li],
                                        lx,
                                        ly,
                                        px,
                                        py,
                                        w,
                                        h,
                                        color,
                                        size,
                                    );
                                    self.dirty[fi] = true;
                                    self.last_pos = Some((px, py));
                                }
                                Tool::Eraser => {
                                    erase_line(
                                        &mut self.anim.frames[fi].layers[li],
                                        lx,
                                        ly,
                                        px,
                                        py,
                                        w,
                                        h,
                                        size,
                                    );
                                    self.dirty[fi] = true;
                                    self.last_pos = Some((px, py));
                                }
                                Tool::Line | Tool::Rectangle | Tool::Ellipse => {
                                    // Preview: restore to pre-stroke state then draw shape
                                    if let Some(snap) = self.undo_stacks[fi].back() {
                                        let mut tmp =
                                            self.anim.frames[fi].layers[li].pixels.clone();
                                        std::mem::swap(
                                            &mut tmp,
                                            &mut self.anim.frames[fi].layers[li].pixels,
                                        );
                                        let (sx, sy) = self.stroke_start.unwrap_or((px, py));
                                        match self.tool {
                                            Tool::Line => draw_line(
                                                &mut self.anim.frames[fi].layers[li],
                                                sx,
                                                sy,
                                                px,
                                                py,
                                                w,
                                                h,
                                                color,
                                                size,
                                            ),
                                            Tool::Rectangle => draw_rect(
                                                &mut self.anim.frames[fi].layers[li],
                                                sx,
                                                sy,
                                                px,
                                                py,
                                                w,
                                                h,
                                                color,
                                                size,
                                            ),
                                            Tool::Ellipse => draw_ellipse(
                                                &mut self.anim.frames[fi].layers[li],
                                                (sx + px) / 2,
                                                (sy + py) / 2,
                                                ((px - sx).abs() / 2).max(1),
                                                ((py - sy).abs() / 2).max(1),
                                                w,
                                                h,
                                                color,
                                                size,
                                            ),
                                            _ => {}
                                        }
                                        // Save preview, restore original
                                        let preview =
                                            self.anim.frames[fi].layers[li].pixels.clone();
                                        self.anim.frames[fi].layers[li].pixels = tmp;
                                        self.preview_pixels = Some(preview);
                                        self.dirty[fi] = true;
                                        let _ = snap; // suppress warning
                                    }
                                }
                                _ => {}
                            }
                        }
                    }

                    if resp.drag_stopped() {
                        // Commit shape tools
                        if matches!(self.tool, Tool::Line | Tool::Rectangle | Tool::Ellipse) {
                            if let Some(prev) = self.preview_pixels.take() {
                                let (sx, sy) = self.stroke_start.unwrap_or((px, py));
                                match self.tool {
                                    Tool::Line => draw_line(
                                        &mut self.anim.frames[fi].layers[li],
                                        sx,
                                        sy,
                                        px,
                                        py,
                                        w,
                                        h,
                                        color,
                                        size,
                                    ),
                                    Tool::Rectangle => draw_rect(
                                        &mut self.anim.frames[fi].layers[li],
                                        sx,
                                        sy,
                                        px,
                                        py,
                                        w,
                                        h,
                                        color,
                                        size,
                                    ),
                                    Tool::Ellipse => draw_ellipse(
                                        &mut self.anim.frames[fi].layers[li],
                                        (sx + px) / 2,
                                        (sy + py) / 2,
                                        ((px - sx).abs() / 2).max(1),
                                        ((py - sy).abs() / 2).max(1),
                                        w,
                                        h,
                                        color,
                                        size,
                                    ),
                                    _ => {}
                                }
                                let _ = prev;
                            }
                        }
                        self.preview_pixels = None;
                        self.stroke_start = None;
                        self.last_pos = None;
                        self.dirty[fi] = true;
                    }
                }
            }
        }
    }

    fn show_rig_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Rig Mode");

        if self.rig.is_none() {
            if ui.button("Create New Rig").clicked() {
                self.rig = Some(Rig::new(&self.anim.name, self.anim.width, self.anim.height));
            }
            return;
        }

        let rig = self.rig.as_mut().unwrap();

        ui.separator();
        ui.label("Pieces Library:");

        egui::ScrollArea::vertical()
            .max_height(150.0)
            .show(ui, |ui| {
                for (idx, piece) in rig.pieces.iter_mut().enumerate() {
                    let is_selected = self.selected_piece == Some(idx);
                    ui.horizontal(|ui| {
                        if ui.selectable_label(is_selected, &piece.name).clicked() {
                            self.selected_piece = Some(idx);
                        }
                        ui.checkbox(&mut piece.visible, "👁");
                    });

                    if is_selected {
                        ui.horizontal(|ui| {
                            ui.label("Pivot X:");
                            ui.add(
                                egui::Slider::new(&mut piece.pivot_x, 0.0..=1.0).show_value(true),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Pivot Y:");
                            ui.add(
                                egui::Slider::new(&mut piece.pivot_y, 0.0..=1.0).show_value(true),
                            );
                        });
                        self.dirty[self.current_frame] = true;
                    }
                }
            });

        ui.add_space(4.0);

        if ui.button("➕ Create Piece from Current Layer").clicked() {
            let fi = self.current_frame;
            let li = self.current_layer;
            if fi < self.anim.frames.len() && li < self.anim.frames[fi].layers.len() {
                let layer = &self.anim.frames[fi].layers[li];
                if let Some(piece) = Piece::from_layer_auto_crop(
                    format!("Piece {}", rig.pieces.len() + 1),
                    layer,
                    self.anim.width,
                    self.anim.height,
                ) {
                    let piece_idx = rig.add_piece(piece);
                    self.selected_piece = Some(piece_idx);
                    self.status_msg = "Piece created!".into();
                }
            }
        }

        ui.separator();
        ui.label("Interpolation:");
        egui::ComboBox::from_id_source("interp_type")
            .selected_text(format!("{:?}", rig.interpolation))
            .show_ui(ui, |ui| {
                use crate::rig::InterpolationType;
                ui.selectable_value(&mut rig.interpolation, InterpolationType::Linear, "Linear");
                ui.selectable_value(&mut rig.interpolation, InterpolationType::EaseIn, "Ease In");
                ui.selectable_value(
                    &mut rig.interpolation,
                    InterpolationType::EaseOut,
                    "Ease Out",
                );
                ui.selectable_value(
                    &mut rig.interpolation,
                    InterpolationType::EaseInOut,
                    "Ease In/Out",
                );
            });

        ui.separator();
        ui.label("Transform Mode:");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.transform_mode, TransformMode::Move, "Move");
            ui.selectable_value(&mut self.transform_mode, TransformMode::Rotate, "Rotate");
            ui.selectable_value(&mut self.transform_mode, TransformMode::Scale, "Scale");
        });

        if let Some(piece_idx) = self.selected_piece {
            if ui.button("Add Instance to Frame").clicked() {
                rig.add_piece_instance(
                    self.current_frame,
                    piece_idx,
                    self.anim.width as f32 / 2.0,
                    self.anim.height as f32 / 2.0,
                );
                self.dirty[self.current_frame] = true;
            }
        }

        ui.separator();
        ui.label("Instances in Current Frame:");

        if self.current_frame < rig.frames.len() {
            let is_keyframe = rig.frames[self.current_frame].is_keyframe;
            ui.checkbox(
                &mut rig.frames[self.current_frame].is_keyframe,
                "🔑 Keyframe",
            );

            let frame = &mut rig.frames[self.current_frame];

            egui::ScrollArea::vertical()
                .max_height(200.0)
                .show(ui, |ui| {
                    let transforms_len = frame.transforms.len(); // immutable borrow, done before any mutable borrow
                    for (idx, transform) in frame.transforms.iter_mut().enumerate() {
                        let is_selected = self.selected_transform == Some(idx);

                        ui.group(|ui| {
                            if transform.piece_index < rig.pieces.len() {
                                let piece_name = &rig.pieces[transform.piece_index].name;
                                if ui.selectable_label(is_selected, piece_name).clicked() {
                                    self.selected_transform = Some(idx);
                                }

                                if is_selected {
                                    ui.add(
                                        egui::Slider::new(
                                            &mut transform.x,
                                            0.0..=self.anim.width as f32,
                                        )
                                        .text("X"),
                                    );
                                    ui.add(
                                        egui::Slider::new(
                                            &mut transform.y,
                                            0.0..=self.anim.height as f32,
                                        )
                                        .text("Y"),
                                    );

                                    let mut rot_deg = transform.rotation.to_degrees();
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut rot_deg, -180.0..=180.0)
                                                .text("Rotation"),
                                        )
                                        .changed()
                                    {
                                        transform.rotation = rot_deg.to_radians();
                                    }

                                    ui.add(
                                        egui::Slider::new(&mut transform.scale_x, 0.1..=3.0)
                                            .text("Scale X"),
                                    );
                                    ui.add(
                                        egui::Slider::new(&mut transform.scale_y, 0.1..=3.0)
                                            .text("Scale Y"),
                                    );
                                    ui.add(
                                        egui::Slider::new(&mut transform.z_order, -10..=10)
                                            .text("Z-Order"),
                                    );

                                    // Parent/child hierarchy
                                    ui.horizontal(|ui| {
                                        ui.label("Parent:");
                                        let parent_text = if let Some(p) = transform.parent_index {
                                            format!("Instance {}", p)
                                        } else {
                                            "None".to_string()
                                        };
                                        egui::ComboBox::from_id_source(format!("parent_{}", idx))
                                            .selected_text(parent_text)
                                            .show_ui(ui, |ui| {
                                                if ui
                                                    .selectable_label(
                                                        transform.parent_index.is_none(),
                                                        "None",
                                                    )
                                                    .clicked()
                                                {
                                                    transform.parent_index = None;
                                                }
                                                for i in 0..transforms_len {
                                                    // use precomputed length
                                                    if i != idx {
                                                        if ui
                                                            .selectable_label(
                                                                transform.parent_index == Some(i),
                                                                format!("Instance {}", i),
                                                            )
                                                            .clicked()
                                                        {
                                                            transform.parent_index = Some(i);
                                                        }
                                                    }
                                                }
                                            });
                                    });

                                    self.dirty[self.current_frame] = true;
                                }
                            }
                        });
                    }
                });
        }

        ui.separator();
        if ui.button("🎬 Render Rig to Animation").clicked() {
            self.render_rig_to_animation();
        }
    }

    fn render_rig_to_animation(&mut self) {
        if let Some(rig) = &self.rig {
            for (fi, rig_frame) in rig.frames.iter().enumerate() {
                if fi >= self.anim.frames.len() {
                    break;
                }

                let rendered = rig.render_frame(fi);

                // Create or update a layer for the rig output
                let anim_frame = &mut self.anim.frames[fi];
                if anim_frame.layers.is_empty() {
                    anim_frame.layers.push(Layer::new(
                        "Rig Output",
                        self.anim.width,
                        self.anim.height,
                    ));
                }

                anim_frame.layers[0].pixels = rendered;
                self.dirty[fi] = true;
            }

            self.status_msg = "Rig rendered to animation!".into();
        }
    }

    fn update_rig_canvas(&mut self, ctx: &egui::Context) {
        if !self.rig_mode || self.rig.is_none() {
            return;
        }

        let rig = self.rig.as_ref().unwrap();
        let rendered = rig.render_frame(self.current_frame);

        let w = self.anim.width as usize;
        let h = self.anim.height as usize;
        let mut composite = vec![255u8; w * h * 4]; // White background

        // Blend rendered rig
        for i in (0..composite.len()).step_by(4) {
            let src_a = rendered[i + 3] as f32 / 255.0;
            if src_a > 0.0 {
                for c in 0..3 {
                    composite[i + c] = ((rendered[i + c] as f32 * src_a)
                        + (composite[i + c] as f32 * (1.0 - src_a)))
                        as u8;
                }
                composite[i + 3] = 255;
            }
        }

        let color_image = egui::ColorImage::from_rgba_unmultiplied([w, h], &composite);
        let tex = ctx.load_texture("rig_canvas", color_image, egui::TextureOptions::NEAREST);
        self.textures[self.current_frame] = Some(tex);
    }
}

/// Parse a hex color string for the background swatch in the MP4 dialog
fn parse_hex_swatch(s: &str) -> Option<[u8; 3]> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Alpha-blend src over dst (normal mode)
fn blend_normal(dst: &mut [u8], src: &[u8]) {
    let n = dst.len().min(src.len());
    let mut i = 0;
    while i + 3 < n {
        let src_a = src[i + 3] as f32 / 255.0;
        if src_a > 0.0 {
            let dst_a = dst[i + 3] as f32 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a > 0.0 {
                for c in 0..3 {
                    let s = src[i + c] as f32 / 255.0;
                    let d = dst[i + c] as f32 / 255.0;
                    let v = (s * src_a + d * dst_a * (1.0 - src_a)) / out_a;
                    dst[i + c] = (v * 255.0).round() as u8;
                }
                dst[i + 3] = (out_a * 255.0).round() as u8;
            }
        }
        i += 4;
    }
}

/// Alpha-blend src over dst with a color tint and given alpha multiplier
fn blend_tinted(dst: &mut [u8], src: &[u8], tint: [u8; 3], alpha_mul: f32) {
    let n = dst.len().min(src.len());
    let mut i = 0;
    while i + 3 < n {
        let src_a = (src[i + 3] as f32 / 255.0) * alpha_mul;
        if src_a > 0.001 {
            let dst_a = dst[i + 3] as f32 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a > 0.0 {
                for c in 0..3 {
                    let s = tint[c] as f32 / 255.0;
                    let d = dst[i + c] as f32 / 255.0;
                    let v = (s * src_a + d * dst_a * (1.0 - src_a)) / out_a;
                    dst[i + c] = (v * 255.0).round() as u8;
                }
                dst[i + 3] = (out_a * 255.0).round() as u8;
            }
        }
        i += 4;
    }
}

impl eframe::App for RustoonApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Playback
        if self.playing {
            let now = ctx.input(|i| i.time);
            let dt = now - self.play_time;
            let spf = 1.0 / self.anim.fps as f64;
            if dt >= spf {
                let ticks = (dt / spf) as usize;
                self.play_time += ticks as f64 * spf;
                // Advance by ticks accounting for hold
                let mut t = ticks;
                while t > 0 {
                    let hold = self.anim.frames[self.current_frame].hold as usize;
                    if t >= hold {
                        t -= hold;
                        self.current_frame = (self.current_frame + 1) % self.anim.frame_count();
                    } else {
                        break;
                    }
                }
            }
            ctx.request_repaint();
        }

        // Keyboard shortcuts
        if ctx.input(|i| i.key_pressed(egui::Key::Z) && i.modifiers.ctrl && !i.modifiers.shift) {
            self.undo();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Z) && i.modifiers.ctrl && i.modifiers.shift)
            || ctx.input(|i| i.key_pressed(egui::Key::Y) && i.modifiers.ctrl)
        {
            self.redo();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight) && !self.playing) {
            self.current_frame =
                (self.current_frame + 1).min(self.anim.frame_count().saturating_sub(1));
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft) && !self.playing) {
            self.current_frame = self.current_frame.saturating_sub(1);
        }

        // Update texture
        if self.rig_mode {
            self.update_rig_canvas(ctx);
        } else {
            self.update_texture(ctx);
        }

        // Top menu bar
        egui::TopBottomPanel::top("menubar").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New…").clicked() {
                        self.show_new_dialog = true;
                        ui.close_menu();
                    }
                    if ui.button("Open project…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Rustoon project", &["roon"])
                            .pick_file()
                        {
                            match load_project(&path) {
                                Ok(a) => {
                                    let n = a.frame_count();
                                    self.anim = a;
                                    self.current_frame = 0;
                                    self.current_layer = 0;
                                    self.undo_stacks = vec![VecDeque::new(); n];
                                    self.redo_stacks = vec![VecDeque::new(); n];
                                    self.textures = vec![None; n];
                                    self.dirty = vec![true; n];
                                    self.status_msg = "Project loaded".into();
                                }
                                Err(e) => self.status_msg = format!("Error: {e}"),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Save project…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Rustoon project", &["roon"])
                            .set_file_name(format!("{}.roon", self.anim.name))
                            .save_file()
                        {
                            match save_project(&self.anim, &path) {
                                Ok(_) => self.status_msg = "Project saved".into(),
                                Err(e) => self.status_msg = format!("Save error: {e}"),
                            }
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Export PNG sequence…").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            match export_png_sequence(&self.anim, &dir) {
                                Ok(_) => {
                                    self.status_msg = format!(
                                        "Exported {} frames to {:?}",
                                        self.anim.frame_count(),
                                        dir
                                    )
                                }
                                Err(e) => self.status_msg = format!("Export error: {e}"),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Export GIF…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("GIF", &["gif"])
                            .set_file_name(format!("{}.gif", self.anim.name))
                            .save_file()
                        {
                            match export_gif(&self.anim, &path) {
                                Ok(_) => self.status_msg = "GIF exported".into(),
                                Err(e) => self.status_msg = format!("Export error: {e}"),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Export MP4…").clicked() {
                        self.mp4_ffmpeg_version = ffmpeg_version().unwrap_or_default();
                        self.mp4_export_error.clear();
                        self.show_mp4_dialog = true;
                        ui.close_menu();
                    }
                });

                ui.menu_button("Animation", |ui| {
                    if ui.button("Add frame after current").clicked() {
                        let fi = self.current_frame;
                        self.anim.add_frame_after(fi);
                        self.current_frame = fi + 1;
                        self.sync_frame_count();
                        ui.close_menu();
                    }
                    if ui.button("Duplicate current frame").clicked() {
                        let fi = self.current_frame;
                        self.anim.duplicate_frame(fi);
                        self.current_frame = fi + 1;
                        self.sync_frame_count();
                        ui.close_menu();
                    }
                    if ui.button("Delete current frame").clicked() {
                        let fi = self.current_frame;
                        self.anim.remove_frame(fi);
                        self.sync_frame_count();
                        self.dirty[self.current_frame] = true;
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Clear current layer").clicked() {
                        let fi = self.current_frame;
                        let li = self.current_layer;
                        self.push_undo();
                        self.anim.frames[fi].layers[li].clear();
                        self.dirty[fi] = true;
                        ui.close_menu();
                    }
                });

                ui.menu_button("View", |ui| {
                    if ui.button("Zoom In (+)").clicked() {
                        self.zoom = (self.zoom + 0.25).min(16.0);
                        ui.close_menu();
                    }
                    if ui.button("Zoom Out (−)").clicked() {
                        self.zoom = (self.zoom - 0.25).max(0.1);
                        ui.close_menu();
                    }
                    if ui.button("Fit to window").clicked() {
                        self.zoom = 1.0;
                        self.pan = Vec2::ZERO;
                        ui.close_menu();
                    }
                    ui.checkbox(&mut self.onion_skin, "Onion skin");
                });

                ui.menu_button("Mode", |ui| {
                    if ui
                        .selectable_label(!self.rig_mode, "🖌 Drawing Mode")
                        .clicked()
                    {
                        self.rig_mode = false;
                        ui.close_menu();
                    }
                    if ui
                        .selectable_label(self.rig_mode, "🎭 Rigging Mode")
                        .clicked()
                    {
                        self.rig_mode = true;
                        ui.close_menu();
                    }
                });
            });
        });

        // Status bar
        egui::TopBottomPanel::bottom("statusbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_msg);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "{}×{}  {}fps  Tool: {}  Size: {:.0}px",
                        self.anim.width,
                        self.anim.height,
                        self.anim.fps,
                        self.tool.name(),
                        self.brush_size,
                    ));
                });
            });
        });

        // Toolbar
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            self.show_toolbar(ui, ctx);
        });

        // Timeline
        egui::TopBottomPanel::bottom("timeline")
            .min_height(80.0)
            .show(ctx, |ui| {
                self.show_timeline(ui);
            });

        // RIGHT SIDE PANEL - FIXED: Only one panel with proper ID
        egui::SidePanel::right("right_panel") // Changed ID
            .min_width(140.0)
            .max_width(280.0) // Increased for rig mode
            .show(ctx, |ui| {
                if self.rig_mode {
                    self.show_rig_panel(ui);
                } else {
                    self.show_layer_panel(ui);
                }
            });

        // Main canvas
        egui::CentralPanel::default().show(ctx, |ui| {
            self.show_canvas(ui, ctx);
        });

        // Dialogs
        self.show_new_project_dialog(ctx);
        self.show_mp4_export_dialog(ctx);
    }
}
