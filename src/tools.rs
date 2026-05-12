use crate::animation::Layer;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Pen,
    Brush,
    Eraser,
    Fill,
    Line,
    Rectangle,
    Ellipse,
    Select,
    Eyedropper,
}

impl Tool {
    pub fn name(&self) -> &'static str {
        match self {
            Tool::Pen => "Pen",
            Tool::Brush => "Brush",
            Tool::Eraser => "Eraser",
            Tool::Fill => "Fill",
            Tool::Line => "Line",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Select => "Select",
            Tool::Eyedropper => "Eyedropper",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Tool::Pen => "✏",
            Tool::Brush => "🖌",
            Tool::Eraser => "◻",
            Tool::Fill => "🪣",
            Tool::Line => "╱",
            Tool::Rectangle => "▭",
            Tool::Ellipse => "○",
            Tool::Select => "⬚",
            Tool::Eyedropper => "🔍",
        }
    }
}

/// A stroke snapshot for undo
#[derive(Clone)]
pub struct PixelSnapshot {
    pub pixels: Vec<u8>,
}

impl PixelSnapshot {
    pub fn capture(layer: &Layer) -> Self {
        Self {
            pixels: layer.pixels.clone(),
        }
    }
    pub fn restore(&self, layer: &mut Layer) {
        layer.pixels.clone_from(&self.pixels);
    }
}

/// Draw a thick line between two points on a layer using circle stamps
pub fn draw_line(
    layer: &mut Layer,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
    radius: f32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + (dx as f32 * t).round() as i32;
        let y = y0 + (dy as f32 * t).round() as i32;
        stamp_circle(layer, x, y, width, height, color, radius);
    }
}

/// Erase along a line
pub fn erase_line(
    layer: &mut Layer,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: u32,
    height: u32,
    radius: f32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + (dx as f32 * t).round() as i32;
        let y = y0 + (dy as f32 * t).round() as i32;
        layer.erase_pixel(x, y, width, height, radius);
    }
}

/// Stamp a filled circle on the layer
fn stamp_circle(
    layer: &mut Layer,
    cx: i32,
    cy: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
    radius: f32,
) {
    let r = radius.ceil() as i32;
    let r2 = radius * radius;
    for dy in -r..=r {
        for dx in -r..=r {
            if (dx * dx + dy * dy) as f32 <= r2 {
                layer.set_pixel(cx + dx, cy + dy, width, height, color);
            }
        }
    }
}

/// Flood fill (scanline algorithm)
pub fn flood_fill(
    layer: &mut Layer,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    fill_color: [u8; 4],
) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let idx = ((y as u32 * width + x as u32) * 4) as usize;
    let target = [
        layer.pixels[idx],
        layer.pixels[idx + 1],
        layer.pixels[idx + 2],
        layer.pixels[idx + 3],
    ];
    if target == fill_color {
        return;
    }

    let mut stack = vec![(x, y)];
    while let Some((px, py)) = stack.pop() {
        if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
            continue;
        }
        let i = ((py as u32 * width + px as u32) * 4) as usize;
        if i + 3 >= layer.pixels.len() {
            continue;
        }
        let cur = [
            layer.pixels[i],
            layer.pixels[i + 1],
            layer.pixels[i + 2],
            layer.pixels[i + 3],
        ];
        if cur != target {
            continue;
        }
        layer.pixels[i] = fill_color[0];
        layer.pixels[i + 1] = fill_color[1];
        layer.pixels[i + 2] = fill_color[2];
        layer.pixels[i + 3] = fill_color[3];
        stack.push((px + 1, py));
        stack.push((px - 1, py));
        stack.push((px, py + 1));
        stack.push((px, py - 1));
    }
}

/// Draw a rectangle outline
pub fn draw_rect(
    layer: &mut Layer,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
    radius: f32,
) {
    let (lx, rx) = (x0.min(x1), x0.max(x1));
    let (ty, by) = (y0.min(y1), y0.max(y1));
    draw_line(layer, lx, ty, rx, ty, width, height, color, radius);
    draw_line(layer, rx, ty, rx, by, width, height, color, radius);
    draw_line(layer, rx, by, lx, by, width, height, color, radius);
    draw_line(layer, lx, by, lx, ty, width, height, color, radius);
}

/// Draw an ellipse outline (Bresenham)
pub fn draw_ellipse(
    layer: &mut Layer,
    cx: i32,
    cy: i32,
    rx: i32,
    ry: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
    thickness: f32,
) {
    let steps = (2.0 * std::f32::consts::PI * rx.max(ry) as f32) as usize + 8;
    let mut prev: Option<(i32, i32)> = None;
    for i in 0..=steps {
        let t = 2.0 * std::f32::consts::PI * i as f32 / steps as f32;
        let x = cx + (rx as f32 * t.cos()).round() as i32;
        let y = cy + (ry as f32 * t.sin()).round() as i32;
        if let Some((px, py)) = prev {
            draw_line(layer, px, py, x, y, width, height, color, thickness);
        }
        prev = Some((x, y));
    }
}
