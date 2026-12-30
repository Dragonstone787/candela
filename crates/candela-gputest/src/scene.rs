//! The rendered and the ray-traced loads, apart from any card: the scenes they
//! draw, the textures, the push constants, and how a picture is checked
//! (owner's addition to description 9.3: games use the graphics pipeline, and
//! many of them ray tracing, which a compute load never reaches; 9.1: "pure
//! compute cannot reach the raster and ROP power domains").
//!
//! **The rendered scene** ([`scene`]): thousands of triangles from tiny to
//! nearly the whole picture, in draws of 1 to 256 triangles, first opaque ones
//! (depth test and depth writes) then see-through ones (depth test, alpha
//! blending), each textured from two textures with mipmaps and linear filtering
//! at different scales. Two render targets: the colour (RGBA8, blended), and
//! a 32-bit word per pixel the fragment shader makes from the raw bits of
//! everything it read and computed (its interpolated inputs, both texture
//! samples, the colour), so a wrong bit anywhere in the front surface's work
//! changes the word, and blending can't fade it out (description 5.2: chains
//! must not decay).
//!
//! **The traced scene** ([`ray_mesh`], [`ray_instances`]): one mesh of
//! triangles placed many times (a bottom-level and a top-level acceleration
//! structure, built once), rays from a camera through every pixel and on from
//! each hit in a direction made from the hash so far; each hit's distance,
//! instance, triangle and barycentrics go into the pixel's word.
//!
//! **The check** (description 5.1, 5.2, 7.1 step 4): a picture is the card's
//! own work, not the CPU's (float rounding differs between drivers), so the
//! reference is the card's own picture, rendered twice at the start with
//! nothing changed and compared bit for bit ([`compare_takes`]); a picture that
//! doesn't repeat, or that is empty ([`plausible`]), is no reference, and the
//! card runs the compute load in its place. Then every frame is compared whole
//! with its reference **on the card**, by a compute dispatch in the same
//! submission that counts the words that differ, or-s their bits, keeps the
//! first one's place and leaves a marker ([`frame_errors`]); only those few
//! counters are read back. The hash words carry the frame's tag (as the
//! compute jobs' do), so a picture left over from an earlier frame can't pass.

use crate::check::Errors;
use crate::kernel::{GOLD, hash32};
use crate::rng::Rng;

/// Floats per vertex: position (x, y, z, w) and attributes (u, v, shade, alpha).
pub const VERTEX_FLOATS: usize = 8;
/// Bytes per vertex.
pub const VERTEX_BYTES: u32 = (VERTEX_FLOATS * 4) as u32;
/// Triangles in a draw: these sizes, at random (the last draw of each kind may
/// be smaller).
pub const DRAW_SIZES: [u32; 5] = [1, 4, 16, 64, 256];
/// The share of triangles that are see-through (drawn after the opaque ones).
pub const GLASS_SHARE: f64 = 0.4;
/// The textures' side, as a power of two (512 × 512, ten mip levels).
pub const TEXTURE_LOG2: u32 = 9;
/// The counters at the start of a frame's check buffer.
pub const COUNTER_WORDS: usize = 4;
/// Counter 3 before the check: no wrong word yet.
pub const NO_FIRST: u32 = u32::MAX;
/// The backdrop's depth: behind every other triangle (those are at 0.02 to 0.98).
pub const BACKDROP_Z: f32 = 0.99;

/// One draw: `count` vertices from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    pub first: u32,
    pub count: u32,
    /// See-through: blended, no depth writes.
    pub glass: bool,
}

/// A rendered scene: its vertices and its draws, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub vertices: Vec<f32>,
    pub draws: Vec<Draw>,
}

impl Scene {
    pub fn triangles(&self) -> u32 {
        (self.vertices.len() / VERTEX_FLOATS / 3) as u32
    }

    /// The vertices as bytes, for the vertex buffer.
    pub fn bytes(&self) -> Vec<u8> {
        self.vertices.iter().flat_map(|f| f.to_le_bytes()).collect()
    }
}

/// One triangle's vertices: a size class (most small, some medium, a few
/// nearly the whole picture), anywhere on the picture and a little beyond, at
/// any depth, its texture tiled 0.5 to 6 times across it.
fn triangle(rng: &mut Rng, glass: bool, out: &mut Vec<f32>) {
    let class = rng.unit();
    let r = if class < 0.70 {
        rng.range(0.02, 0.10)
    } else if class < 0.95 {
        rng.range(0.10, 0.60)
    } else {
        rng.range(0.60, 2.20)
    };
    let (cx, cy) = (rng.range(-1.1, 1.1), rng.range(-1.1, 1.1));
    let z = rng.range(0.02, 0.98);
    let a0 = rng.range(0.0, std::f64::consts::TAU);
    let tiling = rng.range(0.5, 6.0);
    let (ou, ov) = (rng.unit(), rng.unit());
    let shade = rng.unit();
    let alpha = if glass { rng.range(0.15, 0.6) } else { 1.0 };
    for k in 0..3 {
        let a = a0 + f64::from(k) * std::f64::consts::TAU / 3.0 + rng.range(-0.4, 0.4);
        let rr = r * rng.range(0.6, 1.0);
        let (x, y) = (cx + rr * a.cos(), cy + rr * a.sin());
        let (u, v) = (ou + (x - cx) * tiling / (2.0 * r.max(0.01)), ov + (y - cy) * tiling / (2.0 * r.max(0.01)));
        out.extend([x, y, z, 1.0, u, v, shade, alpha].map(|f| f as f32));
    }
}

/// Scene `seed` with `tris` triangles: first a backdrop over the whole picture
/// at the back (so every pixel gets a fragment and its hash word: a pixel left
/// at the clear value would carry no tag and couldn't be checked), then the
/// opaque ones, then the see-through ones, in draws of [`DRAW_SIZES`] triangles.
pub fn scene(seed: u64, tris: u32) -> Scene {
    let mut rng = Rng::new(seed ^ 0x5CE7_E000_0000_0001);
    let tris = tris.max(2);
    let glass = (f64::from(tris - 1) * GLASS_SHARE).round() as u32;
    let mut vertices = Vec::with_capacity(tris as usize * 3 * VERTEX_FLOATS);
    for (x, y) in [(-1.0f32, -1.0f32), (3.0, -1.0), (-1.0, 3.0)] {
        vertices.extend([x, y, BACKDROP_Z, 1.0, (x + 1.0) * 2.0, (y + 1.0) * 2.0, 0.5, 1.0]);
    }
    let mut draws = vec![Draw { first: 0, count: 3, glass: false }];
    for (n, is_glass) in [(tris - 1 - glass, false), (glass, true)] {
        let mut left = n;
        while left > 0 {
            let size = DRAW_SIZES[rng.below(DRAW_SIZES.len() as u64) as usize].min(left);
            let first = (vertices.len() / VERTEX_FLOATS) as u32;
            for _ in 0..size {
                triangle(&mut rng, is_glass, &mut vertices);
            }
            draws.push(Draw { first, count: size * 3, glass: is_glass });
            left -= size;
        }
    }
    Scene { vertices, draws }
}

/// RGBA8 texels as the card reads them (red in the lowest byte).
pub fn rgba(r: u32, g: u32, b: u32, a: u32) -> u32 {
    (r & 0xFF) | (g & 0xFF) << 8 | (b & 0xFF) << 16 | (a & 0xFF) << 24
}

/// Texture `seed`: its mip levels, each `side >> level` square, largest first.
/// Gradients with noise and stripes in level 0 (so that filtering between
/// texels has something to mix), each smaller level the rounded average of
/// four texels.
pub fn texture(seed: u32, log2: u32) -> Vec<Vec<u32>> {
    let side = 1u32 << log2;
    let mut level0 = Vec::with_capacity((side * side) as usize);
    for y in 0..side {
        for x in 0..side {
            let h = hash32(x ^ hash32(y ^ seed.wrapping_mul(GOLD)));
            let stripe = if ((x + 2 * y) / 16 + seed).is_multiple_of(2) { 0x30 } else { 0 };
            level0.push(rgba(
                (x * 255 / side) ^ (h & 0x3F),
                (y * 255 / side) ^ ((h >> 8) & 0x3F) ^ stripe,
                ((x + y) & 0xFF) ^ ((h >> 16) & 0x3F),
                0xC0 | (h >> 26),
            ));
        }
    }
    let mut levels = vec![level0];
    for l in 1..=log2 {
        let (s, prev) = (side >> l, side >> (l - 1));
        let up = levels.last().cloned().unwrap_or_default();
        let mut next = Vec::with_capacity((s * s) as usize);
        for y in 0..s {
            for x in 0..s {
                let at = |dx: u32, dy: u32| up[((2 * y + dy) * prev + 2 * x + dx) as usize];
                let quad = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                let ch = |c: u32| (quad.iter().map(|t| (t >> (8 * c)) & 0xFF).sum::<u32>() + 2) / 4;
                next.push(rgba(ch(0), ch(1), ch(2), ch(3)));
            }
        }
        levels.push(next);
    }
    levels
}

/// The traced mesh: `tris` triangles inside the cube from −1 to 1, nine floats
/// each (three corners).
pub fn ray_mesh(seed: u64, tris: u32) -> Vec<f32> {
    let mut rng = Rng::new(seed ^ 0x7A1C_E000_0000_0002);
    let mut out = Vec::with_capacity(tris as usize * 9);
    for _ in 0..tris {
        let c = [rng.range(-0.9, 0.9), rng.range(-0.9, 0.9), rng.range(-0.9, 0.9)];
        let r = rng.range(0.05, 0.4);
        for _ in 0..3 {
            for axis in c {
                out.push((axis + rng.range(-r, r)) as f32);
            }
        }
    }
    out
}

/// One placement of the traced mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayInstance {
    /// A 3 × 4 matrix, row by row (rotation and scale, then the translation).
    pub transform: [f32; 12],
    /// What the shader reads as the hit's instance index.
    pub custom: u32,
}

/// `n` placements of the mesh in a grid in front of the camera (which sits at
/// z = −4 looking along +z), each turned and scaled its own way.
pub fn ray_instances(seed: u64, n: u32) -> Vec<RayInstance> {
    let mut rng = Rng::new(seed ^ 0x1A57_A000_0000_0003);
    let side = (f64::from(n).sqrt().ceil() as u32).max(1);
    (0..n)
        .map(|i| {
            let (gx, gy) = (f64::from(i % side), f64::from(i / side));
            let span = f64::from(side.max(2) - 1);
            let tx = (gx / span - 0.5) * 6.0;
            let ty = (gy / span - 0.5) * 6.0;
            let tz = rng.range(2.0, 8.0);
            let s = rng.range(0.6, 1.4);
            let (a, b) = (rng.range(0.0, std::f64::consts::TAU), rng.range(0.0, std::f64::consts::TAU));
            let (ca, sa, cb, sb) = (a.cos(), a.sin(), b.cos(), b.sin());
            // Rotation about y by a, then about x by b, scaled.
            let m = [
                [ca * s, 0.0, sa * s, tx],
                [sa * sb * s, cb * s, -ca * sb * s, ty],
                [-sa * cb * s, sb * s, ca * cb * s, tz],
            ];
            let mut t = [0f32; 12];
            for (k, v) in m.iter().flatten().enumerate() {
                t[k] = *v as f32;
            }
            RayInstance { transform: t, custom: i }
        })
        .collect()
}

/// The scene fragment shader's push constants (three words).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScenePush {
    /// Xored into every hash word: [`crate::kernel::tag_word`] of the frame's tag.
    pub tag_word: u32,
    /// Test only: 0, or pixel + 1 whose hash word gets one bit flipped.
    pub flip: u32,
    /// The picture's width (for the pixel's index).
    pub width: u32,
}

impl ScenePush {
    pub const SIZE: u32 = 12;
    pub fn words(&self) -> [u32; 3] {
        [self.tag_word, self.flip, self.width]
    }
}

/// The ray tracer's push constants (six words).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RayPush {
    pub width: u32,
    pub height: u32,
    /// Rays per pixel (the first from the camera, then on from each hit).
    pub bounces: u32,
    pub tag_word: u32,
    /// Test only: 0, or pixel + 1 whose word gets one bit flipped.
    pub flip: u32,
    /// Which camera: each view is a picture with its own reference.
    pub view: u32,
}

impl RayPush {
    pub const SIZE: u32 = 24;
    pub fn words(&self) -> [u32; 6] {
        [self.width, self.height, self.bounces, self.tag_word, self.flip, self.view]
    }
}

/// The picture check's push constants (seven words): compare `words` words of
/// the frame with the reference from `ref_base`, the words in
/// `xor_lo..xor_hi` untagged first, with `threads` invocations; leave `marker`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComparePush {
    pub words: u32,
    pub threads: u32,
    pub tag_word: u32,
    pub xor_lo: u32,
    pub xor_hi: u32,
    pub marker: u32,
    pub ref_base: u32,
}

impl ComparePush {
    pub const SIZE: u32 = 28;
    pub fn words(&self) -> [u32; 7] {
        [self.words, self.threads, self.tag_word, self.xor_lo, self.xor_hi, self.marker, self.ref_base]
    }
}

/// The counters as they must be before a check: nothing wrong, no first word.
pub fn clear_counters(out: &mut [u32]) {
    out[..COUNTER_WORDS].copy_from_slice(&[0, 0, 0, NO_FIRST]);
}

/// What a frame's check counted (counter 0: wrong words, 1: every wrong bit,
/// 2: the marker it left, 3: the first wrong word's place). A missing marker
/// is a check that never ran: counted as one wrong word.
pub fn frame_errors(counters: &[u32], marker: u32, what: &str) -> Errors {
    let mut e = Errors::default();
    if counters[2] != marker {
        e.frame_words = 1;
        e.first = Some(format!("{what}: the picture's check didn't run"));
        return e;
    }
    let wrong = u64::from(counters[0]);
    if wrong > 0 {
        e.frame_words = wrong;
        e.bits = counters[1];
        e.first = Some(format!("{what}: {wrong} word{} wrong from word {}, bits {:08x}", if wrong == 1 { "" } else { "s" }, counters[3], counters[1]));
    }
    e
}

/// Untags the words in `range` (the hash words of a frame with `tag_word`).
pub fn untag(words: &mut [u32], tag_word: u32, range: std::ops::Range<usize>) {
    for w in &mut words[range] {
        *w ^= tag_word;
    }
}

/// Two takes of the same picture (untagged) must agree bit for bit to make a
/// reference: the differences, counted as reference errors.
pub fn compare_takes(a: &[u32], b: &[u32], what: &str) -> Errors {
    let mut e = Errors::default();
    if a.len() != b.len() {
        e.reference = 1;
        e.first = Some(format!("{what}: the two pictures differ in size"));
        return e;
    }
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            e.reference += 1;
            e.bits |= x ^ y;
            if e.first.is_none() {
                e.first = Some(format!("{what}: word {i} came out {x:08x} and {y:08x}"));
            }
        }
    }
    e
}

/// A picture that is nearly one value everywhere (nothing drawn, nothing hit)
/// checks nothing: at least a quarter of up to 4096 words spread over it must
/// differ from each other (64 at most asked).
pub fn plausible(words: &[u32]) -> Result<(), String> {
    if words.is_empty() {
        return Err("the picture is empty".into());
    }
    let step = (words.len() / 4096).max(1);
    let sample: Vec<u32> = words.iter().step_by(step).copied().collect();
    let distinct: std::collections::BTreeSet<u32> = sample.iter().copied().collect();
    let want = (sample.len() / 4).clamp(1, 64);
    if distinct.len() < want {
        return Err(format!("the picture has only {} different values in {} samples", distinct.len(), sample.len()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_has_its_triangles_in_draws_of_varying_size_opaque_first() {
        let s = scene(3, 5000);
        assert_eq!(s.triangles(), 5000);
        assert_eq!(s, scene(3, 5000), "the same seed draws the same scene");
        assert_ne!(s, scene(4, 5000));
        // The draws cover every vertex once, in order; the see-through ones last.
        let mut at = 0;
        let mut seen_glass = false;
        for d in &s.draws {
            assert_eq!(d.first, at);
            assert!(d.count % 3 == 0 && d.count >= 3 && d.count <= 3 * 256);
            at += d.count;
            assert!(!seen_glass || d.glass, "an opaque draw after a see-through one");
            seen_glass |= d.glass;
        }
        assert_eq!(at as usize * VERTEX_FLOATS, s.vertices.len());
        // The backdrop first, at the back, over the whole picture.
        assert_eq!(s.draws[0], Draw { first: 0, count: 3, glass: false });
        assert!(s.vertices[..3 * VERTEX_FLOATS].chunks(VERTEX_FLOATS).all(|v| v[2] == BACKDROP_Z && v[3] == 1.0 && v[7] == 1.0));
        let glass: u32 = s.draws.iter().filter(|d| d.glass).map(|d| d.count / 3).sum();
        assert_eq!(glass, 2000);
        let sizes: std::collections::BTreeSet<u32> = s.draws.iter().map(|d| d.count / 3).collect();
        assert!(sizes.len() >= 5, "{sizes:?}");
        // Tiny and nearly full-picture triangles, at depths inside 0..1, opaque
        // ones with alpha 1.
        let mut spans = Vec::new();
        for t in s.vertices.chunks(3 * VERTEX_FLOATS) {
            let xs = [t[0], t[8], t[16]];
            spans.push(xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min));
            for v in t.chunks(VERTEX_FLOATS) {
                assert!(v.iter().all(|f| f.is_finite()));
                assert!(v[2] > 0.0 && v[2] < 1.0 && v[3] == 1.0);
                assert!(v[7] > 0.0 && v[7] <= 1.0);
            }
        }
        assert!(spans.iter().any(|w| *w < 0.05) && spans.iter().any(|w| *w > 1.5));
        assert_eq!(s.bytes().len(), s.vertices.len() * 4);
    }

    #[test]
    fn textures_have_every_mip_level_averaged_from_the_one_above() {
        let t = texture(7, 4);
        assert_eq!(t.len(), 5);
        for (l, level) in t.iter().enumerate() {
            assert_eq!(level.len(), (16 >> l) * (16 >> l));
        }
        let up = &t[0];
        let ch = |w: u32, c: u32| (w >> (8 * c)) & 0xFF;
        for c in 0..4 {
            let sum = ch(up[0], c) + ch(up[1], c) + ch(up[16], c) + ch(up[17], c);
            assert_eq!(ch(t[1][0], c), (sum + 2) / 4);
        }
        assert_eq!(t.last().unwrap().len(), 1);
        assert_ne!(texture(7, 4), texture(8, 4));
        let distinct: std::collections::BTreeSet<u32> = up.iter().copied().collect();
        assert!(distinct.len() > 200, "level 0 varies from texel to texel");
        assert_eq!(rgba(1, 2, 3, 4), 0x0403_0201);
    }

    #[test]
    fn the_traced_scene_is_finite_and_in_front_of_the_camera() {
        let m = ray_mesh(1, 100);
        assert_eq!(m.len(), 900);
        assert!(m.iter().all(|f| f.is_finite() && f.abs() <= 1.3));
        assert_eq!(m, ray_mesh(1, 100));
        let inst = ray_instances(1, 16);
        assert_eq!(inst.len(), 16);
        for (i, r) in inst.iter().enumerate() {
            assert_eq!(r.custom, i as u32);
            assert!(r.transform.iter().all(|f| f.is_finite()));
            // In front of the camera at z = −4, inside the grid.
            assert!(r.transform[11] >= 2.0 && r.transform[11] <= 8.0);
            assert!(r.transform[3].abs() <= 3.0 && r.transform[7].abs() <= 3.0);
        }
        assert_eq!(ray_instances(2, 1).len(), 1);
    }

    #[test]
    fn a_frames_counters_say_what_was_wrong_and_whether_the_check_ran() {
        let mut c = vec![9u32; 8];
        clear_counters(&mut c);
        assert_eq!(&c[..4], &[0, 0, 0, NO_FIRST]);
        // The check never ran: no marker.
        let e = frame_errors(&c, 77, "scene");
        assert_eq!(e.frame_words, 1);
        assert!(e.first.unwrap().contains("didn't run"));
        c[2] = 77;
        assert!(!frame_errors(&c, 77, "scene").any());
        c[0] = 3;
        c[1] = 0x40;
        c[3] = 12;
        let e = frame_errors(&c, 77, "rays");
        assert_eq!((e.frame_words, e.bits, e.count()), (3, 0x40, 3));
        assert!(e.first.unwrap().contains("from word 12"));
    }

    #[test]
    fn takes_that_differ_are_no_reference() {
        let a: Vec<u32> = (0..1000).map(hash32).collect();
        assert!(!compare_takes(&a, &a, "x").any());
        let mut b = a.clone();
        b[500] ^= 0x100;
        let e = compare_takes(&a, &b, "x");
        assert_eq!((e.reference, e.bits), (1, 0x100));
        assert!(compare_takes(&a, &a[1..], "x").any());
        // Untagging is its own inverse.
        let mut t = a.clone();
        untag(&mut t, 0xDEAD_BEEF, 10..20);
        assert_ne!(t, a);
        untag(&mut t, 0xDEAD_BEEF, 10..20);
        assert_eq!(t, a);
    }

    #[test]
    fn an_empty_or_flat_picture_is_refused() {
        assert!(plausible(&[]).is_err());
        assert!(plausible(&vec![0u32; 100_000]).is_err());
        let mut few = vec![0u32; 100_000];
        for (i, w) in few.iter_mut().enumerate().take(50) {
            *w = i as u32;
        }
        assert!(plausible(&few).is_err());
        let rich: Vec<u32> = (0..100_000).map(hash32).collect();
        assert!(plausible(&rich).is_ok());
        assert!(plausible(&[1, 2, 3, 4]).is_ok());
    }

    #[test]
    fn push_constants_have_their_sizes() {
        assert_eq!(ScenePush::default().words().len() as u32 * 4, ScenePush::SIZE);
        assert_eq!(RayPush::default().words().len() as u32 * 4, RayPush::SIZE);
        assert_eq!(ComparePush::default().words().len() as u32 * 4, ComparePush::SIZE);
    }
}
