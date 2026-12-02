//! A frame written as a PNG file, for looking at what the window drew (`--capture`). The pixels are stored without
//! compression: the writer is a few lines and needs no dependency.

use std::io::{self, Write};

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in bytes.chunks(5000) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}

fn chunk(out: &mut impl Write, kind: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.write_all(&(data.len() as u32).to_be_bytes())?;
    out.write_all(&body)?;
    out.write_all(&crc32(&body).to_be_bytes())
}

/// Writes RGBA rows (from the top, 8 bits a channel) as a PNG file.
pub fn write(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> io::Result<()> {
    let row = 4 * width as usize;
    // Every row starts with its filter: none.
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    for pixels in rgba.chunks(row) {
        raw.push(0);
        raw.extend_from_slice(pixels);
    }
    // A zlib stream of stored blocks.
    let mut data = vec![0x78, 0x01];
    let blocks = raw.chunks(65535).count();
    for (k, block) in raw.chunks(65535).enumerate() {
        data.push((k + 1 == blocks) as u8);
        data.extend_from_slice(&(block.len() as u16).to_le_bytes());
        data.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        data.extend_from_slice(block);
    }
    data.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])?;
    chunk(&mut out, b"IHDR", &header)?;
    chunk(&mut out, b"IDAT", &data)?;
    chunk(&mut out, b"IEND", &[])?;
    out.flush()
}
