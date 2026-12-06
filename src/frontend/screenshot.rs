use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Next screenshot path: `screenshots/psx_<unix-time>.bmp`.
pub fn next_path() -> PathBuf {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let dir = Path::new("screenshots");
    let _ = std::fs::create_dir_all(dir);
    dir.join(format!("psx_{seconds}.bmp"))
}

/// Writes an 8-bit-per-channel RGB buffer as a bottom-up 24-bit BMP.
pub fn save_bmp(path: &Path, rgb: &[u8], width: u32, height: u32) -> std::io::Result<()> {
    let width = width.max(1);
    let height = height.max(1);
    let row_bytes = width as usize * 3;
    let padding = (4 - (row_bytes % 4)) % 4;
    let stride = row_bytes + padding;
    let image_size = stride as u32 * height;
    let file_size = 54 + image_size;

    let file = File::create(path)?;
    let mut out = BufWriter::new(file);

    // BITMAPFILEHEADER
    out.write_all(b"BM")?;
    out.write_all(&file_size.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&54u32.to_le_bytes())?;

    // BITMAPINFOHEADER
    out.write_all(&40u32.to_le_bytes())?;
    out.write_all(&(width as i32).to_le_bytes())?;
    out.write_all(&(height as i32).to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&24u16.to_le_bytes())?;
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&image_size.to_le_bytes())?;
    out.write_all(&2835i32.to_le_bytes())?;
    out.write_all(&2835i32.to_le_bytes())?;
    out.write_all(&0u32.to_le_bytes())?;
    out.write_all(&0u32.to_le_bytes())?;

    let pad = [0u8; 3];
    for y in (0..height as usize).rev() {
        let start = y * row_bytes;
        let row = &rgb[start..start + row_bytes];
        // BMP stores BGR.
        for pixel in row.chunks_exact(3) {
            out.write_all(&[pixel[2], pixel[1], pixel[0]])?;
        }
        out.write_all(&pad[..padding])?;
    }

    out.flush()
}
