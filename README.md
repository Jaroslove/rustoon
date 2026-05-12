# Rustoon — 2D Frame-by-Frame Animation Editor

A lightweight, GPU-accelerated 2D animation editor written in Rust using `egui` + `eframe`.

## Features

| Category | Details |
|---|---|
| **Drawing tools** | Pen, Brush, Eraser, Fill (flood), Line, Rectangle, Ellipse, Eyedropper |
| **Layers** | Multiple RGBA layers per frame, visibility toggle, opacity |
| **Onion skinning** | Configurable prev/next ghost frames with tint and opacity |
| **Playback** | Real-time play/pause with FPS control and frame-hold support |
| **Undo/Redo** | 50-level undo stack per frame (Ctrl+Z / Ctrl+Y) |
| **Export** | PNG sequence, animated GIF, project save/load (.roon JSON) |
| **Navigation** | Zoom (scroll wheel or +/−), pan (Space+drag), arrow key frame stepping |

## Requirements

- Rust 1.76+ (`rustup install stable`)
- A GPU with OpenGL 3.3+ or Vulkan support (standard on any modern machine)
- Linux: `sudo apt install libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev`
- macOS: no extra deps
- Windows: no extra deps

## Build & Run

```bash
# Debug (fast compile, slower runtime)
cargo run

# Release (optimised, recommended for actual use)
cargo run --release
```

## Controls

| Input | Action |
|---|---|
| Left drag on canvas | Draw / erase / shape |
| Space + drag | Pan the canvas |
| Scroll wheel | Zoom in/out |
| Ctrl+Z | Undo |
| Ctrl+Y / Ctrl+Shift+Z | Redo |
| ← / → arrow keys | Previous / next frame |
| Shape tools (Line, Rect, Ellipse) | Click-drag to draw, releases to commit |

## Architecture

```
src/
  main.rs         — entry point, window setup
  app.rs          — egui App, all UI panels and canvas interaction
  animation.rs    — Animation, Frame, Layer data model + serialization
  tools.rs        — pixel drawing primitives (line, fill, shapes, eraser)
  export.rs       — PNG sequence, GIF, JSON save/load
```

## Project file format

Projects are saved as `.roon` files — plain JSON containing all frames, layers,
and pixel data (base64-encoded inside serde). For large animations, consider
switching `serde_json` to `bincode` in `export.rs` for smaller files.

## Roadmap ideas

- [ ] MP4 export via ffmpeg pipe
- [ ] Bezier/vector layer type
- [ ] Audio track import for lip-sync
- [ ] Tween interpolation between keyframes
- [ ] WebAssembly build (runs in browser)
- [ ] Tablet pressure sensitivity via `winit` raw input
- [ ] Background color setting per project
- [ ] Grid / ruler overlays
