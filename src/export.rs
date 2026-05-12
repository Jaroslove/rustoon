use crate::animation::Animation;
use std::path::Path;

pub struct ExportError(pub String);

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Export all frames as individual PNG files to the given directory
pub fn export_png_sequence(anim: &Animation, dir: &Path) -> Result<(), ExportError> {
    std::fs::create_dir_all(dir)
        .map_err(|e| ExportError(format!("Cannot create directory: {e}")))?;

    let mut global_frame = 0u32;
    for (fi, frame) in anim.frames.iter().enumerate() {
        let pixels = frame.flatten(anim.width, anim.height);
        // Build RGBA image
        let img = image::RgbaImage::from_raw(anim.width, anim.height, pixels)
            .ok_or_else(|| ExportError("Failed to create image buffer".into()))?;
        // Each held frame writes multiple PNGs
        for hold in 0..frame.hold {
            let _ = hold;
            let path = dir.join(format!("frame_{global_frame:04}.png"));
            img.save(&path)
                .map_err(|e| ExportError(format!("PNG save error frame {fi}: {e}")))?;
            global_frame += 1;
        }
    }
    Ok(())
}

/// Export the animation as a single animated GIF
pub fn export_gif(anim: &Animation, path: &Path) -> Result<(), ExportError> {
    let file = std::fs::File::create(path)
        .map_err(|e| ExportError(format!("Cannot create GIF file: {e}")))?;

    let mut encoder = gif::Encoder::new(
        file,
        anim.width as u16,
        anim.height as u16,
        &[],
    )
    .map_err(|e| ExportError(format!("GIF encoder init error: {e}")))?;

    encoder
        .set_repeat(gif::Repeat::Infinite)
        .map_err(|e| ExportError(format!("GIF repeat error: {e}")))?;

    // GIF delay is in 1/100ths of a second per hold unit
    let frame_delay = (100.0 / anim.fps).round() as u16;

    for frame in &anim.frames {
        let rgba = frame.flatten(anim.width, anim.height);
        // Convert to RGB + build palette via median-cut (gif crate handles quantization)
        // We convert RGBA to indexed by handing pixels to gif
        let mut rgb_pixels = vec![0u8; (anim.width * anim.height * 3) as usize];
        for i in 0..(anim.width * anim.height) as usize {
            let alpha = rgba[i * 4 + 3] as f32 / 255.0;
            // Blend over white background for GIF (no alpha channel)
            rgb_pixels[i * 3] = ((rgba[i * 4] as f32 * alpha) + (255.0 * (1.0 - alpha))) as u8;
            rgb_pixels[i * 3 + 1] =
                ((rgba[i * 4 + 1] as f32 * alpha) + (255.0 * (1.0 - alpha))) as u8;
            rgb_pixels[i * 3 + 2] =
                ((rgba[i * 4 + 2] as f32 * alpha) + (255.0 * (1.0 - alpha))) as u8;
        }

        let mut gif_frame = gif::Frame::from_rgb(anim.width as u16, anim.height as u16, &rgb_pixels);
        gif_frame.delay = frame_delay * frame.hold as u16;
        encoder
            .write_frame(&gif_frame)
            .map_err(|e| ExportError(format!("GIF frame write error: {e}")))?;
    }

    Ok(())
}

/// Save the project as JSON
pub fn save_project(anim: &Animation, path: &Path) -> Result<(), ExportError> {
    let json = serde_json::to_string_pretty(anim)
        .map_err(|e| ExportError(format!("Serialize error: {e}")))?;
    std::fs::write(path, json)
        .map_err(|e| ExportError(format!("Write error: {e}")))?;
    Ok(())
}

/// Load a project from JSON
pub fn load_project(path: &Path) -> Result<Animation, ExportError> {
    let json = std::fs::read_to_string(path)
        .map_err(|e| ExportError(format!("Read error: {e}")))?;
    let anim: Animation = serde_json::from_str(&json)
        .map_err(|e| ExportError(format!("Deserialize error: {e}")))?;
    Ok(anim)
}
