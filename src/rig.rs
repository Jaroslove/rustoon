use crate::animation::Layer;
use serde::{Deserialize, Serialize};

/// A piece is a reusable graphic element that can be transformed
#[derive(Clone, Serialize, Deserialize)]
pub struct Piece {
    pub name: String,
    pub pixels: Vec<u8>, // RGBA pixel data
    pub width: u32,
    pub height: u32,
    pub visible: bool,
}

impl Piece {
    pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            name: name.into(),
            pixels: vec![0u8; (width * height * 4) as usize],
            width,
            height,
            visible: true,
        }
    }

    /// Create a piece from a layer's content
    pub fn from_layer(
        name: impl Into<String>,
        layer: &Layer,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Self {
        Self {
            name: name.into(),
            pixels: layer.pixels.clone(),
            width: canvas_width,
            height: canvas_height,
            visible: true,
        }
    }

    /// Extract non-transparent bounds to create a minimal piece
    pub fn from_layer_auto_crop(
        name: impl Into<String>,
        layer: &Layer,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Option<Self> {
        // Find bounding box of non-transparent pixels
        let mut min_x = canvas_width;
        let mut min_y = canvas_height;
        let mut max_x = 0u32;
        let mut max_y = 0u32;

        for y in 0..canvas_height {
            for x in 0..canvas_width {
                let idx = ((y * canvas_width + x) * 4) as usize;
                if idx + 3 < layer.pixels.len() && layer.pixels[idx + 3] > 0 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        if max_x < min_x || max_y < min_y {
            return None; // Empty layer
        }

        let width = max_x - min_x + 1;
        let height = max_y - min_y + 1;
        let mut pixels = vec![0u8; (width * height * 4) as usize];

        // Copy cropped region
        for y in 0..height {
            for x in 0..width {
                let src_idx = (((y + min_y) * canvas_width + (x + min_x)) * 4) as usize;
                let dst_idx = ((y * width + x) * 4) as usize;
                if src_idx + 3 < layer.pixels.len() && dst_idx + 3 < pixels.len() {
                    pixels[dst_idx..dst_idx + 4]
                        .copy_from_slice(&layer.pixels[src_idx..src_idx + 4]);
                }
            }
        }

        Some(Self {
            name: name.into(),
            pixels,
            width,
            height,
            visible: true,
        })
    }
}

/// Transform data for a piece instance
#[derive(Clone, Serialize, Deserialize)]
pub struct PieceTransform {
    pub piece_index: usize, // Index into rig.pieces
    pub x: f32,
    pub y: f32,
    pub rotation: f32, // radians
    pub scale_x: f32,
    pub scale_y: f32,
    pub z_order: i32, // For layer ordering
}

impl PieceTransform {
    pub fn new(piece_index: usize, x: f32, y: f32) -> Self {
        Self {
            piece_index,
            x,
            y,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            z_order: 0,
        }
    }
}

/// A rig frame contains transformations for all pieces
#[derive(Clone, Serialize, Deserialize)]
pub struct RigFrame {
    pub transforms: Vec<PieceTransform>,
    pub hold: u32,
}

impl RigFrame {
    pub fn new() -> Self {
        Self {
            transforms: Vec::new(),
            hold: 1,
        }
    }
}

/// The rigging system
#[derive(Clone, Serialize, Deserialize)]
pub struct Rig {
    pub name: String,
    pub pieces: Vec<Piece>,    // Library of reusable pieces
    pub frames: Vec<RigFrame>, // Animation frames with transformations
    pub width: u32,            // Canvas size
    pub height: u32,
}

impl Rig {
    pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            name: name.into(),
            pieces: Vec::new(),
            frames: vec![RigFrame::new()],
            width,
            height,
        }
    }

    pub fn add_piece(&mut self, piece: Piece) -> usize {
        self.pieces.push(piece);
        self.pieces.len() - 1
    }

    pub fn add_piece_instance(&mut self, frame_idx: usize, piece_index: usize, x: f32, y: f32) {
        if frame_idx < self.frames.len() {
            self.frames[frame_idx]
                .transforms
                .push(PieceTransform::new(piece_index, x, y));
        }
    }

    /// Render a rig frame to RGBA pixels
    pub fn render_frame(&self, frame_idx: usize) -> Vec<u8> {
        if frame_idx >= self.frames.len() {
            return vec![0u8; (self.width * self.height * 4) as usize];
        }

        let mut output = vec![0u8; (self.width * self.height * 4) as usize];
        let frame = &self.frames[frame_idx];

        // Sort by z-order
        let mut sorted_transforms = frame.transforms.clone();
        sorted_transforms.sort_by_key(|t| t.z_order);

        for transform in &sorted_transforms {
            if transform.piece_index >= self.pieces.len() {
                continue;
            }
            let piece = &self.pieces[transform.piece_index];
            if !piece.visible {
                continue;
            }

            render_piece_transformed(&mut output, self.width, self.height, piece, transform);
        }

        output
    }
}

/// Render a transformed piece onto the output buffer
fn render_piece_transformed(
    output: &mut [u8],
    canvas_width: u32,
    canvas_height: u32,
    piece: &Piece,
    transform: &PieceTransform,
) {
    let cos_r = transform.rotation.cos();
    let sin_r = transform.rotation.sin();

    // Center of the piece
    let cx = piece.width as f32 / 2.0;
    let cy = piece.height as f32 / 2.0;

    // Iterate over destination canvas
    for dy in 0..piece.height {
        for dx in 0..piece.width {
            // Local coordinates relative to piece center
            let lx = (dx as f32 - cx) * transform.scale_x;
            let ly = (dy as f32 - cy) * transform.scale_y;

            // Rotate
            let rx = lx * cos_r - ly * sin_r;
            let ry = lx * sin_r + ly * cos_r;

            // Translate to canvas position
            let canvas_x = (rx + transform.x).round() as i32;
            let canvas_y = (ry + transform.y).round() as i32;

            if canvas_x < 0
                || canvas_y < 0
                || canvas_x >= canvas_width as i32
                || canvas_y >= canvas_height as i32
            {
                continue;
            }

            let src_idx = ((dy * piece.width + dx) * 4) as usize;
            let dst_idx = ((canvas_y as u32 * canvas_width + canvas_x as u32) * 4) as usize;

            if src_idx + 3 >= piece.pixels.len() || dst_idx + 3 >= output.len() {
                continue;
            }

            // Alpha blend
            let src_a = piece.pixels[src_idx + 3] as f32 / 255.0;
            if src_a < 0.001 {
                continue;
            }

            let dst_a = output[dst_idx + 3] as f32 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);

            if out_a > 0.0 {
                for c in 0..3 {
                    let src = piece.pixels[src_idx + c] as f32 / 255.0;
                    let dst = output[dst_idx + c] as f32 / 255.0;
                    let out = (src * src_a + dst * dst_a * (1.0 - src_a)) / out_a;
                    output[dst_idx + c] = (out * 255.0).round() as u8;
                }
                output[dst_idx + 3] = (out_a * 255.0).round() as u8;
            }
        }
    }
}
