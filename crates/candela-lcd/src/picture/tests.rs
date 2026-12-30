use super::decode::{exif_orientation, orient};
use super::*;
use crate::Frame;
use std::borrow::Cow;

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

/// A `w`×`h` gradient, opaque.
fn gradient(w: u32, h: u32) -> Vec<u8> {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[(x * 255 / w.max(2)) as u8, (y * 255 / h.max(2)) as u8, 128, 255]);
        }
    }
    px
}

fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    c.repeat((w * h) as usize)
}

/// One frame of a test GIF: left, top, width, height, RGBA, delay in 1/100 s, disposal.
type GifFrame = (u16, u16, u16, u16, [u8; 4], u16, gif::DisposalMethod);

/// A GIF from frames of one colour each.
fn gif_file(w: u16, h: u16, frames: &[GifFrame]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = gif::Encoder::new(&mut out, w, h, &[]).unwrap();
        e.set_repeat(gif::Repeat::Infinite).unwrap();
        for &(left, top, fw, fh, c, delay, dispose) in frames {
            // One colour: index 0, clear when its alpha is 0.
            let clear = (c[3] == 0).then_some(0);
            let pixels = vec![0u8; usize::from(fw) * usize::from(fh)];
            let mut f = gif::Frame::from_palette_pixels(fw, fh, pixels, [c[0], c[1], c[2]], clear);
            (f.left, f.top, f.delay, f.dispose) = (left, top, delay, dispose);
            e.write_frame(&f).unwrap();
        }
    }
    out
}

fn px(p: &Picture, frame: usize, x: u32, y: u32) -> [u8; 4] {
    let rgba = p.frame_rgba(frame);
    let i = ((y * p.width() + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

fn near(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

#[test]
fn files_are_known_by_their_first_bytes() {
    assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some(Format::Png));
    assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
    assert_eq!(sniff(b"GIF89a.."), Some(Format::Gif));
    assert_eq!(sniff(b"GIF87a.."), Some(Format::Gif));
    assert_eq!(sniff(b"RIFF....WEBP"), None);
    assert_eq!(decode(b"<svg></svg>", &Limits::default()).unwrap_err(), PictureError::Unsupported);
    assert_eq!(Format::Jpeg.extension(), "jpg");
    assert_eq!(Format::Gif.mime(), "image/gif");
    assert_eq!(serde_json::to_value(Format::Png).unwrap(), "png");
}

#[test]
fn constructors_check_sizes() {
    assert!(Picture::still(2, 2, vec![0; 15]).is_none());
    assert!(Picture::still(0, 2, vec![]).is_none());
    assert!(Picture::animation(1, 1, vec![]).is_none());
    assert!(Picture::animation(1, 1, vec![(vec![0; 4], ms(10)), (vec![0; 3], ms(10))]).is_none());
    let f = Picture::from_frame(&Frame::solid(3, 2, [9, 8, 7]));
    assert_eq!((f.width(), f.height(), f.frame_count()), (3, 2, 1));
    assert_eq!(px(&f, 0, 2, 1), [9, 8, 7, 255]);
    assert!(!f.has_alpha() && !f.is_animated());
    assert_eq!(f.duration(), Duration::ZERO);
    assert_eq!(f.next_change(ms(5)), None);
}

#[test]
fn animations_play_at_their_own_timing_and_loop() {
    let frame = |v: u8| (solid(2, 2, [v, v, v, 255]), Duration::ZERO);
    let delays = [ms(100), ms(50), ms(200)];
    let frames = (0..3).map(|i| (frame(i as u8).0, delays[i])).collect();
    let a = Picture::animation(2, 2, frames).unwrap();
    assert!(a.is_animated());
    assert_eq!(a.duration(), ms(350));
    assert_eq!(a.delay(1), ms(50));
    let at = |t| a.frame_at(ms(t));
    assert_eq!([at(0), at(99), at(100), at(149), at(150), at(349)], [0, 0, 1, 1, 2, 2]);
    // Loops: 350 ms is the start again.
    assert_eq!([at(350), at(450), at(500), at(700 + 349)], [0, 1, 2, 2]);
    assert_eq!(a.next_change(ms(0)), Some(ms(100)));
    assert_eq!(a.next_change(ms(120)), Some(ms(150)));
    assert_eq!(a.next_change(ms(400)), Some(ms(450)));
    // Delays under 10 ms are raised to it.
    let fast = Picture::animation(1, 1, vec![(vec![0; 4], ms(0)), (vec![0; 4], ms(1))]).unwrap();
    assert_eq!(fast.duration(), ms(20));
}

#[test]
fn gif_delays_follow_browsers() {
    assert_eq!(gif_delay(0), ms(100));
    assert_eq!(gif_delay(1), ms(100));
    assert_eq!(gif_delay(2), ms(20));
    assert_eq!(gif_delay(7), ms(70));
}

#[test]
fn png_round_trip_keeps_clear_parts() {
    let mut rgba = gradient(8, 4);
    rgba[3] = 0; // The first pixel is clear.
    rgba[7] = 128; // The second half see-through.
    let p = Picture::still(8, 4, rgba.clone()).unwrap();
    assert!(p.has_alpha());
    let e = encode(&p, Format::Jpeg).unwrap();
    assert_eq!(e.format, Format::Png, "clear parts need a PNG");
    assert_eq!(sniff(&e.bytes), Some(Format::Png));
    let back = decode(&e.bytes, &Limits::default()).unwrap();
    assert_eq!((back.width(), back.height()), (8, 4));
    assert_eq!(back.frame_rgba(0), Cow::Borrowed(&rgba[..]));
    // Opaque pictures are written as RGB.
    let opaque = encode(&Picture::still(8, 4, gradient(8, 4)).unwrap(), Format::Png).unwrap();
    assert_eq!(opaque.bytes[25], 2, "colour type RGB");
}

#[test]
fn photos_stay_jpegs_and_big_ones_are_scaled_down() {
    let p = Picture::still(64, 32, gradient(64, 32)).unwrap();
    let e = encode(&p, Format::Jpeg).unwrap();
    assert_eq!(e.format, Format::Jpeg);
    let back = decode(&e.bytes, &Limits::default()).unwrap();
    assert_eq!((back.width(), back.height()), (64, 32));
    assert!(near(px(&back, 0, 32, 16), px(&p, 0, 32, 16), 6), "{:?}", px(&back, 0, 32, 16));
    // Kept at most `still_side` wide or tall, shape kept.
    let small = Limits {
        still_side: 16,
        ..Limits::default()
    };
    let back = decode(&e.bytes, &small).unwrap();
    assert_eq!((back.width(), back.height()), (16, 8));
    assert!(near(px(&back, 0, 8, 4), px(&p, 0, 32, 16), 12), "{:?}", px(&back, 0, 8, 4));
}

#[test]
fn limits_refuse_before_decoding() {
    let png = encode(&Picture::still(40, 20, gradient(40, 20)).unwrap(), Format::Png).unwrap().bytes;
    let tight = |l: Limits| decode(&png, &l).unwrap_err();
    let e = tight(Limits {
        max_bytes: 10,
        ..Limits::default()
    });
    assert!(matches!(&e, PictureError::TooLarge(w) if w.contains("at most")), "{e}");
    let e = tight(Limits {
        max_side: 30,
        ..Limits::default()
    });
    assert_eq!(e, PictureError::TooLarge("40×20 pixels, at most 30 on a side".into()));
    let e = tight(Limits {
        max_pixels: 500,
        ..Limits::default()
    });
    assert!(matches!(&e, PictureError::TooLarge(w) if w.starts_with("40×20 pixels")), "{e}");
    assert!(e.to_string().starts_with("the picture is too large"));
    // Damaged files are refused, never a panic.
    let e = decode(&png[..png.len() / 2], &Limits::default()).unwrap_err();
    assert!(matches!(e, PictureError::Invalid(_)), "{e}");
    let mut jpeg = encode(&Picture::still(16, 16, gradient(16, 16)).unwrap(), Format::Jpeg).unwrap().bytes;
    jpeg.truncate(40);
    assert!(matches!(decode(&jpeg, &Limits::default()), Err(PictureError::Invalid(_))));
    assert!(matches!(decode(b"GIF89a\x01", &Limits::default()), Err(PictureError::Invalid(_))));
}

#[test]
fn gif_frames_are_put_together_like_browsers_do() {
    use gif::DisposalMethod::{Background, Keep, Previous};
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let green = [0, 255, 0, 255];
    let file = gif_file(4, 4, &[
        (0, 0, 4, 4, red, 10, Keep),
        // A blue square over the red, then cleared again.
        (1, 1, 2, 2, blue, 0, Background),
        // A green dot; the canvas goes back to how it was before it.
        (0, 0, 1, 1, green, 5, Previous),
        (3, 3, 1, 1, blue, 20, Keep),
    ]);
    let p = decode(&file, &Limits::default()).unwrap();
    assert_eq!((p.width(), p.height(), p.frame_count()), (4, 4, 4));
    assert_eq!([p.delay(0), p.delay(1), p.delay(2), p.delay(3)], [ms(100), ms(100), ms(50), ms(200)]);
    assert_eq!((px(&p, 0, 0, 0), px(&p, 0, 1, 1)), (red, red));
    assert_eq!((px(&p, 1, 0, 0), px(&p, 1, 1, 1), px(&p, 1, 2, 2)), (red, blue, blue));
    // The square was cleared: clear, not red.
    assert_eq!((px(&p, 2, 0, 0), px(&p, 2, 1, 1)[3], px(&p, 2, 3, 3)), (green, 0, red));
    // The green dot was taken away again.
    assert_eq!((px(&p, 3, 0, 0), px(&p, 3, 3, 3), px(&p, 3, 1, 1)[3]), (red, blue, 0));
    assert!(p.has_alpha());
    assert!(p.memory() < 4 * 4 * 4 * 4, "frames are kept as a byte a pixel");
}

#[test]
fn gifs_round_trip_with_their_timing() {
    let frames = vec![
        (gradient(6, 4), ms(70)),
        (solid(6, 4, [0, 0, 0, 0]), ms(120)),
        (solid(6, 4, [10, 200, 30, 255]), ms(1000)),
    ];
    let a = Picture::animation(6, 4, frames).unwrap();
    let e = encode(&a, Format::Gif).unwrap();
    assert_eq!(e.format, Format::Gif);
    let back = decode(&e.bytes, &Limits::default()).unwrap();
    assert_eq!(back.frame_count(), 3);
    assert_eq!(back.duration(), ms(1190));
    assert_eq!(back.frame_rgba(0), a.frame_rgba(0), "24 colours fit a palette exactly");
    assert_eq!(px(&back, 1, 2, 2)[3], 0, "clear frames stay clear");
    assert_eq!(px(&back, 2, 2, 2), [10, 200, 30, 255], "the clear frame before doesn't show through");
    // One frame is a still picture.
    let one = gif_file(3, 3, &[(0, 0, 3, 3, [1, 2, 3, 255], 50, gif::DisposalMethod::Keep)]);
    let p = decode(&one, &Limits::default()).unwrap();
    assert!(!p.is_animated());
    assert_eq!(encode(&p, Format::Gif).unwrap().format, Format::Png);
}

#[test]
fn animations_are_scaled_to_their_budget() {
    let frames: Vec<_> = (0..4).map(|i| (0, 0, 64, 64, [i * 60, 0, 0, 255], 10, gif::DisposalMethod::Keep)).collect();
    let file = gif_file(64, 64, &frames);
    let limits = Limits {
        animation_pixels: 4 * 16 * 16,
        ..Limits::default()
    };
    let p = decode(&file, &limits).unwrap();
    assert_eq!((p.width(), p.height(), p.frame_count()), (16, 16, 4));
    assert!(p.memory() <= 4 * 16 * 16 + 4 * 4 * 256);
    let limits = Limits {
        animation_side: 32,
        ..Limits::default()
    };
    assert_eq!(decode(&file, &limits).unwrap().width(), 32);
    let limits = Limits {
        max_frames: 3,
        ..Limits::default()
    };
    assert_eq!(decode(&file, &limits).unwrap_err(), PictureError::TooLarge("more than 3 frames".into()));
    let limits = Limits {
        max_gif_pixels: 1000,
        ..Limits::default()
    };
    assert!(matches!(decode(&file, &limits), Err(PictureError::TooLarge(_))));
}

#[test]
fn many_colours_are_picked_down_to_a_palette() {
    // 32×32 distinct colours and a clear corner.
    let mut rgba = Vec::new();
    for i in 0..1024u32 {
        rgba.extend_from_slice(&[(i % 32 * 8) as u8, (i / 32 * 8) as u8, ((i * 7) % 256) as u8, 255]);
    }
    rgba[3] = 0;
    let (palette, indices) = quantize::index(&rgba);
    assert_eq!(palette.len(), 256);
    assert_eq!(palette[indices[0] as usize], [0, 0, 0, 0], "clear keeps its own entry");
    assert!(indices[1..].iter().all(|&i| palette[i as usize][3] == 255));
    let pick = palette[indices[500] as usize];
    let want = &rgba[2000..2004];
    assert!(pick.iter().zip(want).all(|(a, b)| a.abs_diff(*b) < 48), "{pick:?} for {want:?}");
    // Few colours: exact.
    let (palette, indices) = quantize::index(&solid(4, 4, [5, 6, 7, 255]));
    assert_eq!((palette, indices), (vec![[5, 6, 7, 255]], vec![0; 16]));
}

#[test]
fn scaling_averages_and_keeps_clear_edges_clean() {
    // Opaque red next to clear black: the mix is half see-through red, not dark red.
    let p = Picture::still(2, 1, vec![255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
    let s = p.resized(1, 1);
    let c = px(&s, 0, 0, 0);
    assert!(c[0] == 255 && c[3].abs_diff(128) <= 1, "{c:?}");
    let g = Picture::still(64, 64, gradient(64, 64)).unwrap();
    let f = g.fit_within(16, 100);
    assert_eq!((f.width(), f.height()), (16, 16));
    assert!(near(px(&f, 0, 8, 8), px(&g, 0, 33, 33), 10));
    assert_eq!(fit_size(100, 50, 40, 40), (40, 20));
    assert_eq!(fit_size(10, 5, 40, 40), (10, 5));
    assert_eq!(fit_size(1000, 1, 10, 10), (10, 1));
    let mut out = vec![0u8; 8];
    s.write_premultiplied(0, &mut out[..4]);
    assert!(out[0].abs_diff(128) <= 1 && out[3].abs_diff(128) <= 1, "{out:?}");
}

#[test]
fn photos_are_turned_the_way_the_camera_was_held() {
    // EXIF in both byte orders: one IFD entry, orientation 6.
    let le = [b"II*\0".as_slice(), &8u32.to_le_bytes(), &1u16.to_le_bytes(), &0x0112u16.to_le_bytes(),
        &3u16.to_le_bytes(), &1u32.to_le_bytes(), &6u16.to_le_bytes(), &[0, 0]].concat();
    let be = [b"MM\0*".as_slice(), &8u32.to_be_bytes(), &1u16.to_be_bytes(), &0x0112u16.to_be_bytes(),
        &3u16.to_be_bytes(), &1u32.to_be_bytes(), &8u16.to_be_bytes(), &[0, 0]].concat();
    assert_eq!(exif_orientation(&le), 6);
    assert_eq!(exif_orientation(&be), 8);
    assert_eq!(exif_orientation(b"junk"), 1);
    assert_eq!(exif_orientation(&le[..12]), 1);
    // A 2×1 picture, red then blue. Turned a quarter clockwise: red on top.
    let rb = vec![255, 0, 0, 255, 0, 0, 255, 255];
    let (o, w, h) = orient(rb.clone(), 2, 1, 6);
    assert_eq!((w, h, &o[..4]), (1, 2, &[255, 0, 0, 255][..]));
    let (o, w, h) = orient(rb.clone(), 2, 1, 8);
    assert_eq!((w, h, &o[..4]), (1, 2, &[0, 0, 255, 255][..]));
    let (o, ..) = orient(rb.clone(), 2, 1, 2);
    assert_eq!(&o[..4], &[0, 0, 255, 255]);
    assert_eq!(orient(rb.clone(), 2, 1, 1).0, rb);
}
