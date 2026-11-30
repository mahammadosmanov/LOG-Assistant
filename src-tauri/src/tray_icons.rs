use crate::sync_engine::TrayStatus;
use tauri::image::Image;

pub fn build_tray_icon(status: TrayStatus) -> Image<'static> {
    let size: usize = 32;
    let mut rgba = vec![0u8; size * size * 4];

    let (dot_r, dot_g, dot_b) = match status {
        TrayStatus::Available => (34u8, 197u8, 94u8),      // Green
        TrayStatus::SelfInLog => (59u8, 130u8, 246u8),     // Blue
        TrayStatus::PeerInLog => (245u8, 158u8, 11u8),     // Amber
        TrayStatus::ActionNeeded => (239u8, 68u8, 68u8),   // Red
        TrayStatus::Disconnected => (148u8, 163u8, 184u8), // Slate
    };

    let put_px = |buf: &mut [u8], x: usize, y: usize, r: u8, g: u8, b: u8, a: u8| {
        if x < size && y < size {
            let idx = (y * size + x) * 4;
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = a;
        }
    };

    // Draw clean rounded sheet icon body
    for y in 4..26 {
        for x in 4..22 {
            let corner = (x == 4 || x == 21) && (y == 4 || y == 25);
            if corner {
                continue;
            }
            let border = x == 4 || x == 21 || y == 4 || y == 25;
            if border {
                put_px(&mut rgba, x, y, 226, 232, 240, 255);
            } else if y < 9 {
                put_px(&mut rgba, x, y, 16, 185, 129, 235);
            } else {
                put_px(&mut rgba, x, y, 248, 250, 252, 240);
            }
        }
    }

    // Subtle grid lines inside sheet
    for x in 7..19 {
        put_px(&mut rgba, x, 13, 148, 163, 184, 210);
        put_px(&mut rgba, x, 18, 148, 163, 184, 210);
    }
    for y in 10..23 {
        put_px(&mut rgba, 12, y, 148, 163, 184, 210);
    }

    // Status badge circle at bottom-right (center 23.0, 23.0)
    let cx = 22.5f32;
    let cy = 22.5f32;
    for y in 14..32 {
        for x in 14..32 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 7.2 && dist > 5.2 {
                put_px(&mut rgba, x, y, 15, 23, 42, 245);
            } else if dist <= 5.2 {
                put_px(&mut rgba, x, y, dot_r, dot_g, dot_b, 255);
            }
        }
    }

    Image::new_owned(rgba, size as u32, size as u32)
}
