use crate::animation::Animation;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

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

    let mut encoder = gif::Encoder::new(file, anim.width as u16, anim.height as u16, &[])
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

        let mut gif_frame =
            gif::Frame::from_rgb(anim.width as u16, anim.height as u16, &rgb_pixels);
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
    std::fs::write(path, json).map_err(|e| ExportError(format!("Write error: {e}")))?;
    Ok(())
}

/// Load a project from JSON
pub fn load_project(path: &Path) -> Result<Animation, ExportError> {
    let json =
        std::fs::read_to_string(path).map_err(|e| ExportError(format!("Read error: {e}")))?;
    let anim: Animation =
        serde_json::from_str(&json).map_err(|e| ExportError(format!("Deserialize error: {e}")))?;
    Ok(anim)
}

// ─── MP4 export ──────────────────────────────────────────────────────────────

/// Settings exposed in the UI export dialog
#[derive(Clone, Debug)]
pub struct Mp4Settings {
    /// Video codec: "libx264" (H.264) or "libvpx-vp9" (VP9 in .mp4 container)
    pub codec: String,
    /// CRF quality 0–51 (lower = better). 18 is visually lossless for x264.
    pub crf: u32,
    /// Pixel format. "yuv420p" is broadest compatibility; "yuva420p" for VP9 alpha.
    pub pix_fmt: String,
    /// Background colour (RRGGBB hex, e.g. "ffffff"). Used when alpha is present.
    pub bg_color: String,
    /// Extra ffmpeg flags the user may want to pass (e.g. "-movflags +faststart")
    pub extra_flags: String,
}

impl Default for Mp4Settings {
    fn default() -> Self {
        Self {
            codec: "libx264".into(),
            crf: 18,
            pix_fmt: "yuv420p".into(),
            bg_color: "ffffff".into(),
            extra_flags: "-movflags +faststart".into(),
        }
    }
}

pub fn ffmpeg_version() -> Result<String, ExportError> {
    let out = Command::new("ffmpeg")
        .args(["-version"])
        .output()
        .map_err(|_| {
            ExportError("ffmpeg not found. Install it and make sure it is on your PATH.".into())
        })?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let first = stdout.lines().next().unwrap_or("ffmpeg (unknown version)");
    Ok(first.into())
}

/// Export the animation to MP4 by piping raw RGBA frames into ffmpeg via stdin.
///
/// Pipeline:
///   Rust → raw RGBA frames on stdin
///   → ffmpeg `-vf scale` (force even dimensions)
///   → libx264/VP9 encode
///   → output .mp4
///
/// Frame hold values are respected by repeating the pixel data for each held tick.
pub fn export_mp4(
    anim: &Animation,
    path: &Path,
    settings: &Mp4Settings,
) -> Result<(), ExportError> {
    // ffmpeg needs even dimensions for yuv420p
    let enc_w = if anim.width % 2 == 1 {
        anim.width + 1
    } else {
        anim.width
    };
    let enc_h = if anim.height % 2 == 1 {
        anim.height + 1
    } else {
        anim.height
    };

    // Build ffmpeg argument list
    let fps_str = format!("{}", anim.fps);
    let size_str = format!("{}x{}", anim.width, anim.height);
    let vf = if enc_w != anim.width || enc_h != anim.height {
        format!("scale={}:{}", enc_w, enc_h)
    } else {
        "null".into()
    };

    // Split user's extra flags into individual args (simple whitespace split)
    let extra: Vec<&str> = settings
        .extra_flags
        .split_whitespace()
        .filter(|s| !s.is_empty())
        .collect();

    let mut cmd_args: Vec<String> = vec![
        // Input: raw RGBA from stdin at animation FPS
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pixel_format".into(),
        "rgba".into(),
        "-video_size".into(),
        size_str,
        "-framerate".into(),
        fps_str.clone(),
        "-i".into(),
        "pipe:0".into(),
        // Video filter (scale to even dims if needed)
        "-vf".into(),
        vf,
        // Codec and quality
        "-c:v".into(),
        settings.codec.clone(),
        "-crf".into(),
        settings.crf.to_string(),
        "-pix_fmt".into(),
        settings.pix_fmt.clone(),
    ];
    for flag in &extra {
        cmd_args.push(flag.to_string());
    }
    cmd_args.push(path.to_string_lossy().into_owned());

    // Spawn ffmpeg with stdin pipe
    let mut child = Command::new("ffmpeg")
        .args(&cmd_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            ExportError(format!(
                "Failed to spawn ffmpeg: {e}\nIs ffmpeg on your PATH?"
            ))
        })?;

    // Write frames
    {
        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| ExportError("Could not open ffmpeg stdin".into()))?;

        let pixels_per_frame = (anim.width * anim.height * 4) as usize;

        for frame in &anim.frames {
            // Flatten layers + composite over chosen background colour
            let rgba = frame.flatten(anim.width, anim.height);

            // Parse bg_color hex → RGB
            let bg = parse_hex_color(&settings.bg_color).unwrap_or([255, 255, 255]);

            // Build the final RGB(A) buffer composited over bg
            let mut out_rgba = vec![0u8; pixels_per_frame];
            for i in 0..(anim.width * anim.height) as usize {
                let src_a = rgba[i * 4 + 3] as f32 / 255.0;
                let inv = 1.0 - src_a;
                out_rgba[i * 4] = (rgba[i * 4] as f32 * src_a + bg[0] as f32 * inv) as u8;
                out_rgba[i * 4 + 1] = (rgba[i * 4 + 1] as f32 * src_a + bg[1] as f32 * inv) as u8;
                out_rgba[i * 4 + 2] = (rgba[i * 4 + 2] as f32 * src_a + bg[2] as f32 * inv) as u8;
                out_rgba[i * 4 + 3] = 255; // fully opaque after composite
            }

            // Repeat the buffer for each hold tick
            for _ in 0..frame.hold {
                stdin
                    .write_all(&out_rgba)
                    .map_err(|e| ExportError(format!("Pipe write error: {e}")))?;
            }
        }
    } // stdin dropped → ffmpeg sees EOF and flushes

    // Wait and collect stderr for diagnostics
    let output = child
        .wait_with_output()
        .map_err(|e| ExportError(format!("ffmpeg wait error: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Show the last 20 lines of stderr — the useful part
        let tail: String = stderr
            .lines()
            .rev()
            .take(20)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(ExportError(format!(
            "ffmpeg exited with status {}:\n{}",
            output.status, tail
        )));
    }

    Ok(())
}

/// Parse a 6-char hex RGB string like "ffffff" → [255, 255, 255]
fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}
