//! Renders Skriv's vector icon into:
//! - `crates/skriv-desktop/assets/skriv.ico` (multi-size Windows dark-mode icon)
//! - `crates/skriv-desktop/assets/skriv.png` (512px dark-mode preview)
//! - `docs/icon.png` (512px Mudita Kompakt E Ink launcher preview)
//!
//! Run from `post/`: `cargo run -p make-icon`

use std::path::Path;

use anyhow::{Context, Result};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, RgbaImage};
use resvg::{tiny_skia, usvg};

/// Dark-mode Windows icon: obsidian rounded square with twin paired speech bubbles
/// (electric-blue sync bubble tucked cleanly behind crisp white primary SMS bubble).
const WIN_ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108">
  <rect x="4" y="4" width="100" height="100" rx="24" fill="#111111" stroke="#2E2E2E" stroke-width="2.5"/>
  <!-- Back synced bubble (top-right, electric blue) -->
  <path fill="none" stroke="#2D8CFF" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"
        d="M46,34 V31 A8,8 0 0 1 54,23 H78 A8,8 0 0 1 86,31 V49 A8,8 0 0 1 82.5,55.6 L85,63.5 L75.5,57 H71"/>
  <!-- Front primary SMS bubble (bottom-left, crisp white) -->
  <path fill="#111111" stroke="#F5F5F5" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"
        d="M22,47 A8,8 0 0 1 30,39 H60 A8,8 0 0 1 68,47 V65 A8,8 0 0 1 60,73 H38 L24,83 L27.5,73 A7.5,7.5 0 0 1 22,65.5 Z"/>
  <!-- Minimal message bars inside primary bubble -->
  <path fill="none" stroke="#F5F5F5" stroke-width="3.8" stroke-linecap="round"
        d="M33.5,52 H56.5 M33.5,61 H48"/>
</svg>"##;

/// Mudita Kompakt E Ink launcher icon (108x108): exact Mudita rounded-square frame
/// (rx=25.67, stroke=3.33) and uniform 3.33 pure black/white twin bubbles.
const EINK_ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108">
  <path fill="#FFFFFF" d="M25.67,0H82.33A25.67,25.67 0 0 1 108,25.67V82.33A25.67,25.67 0 0 1 82.33,108H25.67A25.67,25.67 0 0 1 0,82.33V25.67A25.67,25.67 0 0 1 25.67,0Z"/>
  <path fill="#000000" fill-rule="evenodd" d="M25.67,0H82.33A25.67,25.67 0 0 1 108,25.67V82.33A25.67,25.67 0 0 1 82.33,108H25.67A25.67,25.67 0 0 1 0,82.33V25.67A25.67,25.67 0 0 1 25.67,0ZM25.67,3.33A22.33,22.33 0 0 0 3.33,25.67V82.33A22.33,22.33 0 0 0 25.67,104.67H82.33A22.33,22.33 0 0 0 104.67,82.33V25.67A22.33,22.33 0 0 0 82.33,3.33Z"/>
  <!-- Back synced bubble (top-right) -->
  <path fill="none" stroke="#000000" stroke-width="3.33" stroke-linecap="round" stroke-linejoin="round"
        d="M46.5,34.5 V32 A7.5,7.5 0 0 1 54,24.5 H77 A7.5,7.5 0 0 1 84.5,32 V49 A7.5,7.5 0 0 1 81.2,55.2 L83.5,62.5 L74.5,56.5 H71"/>
  <!-- Front primary SMS bubble (bottom-left) -->
  <path fill="#FFFFFF" stroke="#000000" stroke-width="3.33" stroke-linecap="round" stroke-linejoin="round"
        d="M23.5,47.5 A7.5,7.5 0 0 1 31,40 H59.5 A7.5,7.5 0 0 1 67,47.5 V64.5 A7.5,7.5 0 0 1 59.5,72 H38 L25,81.5 L28.2,72 A7,7 0 0 1 23.5,65 Z"/>
  <!-- Two crisp message bars -->
  <path fill="none" stroke="#000000" stroke-width="3.33" stroke-linecap="round"
        d="M34,52 H56 M34,60.5 H47.5"/>
</svg>"##;

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn render(tree: &usvg::Tree, side: u32) -> Result<RgbaImage> {
    let mut pixmap = tiny_skia::Pixmap::new(side, side).context("empty image")?;
    let scale = side as f32 / tree.size().width();
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for pixel in pixmap.pixels() {
        let c = pixel.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    RgbaImage::from_raw(side, side, rgba).context("wrong buffer size")
}

fn main() -> Result<()> {
    let assets = Path::new("crates/skriv-desktop/assets");
    std::fs::create_dir_all(assets)?;
    let win_tree = usvg::Tree::from_str(WIN_ICON_SVG, &usvg::Options::default())?;

    let mut frames = Vec::new();
    for side in SIZES {
        let img = render(&win_tree, side)?;
        frames.push(IcoFrame::as_png(
            img.as_raw(),
            side,
            side,
            ExtendedColorType::Rgba8,
        )?);
    }
    let ico = std::fs::File::create(assets.join("skriv.ico"))?;
    IcoEncoder::new(ico).encode_images(&frames)?;
    render(&win_tree, 512)?.save(assets.join("skriv.png"))?;
    println!("wrote {}", assets.join("skriv.ico").display());

    let docs = Path::new("docs");
    std::fs::create_dir_all(docs)?;
    let eink_tree = usvg::Tree::from_str(EINK_ICON_SVG, &usvg::Options::default())?;
    render(&eink_tree, 512)?.save(docs.join("icon.png"))?;
    println!("wrote {}", docs.join("icon.png").display());
    Ok(())
}
