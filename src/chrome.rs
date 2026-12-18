//! Window chrome without system decorations: edge resizing and the app icon.

use tao::{
    dpi::{PhysicalPosition, PhysicalSize},
    window::{CursorIcon, Icon, ResizeDirection},
};

/// Width of the invisible resize border around the window, in logical pixels.
pub const RESIZE_BORDER: f64 = 5.0;

/// Width of a corner, along each edge, in logical pixels.
const CORNER: f64 = 12.0;

/// Which edge or corner of the window `pos` is on, if any.
pub fn resize_direction(
    pos: PhysicalPosition<f64>,
    size: PhysicalSize<u32>,
    scale: f64,
) -> Option<ResizeDirection> {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let border = RESIZE_BORDER * scale;
    let corner = CORNER * scale;

    let west = pos.x < border;
    let east = pos.x >= w - border;
    let north = pos.y < border;
    let south = pos.y >= h - border;
    let near_west = pos.x < corner;
    let near_east = pos.x >= w - corner;
    let near_north = pos.y < corner;
    let near_south = pos.y >= h - corner;

    use ResizeDirection::*;
    Some(match () {
        _ if (north && near_west) || (west && near_north) => NorthWest,
        _ if (north && near_east) || (east && near_north) => NorthEast,
        _ if (south && near_west) || (west && near_south) => SouthWest,
        _ if (south && near_east) || (east && near_south) => SouthEast,
        _ if north => North,
        _ if south => South,
        _ if west => West,
        _ if east => East,
        _ => return None,
    })
}

pub fn cursor_for(direction: Option<ResizeDirection>) -> CursorIcon {
    use ResizeDirection::*;
    match direction {
        Some(North | South) => CursorIcon::NsResize,
        Some(East | West) => CursorIcon::EwResize,
        Some(NorthWest | SouthEast) => CursorIcon::NwseResize,
        Some(NorthEast | SouthWest) => CursorIcon::NeswResize,
        None => CursorIcon::Default,
    }
}

/// The app icon, drawn in code: a rust-coloured magnifying glass on a rounded square.
pub fn app_icon() -> Option<Icon> {
    const N: u32 = 64;
    Icon::from_rgba(icon_rgba(N), N, N).ok()
}

/// RGBA pixels of the app icon at `size`×`size`. The design is laid out on a 64×64 grid.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let bg = [0x1f, 0x1b, 0x18];
    let fg = [0xe0, 0x6c, 0x2f];
    // Grid units per pixel: distances are measured on the grid, coverage in pixels.
    let unit = 64.0 / f64::from(size);
    let cov = |d: f64| coverage(d / unit);

    for y in 0..size {
        for x in 0..size {
            let (px, py) = ((x as f64 + 0.5) * unit, (y as f64 + 0.5) * unit);

            // Rounded-square background.
            let tile = cov(rounded_rect_dist(px, py, 32.0, 32.0, 31.0, 12.0));
            // Lens: a ring centred at (27, 27).
            let ring = cov((dist(px, py, 27.0, 27.0) - 14.0).abs() - 4.0);
            // Handle: a thick segment from the lens to the corner.
            let handle = cov(segment_dist(px, py, (38.0, 38.0), (49.0, 49.0)) - 5.0);
            let mark = ring.max(handle);

            for c in 0..3 {
                let v = f64::from(bg[c]) * (1.0 - mark) + f64::from(fg[c]) * mark;
                rgba.push(v.round() as u8);
            }
            rgba.push((tile * 255.0).round() as u8);
        }
    }
    rgba
}

/// Anti-aliased coverage of a shape from its signed distance (negative = inside).
fn coverage(signed_dist: f64) -> f64 {
    (0.5 - signed_dist).clamp(0.0, 1.0)
}

fn dist(x: f64, y: f64, cx: f64, cy: f64) -> f64 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()
}

fn segment_dist(x: f64, y: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    dist(x, y, a.0 + t * dx, a.1 + t * dy)
}

fn rounded_rect_dist(x: f64, y: f64, cx: f64, cy: f64, half: f64, radius: f64) -> f64 {
    let qx = (x - cx).abs() - (half - radius);
    let qy = (y - cy).abs() - (half - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - radius
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(x: f64, y: f64) -> Option<ResizeDirection> {
        resize_direction(
            PhysicalPosition::new(x, y),
            PhysicalSize::new(800, 600),
            1.0,
        )
    }

    #[test]
    fn edges_and_corners() {
        assert_eq!(dir(400.0, 300.0), None);
        assert_eq!(dir(400.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(dir(799.0, 300.0), Some(ResizeDirection::East));
        assert_eq!(dir(2.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(dir(795.0, 599.0), Some(ResizeDirection::SouthEast));
    }

    #[test]
    fn icon_builds() {
        assert!(app_icon().is_some());
    }
}
