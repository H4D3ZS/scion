//! The application's photography, which is not photography.
//!
//! A travel application is mostly pictures, and a reference application may not ship pictures of
//! real places: there is no licence for them, no network to fetch them over, and a committed
//! binary would make the repository heavy. So each place gets a **plate** — a landscape generated
//! from its seed: a graded sky, a sun or a moon, a horizon, and a ridge whose profile the seed
//! decides. On a host with a filesystem it is written once to the temporary directory as a PNG and
//! loaded by `file://` URL, which puts it through the same off-main decode, downsample, cache and
//! fade that an `https://` photograph goes through; a `wasm32` guest cannot write one, so it names
//! the file relatively and [`write_plates`] puts them beside the page that asks for them.
//! [`alt_text`] says what it is, so no screen claims otherwise.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Plate width in pixels. Landscape, and larger than any frame it is drawn into, so the image
/// pipeline is doing real downsampling rather than upscaling a thumbnail.
pub const PLATE_W: usize = 768;
/// Plate height in pixels (3:2, the ratio a camera gives you).
pub const PLATE_H: usize = 512;

/// The most a stored `deflate` block holds.
const BLOCK: usize = 65_535;
/// How many bytes a plate's file is. It is not compressed, so this is arithmetic: the scanlines, five
/// bytes a block and six around them, and the PNG's signature and three chunks.
const PLATE_BYTES: usize = {
    let raw = PLATE_H * (3 * PLATE_W + 1);
    raw + 5 * raw.div_ceil(BLOCK) + 6 + 8 + 13 + 3 * 12
};

/// How many distinct plates exist before they repeat.
pub const PLATES: u32 = 18;

/// URL of the plate for `seed`, generated on first use.
///
/// A `wasm32` guest has no filesystem to write to, so it can only name one and hope the host has
/// it. The name it gives is **relative**, which is what makes the difference in a browser: the
/// page resolves `scion-travel-plate-3.png` against itself, so a web bundle that carries the
/// plates beside `index.html` shows this application's pictures. It used to name
/// `file:///scion-travel-plate-3.png`, which no browser will load from an `http://` page and which
/// points at the filesystem root from a `file://` one — so on the web host every hero, card and
/// gallery page of a picture-led application was a flat fill, and nothing said so.
///
/// Where there is no such file — `scion dev`'s hot-reload host, an OTA patch — the stage still
/// shows its own fill, exactly as before.
#[must_use]
pub fn plate_url(seed: u32) -> String {
    let seed = seed % PLATES;
    if cfg!(target_family = "wasm") {
        return plate_file(seed);
    }
    format!("file://{}", plate_in(&std::env::temp_dir(), seed).display())
}

/// What the plate for `seed` is called, wherever it is kept.
///
/// One name for both: what a guest asks a page for, and what [`plate_in`] writes. Were they two
/// strings, a host could serve every plate under a name nothing asks for and look right doing it.
fn plate_file(seed: u32) -> String {
    format!("scion-travel-plate-{}.png", seed % PLATES)
}

/// Where the plate for `seed` is in `dir`, once it is there.
///
/// A plate is as good as its last byte, and every plate is the same size, so one of any other size is
/// what a write that died left behind and is drawn again. A disk with no room for it leaves the URL
/// naming nothing, and the stage shows its own fill, as it does on a guest.
fn plate_in(dir: &Path, seed: u32) -> PathBuf {
    let seed = seed % PLATES;
    let path = dir.join(plate_file(seed));
    if fs::metadata(&path).map_or(true, |m| m.len() != PLATE_BYTES as u64) {
        // Finished beside its place and moved over, so nothing ever decodes half of one.
        let part = dir.join(format!("scion-travel-plate-{seed}.{}.part", unique()));
        if fs::write(&part, plate_png(seed)).and_then(|()| fs::rename(&part, &path)).is_err() {
            let _ = fs::remove_file(&part);
        }
    }
    path
}

/// A name no other thread or process is using, for a file that is about to be renamed.
fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// What a screen reader is told about any plate: what it is, and what it is not.
#[must_use]
pub fn alt_text(place: &str) -> String {
    format!("A generated landscape standing in for {place}. Not a photograph of the real place.")
}

/// The caption printed under a plate in the galleries.
#[must_use]
pub fn caption(place: &str, index: usize) -> String {
    const LIGHT: [&str; 6] = [
        "first light",
        "late morning",
        "the middle of the day",
        "the hour before sunset",
        "dusk",
        "after dark",
    ];
    format!("{place}, {}", LIGHT[index % LIGHT.len()])
}

/// `(top of sky, horizon, ridge, foreground)` for `seed`, as packed `0xRRGGBB`.
const fn palette(seed: u32) -> [u32; 4] {
    // Six graded skies, each with a cool and a warm ridge, which is enough variety that a grid of
    // twelve cards does not look like one card twelve times.
    const SKIES: [[u32; 4]; 18] = [
        [0x1E_3A8A, 0x60_A5FA, 0x1E_293B, 0x0F_172A], // blue hour over slate
        [0x7C_2D12, 0xFB_923C, 0x43_1407, 0x1C_0A03], // desert sunset
        [0x0F_766E, 0x5E_EAD4, 0x06_3F3A, 0x02_2422], // teal coast
        [0x4C_1D95, 0xC4_B5FD, 0x2E_1065, 0x1A_0940], // violet dusk
        [0x9D_174D, 0xFD_A4AF, 0x50_0724, 0x2B_0413], // rose evening
        [0x92_400E, 0xFC_D34D, 0x45_1A03, 0x24_0E01], // amber plain
        [0x07_5985, 0x7D_D3FC, 0x0C_4A6E, 0x08_2F49], // cold sea
        [0x3F_6212, 0xBE_F264, 0x1A_2E05, 0x0D_1902], // green valley
        [0x6B_21A8, 0xE9_D5FF, 0x3B_0764, 0x1F_0338], // orchid morning
        [0x99_1B1B, 0xFC_A5A5, 0x45_0A0A, 0x26_0505], // red rock
        [0x15_5E75, 0x67_E8F9, 0x08_3344, 0x04_1E28], // lagoon
        [0xA1_6207, 0xFD_E68A, 0x45_2C06, 0x25_1703], // dry season
        [0x1E_40AF, 0x93_C5FD, 0x17_2554, 0x0B_1430], // high altitude
        [0xBE_185D, 0xF9_A8D4, 0x59_0820, 0x2F_0411], // tropic night
        [0x0E_7490, 0xA5_F3FC, 0x0A_3F52, 0x05_2430], // island shelf
        [0x86_198F, 0xF0_ABFC, 0x4A_0A4F, 0x27_052A], // volcanic haze
        [0x16_5340, 0x6E_E7B7, 0x05_2E22, 0x02_1A13], // rainforest
        [0xB4_5309, 0xFE_D7AA, 0x51_1F02, 0x2B_1001], // savannah
    ];
    SKIES[(seed % PLATES) as usize]
}

/// A deterministic pseudo-random sequence: enough to shape a ridge, small enough to inline.
const fn noise(seed: u32, i: u32) -> u32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2545_F491);
    x ^ (x >> 13)
}

/// A plate for `seed`, as an uncompressed PNG.
fn plate_png(seed: u32) -> Vec<u8> {
    let seed = seed % PLATES;
    let [sky_top, sky_low, ridge, fore] = palette(seed);
    let channel = |rgb: u32, c: usize| ((rgb >> (16 - 8 * c)) & 0xFF) as f32;

    let (w, h) = (PLATE_W, PLATE_H);
    let horizon = h as f32 * 0.62;
    // Sun or moon: high and small after dark, low and large at golden hour.
    let night = seed % 3 == 2;
    let orb_x = w as f32 * (0.18 + 0.64 * ((noise(seed, 1) % 1000) as f32 / 1000.0));
    let orb_y = horizon * (if night { 0.26 } else { 0.72 });
    let orb_r = h as f32 * (if night { 0.035 } else { 0.07 });

    // The ridge: three sine terms with seed-chosen periods, so some places get mountains and
    // some get a low, even skyline.
    let terms: [(f32, f32, f32); 3] = [
        (2.0 + (noise(seed, 2) % 4) as f32, 0.055, (noise(seed, 3) % 628) as f32 / 100.0),
        (5.0 + (noise(seed, 4) % 7) as f32, 0.028, (noise(seed, 5) % 628) as f32 / 100.0),
        (11.0 + (noise(seed, 6) % 13) as f32, 0.014, (noise(seed, 7) % 628) as f32 / 100.0),
    ];
    let ridge_at = |x: f32| {
        let t = x / w as f32;
        let mut y = horizon;
        for (freq, amp, phase) in terms {
            y -= h as f32 * amp * (t * freq * std::f32::consts::TAU + phase).sin();
        }
        y
    };

    let mut raw = Vec::with_capacity(h * (3 * w + 1));
    for y in 0..h {
        raw.push(0); // PNG filter: none
        for x in 0..w {
            let (fx, fy) = (x as f32, y as f32);
            let ridge_y = ridge_at(fx);
            for c in 0..3 {
                let value = if fy < ridge_y {
                    // Sky: graded top to horizon, with the orb and its glow over it.
                    let t = (fy / horizon).clamp(0.0, 1.0).powf(0.8);
                    let base = channel(sky_top, c) * (1.0 - t) + channel(sky_low, c) * t;
                    let d = ((fx - orb_x).powi(2) + (fy - orb_y).powi(2)).sqrt();
                    let disc = 1.0 - ((d - orb_r) / 3.0).clamp(0.0, 1.0);
                    let glow = (1.0 - (d / (orb_r * 7.0)).clamp(0.0, 1.0)).powi(3) * 0.55;
                    let lit = (disc + glow * (1.0 - disc)).clamp(0.0, 1.0);
                    base + (250.0 - base) * lit
                } else {
                    // Below the ridge: the ridge colour, deepening into the foreground, with a
                    // soft band of reflected sky where the land meets the bottom of the frame.
                    let t = ((fy - ridge_y) / (h as f32 - ridge_y)).clamp(0.0, 1.0);
                    let base = channel(ridge, c) * (1.0 - t) + channel(fore, c) * t;
                    let shimmer = (1.0 - ((fx - orb_x).abs() / (w as f32 * 0.22)).clamp(0.0, 1.0))
                        * (1.0 - t).powi(2)
                        * 0.30;
                    base + (channel(sky_low, c) - base) * shimmer
                };
                raw.push(value.clamp(0.0, 255.0) as u8);
            }
        }
    }
    encode_png(&raw, w, h)
}

/// Wraps raw `filter + RGB` scanlines in a PNG with stored (uncompressed) zlib blocks. Writing
/// the deflate ourselves keeps the lab free of an image-encoding dependency; the decoder on each
/// platform is the real one.
fn encode_png(raw: &[u8], width: usize, height: usize) -> Vec<u8> {
    let crc = |chunk: &[u8]| -> u32 {
        !chunk.iter().fold(!0u32, |mut c, byte| {
            c ^= u32::from(*byte);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            c
        })
    };
    let mut zlib = vec![0x78, 0x01];
    for (i, block) in raw.chunks(BLOCK).enumerate() {
        let last = (i + 1) * BLOCK >= raw.len();
        let len = block.len() as u16;
        zlib.push(u8::from(last));
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for byte in raw {
        s1 = (s1 + u32::from(*byte)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        png.extend_from_slice(&body);
        png.extend_from_slice(&crc(&body).to_be_bytes());
    };
    let mut ihdr = (width as u32).to_be_bytes().to_vec();
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit, truecolor
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plate_is_a_png_of_the_stated_size() {
        let png = plate_png(3);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        assert_eq!((w as usize, h as usize), (PLATE_W, PLATE_H));
        assert_eq!(png[24], 8, "8 bits a channel");
        assert_eq!(png[25], 2, "truecolor");
        assert_eq!(png.len(), PLATE_BYTES, "a whole plate would be taken for a broken one, every time");
    }

    #[test]
    fn the_same_place_always_gets_the_same_plate() {
        assert_eq!(plate_png(5), plate_png(5));
        assert_ne!(plate_png(5), plate_png(6));
        assert_eq!(plate_png(5), plate_png(5 + PLATES), "plates repeat, deterministically");
    }

    /// An empty directory for one test, so a plate an earlier run left behind proves nothing.
    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scion-travel-media-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a directory");
        dir
    }

    #[test]
    fn a_plate_is_written_once_and_found_again() {
        let dir = dir("once");
        let path = plate_in(&dir, 11);
        assert_eq!(fs::read(&path).expect("the plate"), plate_png(11), "what was written is not the plate");
        let written = fs::metadata(&path).and_then(|m| m.modified()).expect("its time");
        assert_eq!(plate_in(&dir, 11 + PLATES), path, "a seed past the last plate is the same plate again");
        assert_eq!(fs::metadata(&path).and_then(|m| m.modified()).expect("its time"), written, "drawn twice");
        assert_eq!(fs::read_dir(&dir).expect("the directory").count(), 1, "something was left beside it");
        fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[test]
    fn a_plate_cut_short_is_drawn_again() {
        let dir = dir("short");
        let whole = plate_png(4);
        fs::write(dir.join("scion-travel-plate-4.png"), &whole[..whole.len() / 2]).expect("half a plate");
        assert_eq!(fs::read(plate_in(&dir, 4)).expect("the plate"), whole, "half a picture was kept for good");
        fs::remove_dir_all(&dir).expect("cleaned up");
    }

    /// The name a guest asks for has to be relative, and has to be the name of the file a host can
    /// put beside the page.
    ///
    /// An absolute `file:///` one — which this returned until FRAMEWORK-08.3 P7 — is unloadable
    /// from an `http://` page and points at the filesystem root from a `file://` one. That is how a
    /// picture-led application came to draw every hero, card and gallery page as a flat fill on the
    /// web host, with nothing saying so.
    #[test]
    fn a_guest_asks_for_a_plate_by_a_name_a_page_can_resolve() {
        let dir = dir("bundle");
        for seed in 0..PLATES {
            // The very string the `wasm32` branch of `plate_url` returns.
            let asked = plate_file(seed);
            assert!(!asked.contains("://") && !asked.starts_with('/'), "{asked} is not relative");
            // What a host serving the bundle would have to put there, under exactly that name.
            assert_eq!(plate_in(&dir, seed), dir.join(&asked), "the file is not named what is asked for");
            let found = fs::read(dir.join(&asked)).expect(&asked);
            assert_eq!(found, plate_png(seed), "{asked} is not the plate");
        }
        fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[test]
    fn every_plate_says_what_it_is() {
        let alt = alt_text("Lisbon");
        assert!(alt.contains("Lisbon"));
        assert!(alt.contains("Not a photograph"), "the plate must not pass itself off as one");
        assert!(caption("Lisbon", 0).contains("first light"));
    }
}
