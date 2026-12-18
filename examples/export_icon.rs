//! Writes the app icon to `assets/icon.png` (and smaller sizes next to it).
//!
//! Run with: `cargo run --example export_icon`

#[path = "../src/chrome.rs"]
#[allow(dead_code)] // only the icon drawing is used here
mod chrome;

use std::{fs::File, io::BufWriter, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&dir)?;

    for (size, name) in [
        (512, "icon.png".to_string()),
        (256, "icon-256.png".into()),
        (32, "icon-32.png".into()),
    ] {
        let path = dir.join(name);
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(&path)?), size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()?
            .write_image_data(&chrome::icon_rgba(size))?;
        println!("{}", path.display());
    }
    Ok(())
}
