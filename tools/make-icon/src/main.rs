//! Rasterize a canonical Atlify mark. Run with no arguments to rebuild Skriv.
use std::path::PathBuf;

use anyhow::{Context, Result};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, RgbaImage};
use resvg::{tiny_skia, usvg};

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

/// Windows uses the small icons in menus and taskbars. Preserve the traditional
/// bottom-up BGRA device-independent bitmap and DWORD-aligned transparency mask.
fn dib(icon: &RgbaImage) -> Vec<u8> {
    let (width, height) = icon.dimensions();
    let stride = width.div_ceil(32) * 4;
    let mut bytes = Vec::new();
    for value in [
        40,
        width,
        height * 2,
        (32 << 16) | 1,
        0,
        width * height * 4,
        0,
        0,
        0,
        0,
    ] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let mut mask = vec![0; (height * stride) as usize];
    for (y, row) in icon.rows().rev().enumerate() {
        for (x, pixel) in row.enumerate() {
            let [r, g, b, a] = pixel.0;
            bytes.extend_from_slice(&[b, g, r, a]);
            if a == 0 {
                mask[y * stride as usize + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    bytes.extend_from_slice(&mask);
    bytes
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from).peekable();
    let dark = args.next_if(|a| a.as_os_str() == "--dark").is_some();
    let source = args
        .next()
        .unwrap_or_else(|| "crates/skriv-desktop/assets/skriv.svg".into());
    let png = args
        .next()
        .unwrap_or_else(|| "crates/skriv-desktop/assets/skriv.png".into());
    let ico = args
        .next()
        .unwrap_or_else(|| "crates/skriv-desktop/assets/skriv.ico".into());
    let docs = args.next().unwrap_or_else(|| "docs/icon.png".into());

    // Fill the outer tile so a launcher stays legible on any wallpaper.
    let (ink, tile) = if dark {
        ("#ededed", "#0a0a0a")
    } else {
        ("#111111", "white")
    };
    let svg = std::fs::read_to_string(source)?
        .replace("currentColor", ink)
        .replacen("<rect ", &format!("<rect fill=\"{tile}\" "), 1);
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())?;
    let icon = render(&tree, 1024)?;
    icon.save(png)?;
    let mut frames = Vec::new();
    for side in SIZES {
        let img = render(&tree, side)?;
        frames.push(if side == 256 {
            IcoFrame::as_png(img.as_raw(), side, side, ExtendedColorType::Rgba8)?
        } else {
            IcoFrame::with_encoded(dib(&img), side, side, ExtendedColorType::Rgba8)?
        });
    }
    IcoEncoder::new(std::fs::File::create(ico)?).encode_images(&frames)?;
    if docs.extension().is_some_and(|ext| ext == "png") {
        render(&tree, 512)?.save(docs)?;
    }
    if let Some(ios) = args.next() {
        let mut opaque = image::RgbImage::from_pixel(1024, 1024, image::Rgb([255; 3]));
        for (x, y, pixel) in icon.enumerate_pixels() {
            let alpha = u32::from(pixel[3]);
            opaque.put_pixel(
                x,
                y,
                image::Rgb(std::array::from_fn(|i| {
                    ((u32::from(pixel[i]) * alpha + 255 * (255 - alpha)) / 255) as u8
                })),
            );
        }
        opaque.save(ios)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bottom_up_frame_with_aligned_mask() {
        let mut image = RgbaImage::new(2, 2);
        image.put_pixel(0, 1, image::Rgba([4, 5, 6, 255]));
        let frame = dib(&image);
        assert_eq!(frame.len(), 40 + 16 + 8);
        assert_eq!(&frame[40..44], &[6, 5, 4, 255]);
        assert_eq!(&frame[56..], &[64, 0, 0, 0, 192, 0, 0, 0]);
    }
}
