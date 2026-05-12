use serde::{Deserialize, Serialize};

/// A single pixel layer within a frame
#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub opacity: f32,
    /// RGBA pixels, width * height * 4 bytes
    pub pixels: Vec<u8>,
}

impl Layer {
    pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            name: name.into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            pixels: vec![0u8; (width * height * 4) as usize],
        }
    }

    pub fn clear(&mut self) {
        self.pixels.iter_mut().for_each(|b| *b = 0);
    }

    /// Set a pixel (RGBA) at (x, y); bounds-checked
    pub fn set_pixel(&mut self, x: i32, y: i32, width: u32, height: u32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
            return;
        }
        let idx = ((y as u32 * width + x as u32) * 4) as usize;
        if idx + 3 < self.pixels.len() {
            // Alpha-composite over existing pixel
            let src_a = color[3] as f32 / 255.0;
            let dst_a = self.pixels[idx + 3] as f32 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a > 0.0 {
                for c in 0..3 {
                    let src = color[c] as f32 / 255.0;
                    let dst = self.pixels[idx + c] as f32 / 255.0;
                    let out = (src * src_a + dst * dst_a * (1.0 - src_a)) / out_a;
                    self.pixels[idx + c] = (out * 255.0).round() as u8;
                }
                self.pixels[idx + 3] = (out_a * 255.0).round() as u8;
            }
        }
    }

    /// Erase a pixel (set alpha to 0) at (x, y)
    pub fn erase_pixel(&mut self, x: i32, y: i32, width: u32, height: u32, radius: f32) {
        let r = radius as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                if (dx * dx + dy * dy) as f32 <= radius * radius {
                    let px = x + dx;
                    let py = y + dy;
                    if px >= 0 && py >= 0 && px < width as i32 && py < height as i32 {
                        let idx = ((py as u32 * width + px as u32) * 4) as usize;
                        if idx + 3 < self.pixels.len() {
                            self.pixels[idx] = 0;
                            self.pixels[idx + 1] = 0;
                            self.pixels[idx + 2] = 0;
                            self.pixels[idx + 3] = 0;
                        }
                    }
                }
            }
        }
    }
}

/// One frame in the animation (contains multiple layers)
#[derive(Clone, Serialize, Deserialize)]
pub struct Frame {
    pub layers: Vec<Layer>,
    /// Duration multiplier (1 = normal, 2 = held for 2x, etc.)
    pub hold: u32,
}

impl Frame {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            layers: vec![Layer::new("Layer 1", width, height)],
            hold: 1,
        }
    }

    /// Flatten all visible layers into a single RGBA pixel buffer
    pub fn flatten(&self, width: u32, height: u32) -> Vec<u8> {
        let size = (width * height * 4) as usize;
        let mut out = vec![0u8; size];
        for layer in &self.layers {
            if !layer.visible {
                continue;
            }
            let alpha = layer.opacity;
            for i in (0..size).step_by(4) {
                let src_a = (layer.pixels[i + 3] as f32 / 255.0) * alpha;
                let dst_a = out[i + 3] as f32 / 255.0;
                let out_a = src_a + dst_a * (1.0 - src_a);
                if out_a > 0.0 {
                    for c in 0..3 {
                        let src = layer.pixels[i + c] as f32 / 255.0;
                        let dst = out[i + c] as f32 / 255.0;
                        let v = (src * src_a + dst * dst_a * (1.0 - src_a)) / out_a;
                        out[i + c] = (v * 255.0).round() as u8;
                    }
                    out[i + 3] = (out_a * 255.0).round() as u8;
                }
            }
        }
        out
    }
}

/// The full animation project
#[derive(Clone, Serialize, Deserialize)]
pub struct Animation {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub frames: Vec<Frame>,
}

impl Animation {
    pub fn new(name: impl Into<String>, width: u32, height: u32, fps: f32) -> Self {
        Self {
            name: name.into(),
            width,
            height,
            fps,
            frames: vec![Frame::new(width, height)],
        }
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn add_frame_after(&mut self, idx: usize) {
        let f = Frame::new(self.width, self.height);
        self.frames.insert(idx + 1, f);
    }

    pub fn duplicate_frame(&mut self, idx: usize) {
        let f = self.frames[idx].clone();
        self.frames.insert(idx + 1, f);
    }

    pub fn remove_frame(&mut self, idx: usize) {
        if self.frames.len() > 1 {
            self.frames.remove(idx);
        }
    }

    pub fn add_layer(&mut self, frame_idx: usize) {
        let n = self.frames[frame_idx].layers.len() + 1;
        self.frames[frame_idx]
            .layers
            .push(Layer::new(format!("Layer {n}"), self.width, self.height));
    }

    pub fn remove_layer(&mut self, frame_idx: usize, layer_idx: usize) {
        if self.frames[frame_idx].layers.len() > 1 {
            self.frames[frame_idx].layers.remove(layer_idx);
        }
    }

    /// Total duration in seconds accounting for frame hold values
    pub fn total_duration(&self) -> f32 {
        let total_ticks: u32 = self.frames.iter().map(|f| f.hold).sum();
        total_ticks as f32 / self.fps
    }
}
