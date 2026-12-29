//! Just enough PNG to make an app's icons: reading one, scaling it down, and writing the result.

use std::io::{Read, Write};

use flate2::Crc;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Larger than any icon, and small enough to decode in memory.
const MAX_SIDE: usize = 8192;

/// An image with one byte each of red, green, blue and alpha per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Pixels in a row.
    pub width: usize,
    /// Rows.
    pub height: usize,
    /// Row after row, from the top left.
    pub pixels: Vec<[u8; 4]>,
}

impl Image {
    /// A `side` x `side` image with every pixel set to what `pixel` returns for its `(x, y)`.
    pub fn square(side: usize, mut pixel: impl FnMut(usize, usize) -> [u8; 4]) -> Self {
        let pixels = (0..side * side).map(|i| pixel(i % side, i / side)).collect();
        Self { width: side, height: side, pixels }
    }

    /// Reads a PNG.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut rest = bytes.strip_prefix(SIGNATURE).ok_or("it is not a PNG")?;
        let (mut header, mut palette, mut palette_alpha) = (None, Vec::new(), Vec::new());
        let mut compressed = Vec::new();
        while let Some((length, after)) = rest.split_first_chunk::<4>() {
            let length = u32::from_be_bytes(*length) as usize;
            // The kind of the chunk, its data and its checksum.
            let chunk = after.get(..length.saturating_add(8)).ok_or("it is cut short")?;
            let data = &chunk[4..4 + length];
            match &chunk[..4] {
                b"IHDR" => header = Some(Header::parse(data)?),
                b"PLTE" => palette = data.as_chunks::<3>().0.to_vec(),
                b"tRNS" => palette_alpha = data.to_vec(),
                b"IDAT" => compressed.extend_from_slice(data),
                b"IEND" => break,
                _ => {}
            }
            rest = &after[length + 8..];
        }
        let header = header.ok_or("it has no header")?;

        let bits_per_pixel = header.channels * header.depth;
        let stride = (header.width * bits_per_pixel).div_ceil(8);
        let mut raw = Vec::new();
        ZlibDecoder::new(compressed.as_slice())
            .take(((stride + 1) * header.height) as u64)
            .read_to_end(&mut raw)
            .map_err(|e| format!("its pixels cannot be read: {e}"))?;
        if raw.len() != (stride + 1) * header.height {
            return Err("it is cut short".to_string());
        }

        let mut pixels = Vec::with_capacity(header.width * header.height);
        let mut above = vec![0; stride];
        for row in raw.chunks_exact_mut(stride + 1) {
            let (filter, row) = row.split_at_mut(1);
            unfilter(filter[0], row, &above, bits_per_pixel.div_ceil(8))?;
            for x in 0..header.width {
                // The most significant byte of a 16-bit sample is all that shows.
                let sample = |channel: usize| -> u8 {
                    let bit = (x * header.channels + channel) * header.depth;
                    match header.depth {
                        8 | 16 => row[bit / 8],
                        depth => (row[bit / 8] >> (8 - depth - bit % 8)) & ((1 << depth) - 1),
                    }
                };
                pixels.push(match header.colour {
                    Colour::Grey => {
                        let grey = match header.depth {
                            8 | 16 => sample(0),
                            depth => sample(0) * (255 / ((1 << depth) - 1)) as u8,
                        };
                        [grey, grey, grey, 255]
                    }
                    Colour::GreyAlpha => [sample(0), sample(0), sample(0), sample(1)],
                    Colour::Rgb => [sample(0), sample(1), sample(2), 255],
                    Colour::Rgba => [sample(0), sample(1), sample(2), sample(3)],
                    Colour::Palette => {
                        let index = usize::from(sample(0));
                        let [r, g, b] = *palette.get(index).ok_or("it uses a colour it does not define")?;
                        [r, g, b, palette_alpha.get(index).copied().unwrap_or(255)]
                    }
                });
            }
            above.copy_from_slice(row);
        }
        Ok(Self { width: header.width, height: header.height, pixels })
    }

    /// Writes a PNG, without an alpha channel if every pixel is opaque.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let is_opaque = self.pixels.iter().all(|pixel| pixel[3] == 255);
        let channels = if is_opaque { 3 } else { 4 };
        let mut raw = Vec::with_capacity((self.width * channels + 1) * self.height);
        for row in self.pixels.chunks_exact(self.width) {
            // Filter 1: each byte less the one of the pixel before it.
            raw.push(1);
            let mut before = [0; 4];
            for pixel in row {
                raw.extend((0..channels).map(|c| pixel[c].wrapping_sub(before[c])));
                before = *pixel;
            }
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let compressed = encoder
            .write_all(&raw)
            .and_then(|()| encoder.finish())
            .map_err(|e| format!("cannot compress an image: {e}"))?;

        let mut header = Vec::with_capacity(13);
        header.extend_from_slice(&(self.width as u32).to_be_bytes());
        header.extend_from_slice(&(self.height as u32).to_be_bytes());
        header.extend_from_slice(&[8, if is_opaque { 2 } else { 6 }, 0, 0, 0]);
        let mut png = SIGNATURE.to_vec();
        for (kind, data) in [(b"IHDR", &header), (b"IDAT", &compressed), (b"IEND", &Vec::new())] {
            let mut crc = Crc::new();
            crc.update(kind);
            crc.update(data);
            png.extend_from_slice(&(data.len() as u32).to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(data);
            png.extend_from_slice(&crc.sum().to_be_bytes());
        }
        Ok(png)
    }

    /// The image at `side` x `side`, each pixel the average of the ones it covers.
    pub fn scaled(&self, side: usize) -> Self {
        // `(source index, share of it)` for each index of the result, along one axis.
        let covered = |index: usize, length: usize| {
            let scale = length as f32 / side as f32;
            let (from, to) = (index as f32 * scale, (index + 1) as f32 * scale);
            let last = (to.ceil() as usize).min(length);
            (from as usize..last)
                .map(move |i| (i, (to.min((i + 1) as f32) - from.max(i as f32)).max(0.0)))
        };
        Self::square(side, |x, y| {
            // Colours count for as much as they are visible.
            let (mut colour, mut alpha, mut area) = ([0.0_f32; 3], 0.0, 0.0);
            for (row, tall) in covered(y, self.height) {
                for (column, wide) in covered(x, self.width) {
                    let pixel = self.pixels[row * self.width + column];
                    let share = tall * wide;
                    let visible = share * f32::from(pixel[3]);
                    for (sum, value) in colour.iter_mut().zip(pixel) {
                        *sum += visible * f32::from(value);
                    }
                    alpha += visible;
                    area += share;
                }
            }
            if alpha <= 0.0 {
                return [0; 4];
            }
            let [r, g, b] = colour.map(|sum| (sum / alpha).round() as u8);
            [r, g, b, (alpha / area).round() as u8]
        })
    }

    /// The image over a background of `colour`, without transparency.
    pub fn over(&self, colour: [u8; 3]) -> Self {
        let pixels = self
            .pixels
            .iter()
            .map(|pixel| {
                let alpha = u32::from(pixel[3]);
                let mix = |c: usize| {
                    ((u32::from(pixel[c]) * alpha + u32::from(colour[c]) * (255 - alpha) + 127) / 255) as u8
                };
                [mix(0), mix(1), mix(2), 255]
            })
            .collect();
        Self { pixels, ..*self }
    }
}

#[derive(Clone, Copy)]
enum Colour {
    Grey,
    Rgb,
    Palette,
    GreyAlpha,
    Rgba,
}

struct Header {
    width: usize,
    height: usize,
    /// Bits per sample.
    depth: usize,
    colour: Colour,
    /// Samples per pixel.
    channels: usize,
}

impl Header {
    fn parse(data: &[u8]) -> Result<Self, String> {
        let [w0, w1, w2, w3, h0, h1, h2, h3, depth, colour, _, _, interlace] =
            *<&[u8; 13]>::try_from(data).map_err(|_| "its header is damaged")?;
        let width = u32::from_be_bytes([w0, w1, w2, w3]) as usize;
        let height = u32::from_be_bytes([h0, h1, h2, h3]) as usize;
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(format!("it is {width} x {height} pixels"));
        }
        if interlace != 0 {
            return Err("it is interlaced: save it again without interlacing".to_string());
        }
        let (colour, channels) = match (colour, depth) {
            (0, 1 | 2 | 4 | 8 | 16) => (Colour::Grey, 1),
            (2, 8 | 16) => (Colour::Rgb, 3),
            (3, 1 | 2 | 4 | 8) => (Colour::Palette, 1),
            (4, 8 | 16) => (Colour::GreyAlpha, 2),
            (6, 8 | 16) => (Colour::Rgba, 4),
            _ => return Err("its header is damaged".to_string()),
        };
        Ok(Self { width, height, depth: usize::from(depth), colour, channels })
    }
}

/// Undoes the filter of one row, given the row above it.
fn unfilter(filter: u8, row: &mut [u8], above: &[u8], bytes_per_pixel: usize) -> Result<(), String> {
    for i in 0..row.len() {
        let left = if i >= bytes_per_pixel { row[i - bytes_per_pixel] } else { 0 };
        let corner = if i >= bytes_per_pixel { above[i - bytes_per_pixel] } else { 0 };
        let up = above[i];
        let predicted = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => left.midpoint(up),
            4 => {
                let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
                let (to_left, to_up, to_corner) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                if to_left <= to_up && to_left <= to_corner {
                    left
                } else if to_up <= to_corner {
                    up
                } else {
                    corner
                }
            }
            _ => return Err("its pixels are damaged".to_string()),
        };
        row[i] = row[i].wrapping_add(predicted);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_survives_being_written_and_read() {
        let image = Image::square(33, |x, y| [x as u8 * 7, y as u8 * 5, (x * y) as u8, 255 - x as u8]);
        assert_eq!(Image::decode(&image.encode().unwrap()).unwrap(), image);
        let opaque = image.over([10, 20, 30]);
        let png = opaque.encode().unwrap();
        assert_eq!(png[25], 2, "RGB, without an alpha channel");
        assert_eq!(Image::decode(&png).unwrap(), opaque);
    }

    #[test]
    fn every_filter_is_undone() {
        let above = [10, 20, 30, 40];
        for (filter, expected) in [
            (0, [1, 2, 3, 4]),
            (1, [1, 2, 4, 6]),
            (2, [11, 22, 33, 44]),
            (3, [6, 12, 21, 30]),
            (4, [11, 22, 33, 44]),
        ] {
            let mut row = [1, 2, 3, 4];
            unfilter(filter, &mut row, &above, 2).unwrap();
            assert_eq!(row, expected, "filter {filter}");
        }
        assert!(unfilter(5, &mut [0], &[0], 1).is_err());
    }

    #[test]
    fn scaling_averages_and_ignores_the_colour_of_what_is_transparent() {
        let half = Image::square(4, |x, _| if x < 2 { [200, 0, 0, 255] } else { [0, 255, 0, 0] });
        assert_eq!(half.scaled(2).pixels, [[200, 0, 0, 255], [0; 4], [200, 0, 0, 255], [0; 4]]);
        assert_eq!(half.scaled(1).pixels, [[200, 0, 0, 128]]);
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let png = Image::square(8, |x, y| [x as u8, y as u8, 0, 255]).encode().unwrap();
        assert!(Image::decode(b"GIF89a").unwrap_err().contains("not a PNG"));
        for end in 8..png.len() - 12 {
            assert!(Image::decode(&png[..end]).is_err(), "{end}");
        }
        let mut interlaced = png;
        interlaced[28] = 1;
        assert!(Image::decode(&interlaced).unwrap_err().contains("interlac"));
    }
}
