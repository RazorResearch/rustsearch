//! Writes the app icon to `assets/`:
//! - `icon.png`, `icon-256.png`, `icon-32.png`: PNG images (README, Linux and macOS packages);
//! - `icon.ico`: a multi-size Windows icon (embedded in the executable and the installer).
//!
//! Run with: `cargo run --example export_icon`

#[path = "../src/chrome.rs"]
#[allow(dead_code)] // only the icon drawing is used here
mod chrome;

use std::{fs, path::Path};

/// Sizes stored in `icon.ico`: what Windows uses for lists, taskbar, Start menu and tiles.
const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    fs::create_dir_all(&dir)?;

    for (size, name) in [
        (512, "icon.png"),
        (256, "icon-256.png"),
        (32, "icon-32.png"),
    ] {
        let path = dir.join(name);
        fs::write(&path, encode_png(size)?)?;
        println!("{}", path.display());
    }

    let path = dir.join("icon.ico");
    let images = ICO_SIZES
        .iter()
        .map(|&size| Ok((size, encode_png(size)?)))
        .collect::<Result<Vec<_>, png::EncodingError>>()?;
    fs::write(&path, encode_ico(&images))?;
    println!("{}", path.display());
    Ok(())
}

fn encode_png(size: u32) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&chrome::icon_rgba(size))?;
        writer.finish()?;
    }
    Ok(bytes)
}

/// An ICO file whose images are stored as PNG (supported since Windows Vista).
fn encode_ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());

    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in images {
        let side = if *size >= 256 { 0 } else { *size as u8 }; // 0 means 256
        ico.extend_from_slice(&[side, side, 0, 0]); // width, height, palette, reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // color planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        ico.extend_from_slice(png);
    }
    ico
}
