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
    pub pivot_x: f32, // Pivot point (0.0 to 1.0, relative to piece size)
    pub pivot_y: f32,
}

impl Piece {
    pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            name: name.into(),
            pixels: vec![0u8; (width * height * 4) as usize],
            width,
            height,
            visible: true,
            pivot_x: 0.5, // Center by default
            pivot_y: 0.5,
        }
    }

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
            pivot_x: 0.5,
            pivot_y: 0.5,
        })
    }
}

/// Transform data for a piece instance with interpolation support
#[derive(Clone, Serialize, Deserialize)]
pub struct PieceTransform {
    pub piece_index: usize,
    pub x: f32,
    pub y: f32,
    pub rotation: f32, // radians
    pub scale_x: f32,
    pub scale_y: f32,
    pub z_order: i32,
    pub parent_index: Option<usize>, // For bone hierarchy
    pub constraint: TransformConstraint,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub enum TransformConstraint {
    None,
    LookAt(usize),                        // Look at another piece
    CopyRotation(usize),                  // Copy rotation from another piece
    LimitRotation { min: f32, max: f32 }, // Limit rotation range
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
            parent_index: None,
            constraint: TransformConstraint::None,
        }
    }

    /// Apply parent transformation (bone hierarchy)
    pub fn apply_parent(&mut self, parent: &PieceTransform) {
        let cos_r = parent.rotation.cos();
        let sin_r = parent.rotation.sin();

        // Rotate position around parent
        let rx = self.x * cos_r - self.y * sin_r;
        let ry = self.x * sin_r + self.y * cos_r;

        self.x = parent.x + rx * parent.scale_x;
        self.y = parent.y + ry * parent.scale_y;
        self.rotation += parent.rotation;
        self.scale_x *= parent.scale_x;
        self.scale_y *= parent.scale_y;
    }

    /// Apply constraints
    pub fn apply_constraint(&mut self, transforms: &[PieceTransform]) {
        match &self.constraint {
            TransformConstraint::None => {}
            TransformConstraint::LookAt(target_idx) => {
                if let Some(target) = transforms.get(*target_idx) {
                    let dx = target.x - self.x;
                    let dy = target.y - self.y;
                    self.rotation = dy.atan2(dx);
                }
            }
            TransformConstraint::CopyRotation(target_idx) => {
                if let Some(target) = transforms.get(*target_idx) {
                    self.rotation = target.rotation;
                }
            }
            TransformConstraint::LimitRotation { min, max } => {
                self.rotation = self.rotation.clamp(*min, *max);
            }
        }
    }
}

/// A rig frame contains transformations for all pieces
#[derive(Clone, Serialize, Deserialize)]
pub struct RigFrame {
    pub transforms: Vec<PieceTransform>,
    pub hold: u32,
    pub is_keyframe: bool, // Mark as keyframe for interpolation
}

impl RigFrame {
    pub fn new() -> Self {
        Self {
            transforms: Vec::new(),
            hold: 1,
            is_keyframe: true,
        }
    }
}

/// Interpolation type
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum InterpolationType {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

/// The rigging system
#[derive(Clone, Serialize, Deserialize)]
pub struct Rig {
    pub name: String,
    pub pieces: Vec<Piece>,
    pub frames: Vec<RigFrame>,
    pub width: u32,
    pub height: u32,
    pub interpolation: InterpolationType,
}

impl Rig {
    pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            name: name.into(),
            pieces: Vec::new(),
            frames: vec![RigFrame::new()],
            width,
            height,
            interpolation: InterpolationType::Linear,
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

    /// Interpolate between two transforms
    fn interpolate_transform(
        &self,
        from: &PieceTransform,
        to: &PieceTransform,
        t: f32,
    ) -> PieceTransform {
        // Apply easing
        let t = match self.interpolation {
            InterpolationType::Linear => t,
            InterpolationType::EaseIn => t * t,
            InterpolationType::EaseOut => t * (2.0 - t),
            InterpolationType::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    -1.0 + (4.0 - 2.0 * t) * t
                }
            }
        };

        PieceTransform {
            piece_index: from.piece_index,
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
            rotation: from.rotation + (to.rotation - from.rotation) * t,
            scale_x: from.scale_x + (to.scale_x - from.scale_x) * t,
            scale_y: from.scale_y + (to.scale_y - from.scale_y) * t,
            z_order: from.z_order,
            parent_index: from.parent_index,
            constraint: from.constraint.clone(),
        }
    }

    /// Get interpolated frame (handles in-betweens)
    pub fn get_interpolated_frame(&self, frame_idx: usize) -> Vec<PieceTransform> {
        if frame_idx >= self.frames.len() {
            return Vec::new();
        }

        let current = &self.frames[frame_idx];

        // If this is a keyframe, return as-is
        if current.is_keyframe {
            return self.apply_hierarchy_and_constraints(&current.transforms);
        }

        // Find previous and next keyframes
        let mut prev_keyframe_idx = None;
        let mut next_keyframe_idx = None;

        for i in (0..frame_idx).rev() {
            if self.frames[i].is_keyframe {
                prev_keyframe_idx = Some(i);
                break;
            }
        }

        for i in (frame_idx + 1)..self.frames.len() {
            if self.frames[i].is_keyframe {
                next_keyframe_idx = Some(i);
                break;
            }
        }

        // If we have both keyframes, interpolate
        if let (Some(prev_idx), Some(next_idx)) = (prev_keyframe_idx, next_keyframe_idx) {
            let prev = &self.frames[prev_idx];
            let next = &self.frames[next_idx];
            let range = (next_idx - prev_idx) as f32;
            let t = (frame_idx - prev_idx) as f32 / range;

            let mut interpolated = Vec::new();

            // Match transforms by piece_index
            for prev_t in &prev.transforms {
                if let Some(next_t) = next
                    .transforms
                    .iter()
                    .find(|t| t.piece_index == prev_t.piece_index)
                {
                    interpolated.push(self.interpolate_transform(prev_t, next_t, t));
                }
            }

            self.apply_hierarchy_and_constraints(&interpolated)
        } else if let Some(prev_idx) = prev_keyframe_idx {
            // Only previous keyframe exists
            self.apply_hierarchy_and_constraints(&self.frames[prev_idx].transforms)
        } else {
            // Fallback to current frame
            self.apply_hierarchy_and_constraints(&current.transforms)
        }
    }

    /// Apply bone hierarchy and constraints
    fn apply_hierarchy_and_constraints(
        &self,
        transforms: &[PieceTransform],
    ) -> Vec<PieceTransform> {
        let mut result = transforms.to_vec();

        // First pass: parent transformations (unchanged)
        for i in 0..result.len() {
            if let Some(parent_idx) = result[i].parent_index {
                if parent_idx < i {
                    let parent = result[parent_idx].clone();
                    result[i].apply_parent(&parent);
                }
            }
        }

        // Second pass: constraints – read from a clone, mutate the original
        let read_only = result.clone();
        for i in 0..result.len() {
            result[i].apply_constraint(&read_only);
        }

        result
    }

    /// Render a rig frame to RGBA pixels
    pub fn render_frame(&self, frame_idx: usize) -> Vec<u8> {
        let mut output = vec![0u8; (self.width * self.height * 4) as usize];
        let transforms = self.get_interpolated_frame(frame_idx);

        // Sort by z-order
        let mut sorted_transforms = transforms;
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

/// Render a transformed piece onto the output buffer with pivot support
fn render_piece_transformed(
    output: &mut [u8],
    canvas_width: u32,
    canvas_height: u32,
    piece: &Piece,
    transform: &PieceTransform,
) {
    let cos_r = transform.rotation.cos();
    let sin_r = transform.rotation.sin();

    // Pivot offset in pixels
    let pivot_x_px = piece.width as f32 * piece.pivot_x;
    let pivot_y_px = piece.height as f32 * piece.pivot_y;

    // Iterate over piece pixels
    for py in 0..piece.height {
        for px in 0..piece.width {
            // Local coordinates relative to pivot
            let lx = (px as f32 - pivot_x_px) * transform.scale_x;
            let ly = (py as f32 - pivot_y_px) * transform.scale_y;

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

            let src_idx = ((py * piece.width + px) * 4) as usize;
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
