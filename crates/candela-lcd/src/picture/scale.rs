//! Scaling pictures with area averaging, a few rows at a time.

use crate::frame::weights;
use std::collections::VecDeque;

/// Reads pixel `x` of a row with `channels` bytes a pixel (grey, grey and alpha,
/// RGB or RGBA) as premultiplied RGBA floats.
fn premultiplied(row: &[u8], channels: usize, x: usize) -> [f32; 4] {
    let p = &row[x * channels..x * channels + channels];
    let (r, g, b, a) = match channels {
        1 => (p[0], p[0], p[0], 255),
        2 => (p[0], p[0], p[0], p[1]),
        3 => (p[0], p[1], p[2], 255),
        _ => (p[0], p[1], p[2], p[3]),
    };
    let a = f32::from(a) / 255.0;
    [f32::from(r) * a, f32::from(g) * a, f32::from(b) * a, a]
}

/// Scales `sw`×`sh` pixels of `channels` bytes each to `dw`×`dh` RGBA with
/// straight alpha. Colours are weighted by their alpha, so clear pixels don't
/// darken the edges. Rows are scaled across as they are needed, so the memory
/// used is a few rows, not a copy of the picture.
pub(crate) fn resize(src: &[u8], channels: usize, sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let (dwu, swu) = (dw as usize, sw as usize);
    let xs = weights(0.0, f64::from(sw), sw, dw);
    let ys = weights(0.0, f64::from(sh), sh, dh);
    let across = |y: usize| -> Vec<f32> {
        let row = &src[y * swu * channels..(y + 1) * swu * channels];
        let mut out = vec![0f32; dwu * 4];
        for (x, taps) in xs.iter().enumerate() {
            let mut acc = [0f32; 4];
            for &(sx, w) in taps {
                for (a, v) in acc.iter_mut().zip(premultiplied(row, channels, sx)) {
                    *a += v * w;
                }
            }
            out[x * 4..x * 4 + 4].copy_from_slice(&acc);
        }
        out
    };
    let mut rows: VecDeque<(usize, Vec<f32>)> = VecDeque::new();
    let mut out = vec![0u8; dwu * dh as usize * 4];
    let mut acc = vec![0f32; dwu * 4];
    for (y, taps) in ys.iter().enumerate() {
        // Taps run upwards and never go back, so older rows can go.
        let first = taps.first().map_or(0, |t| t.0);
        while rows.front().is_some_and(|r| r.0 < first) {
            rows.pop_front();
        }
        for &(sy, _) in taps {
            if !rows.iter().any(|r| r.0 == sy) {
                rows.push_back((sy, across(sy)));
            }
        }
        acc.fill(0.0);
        for &(sy, w) in taps {
            if let Some((_, row)) = rows.iter().find(|r| r.0 == sy) {
                for (a, v) in acc.iter_mut().zip(row) {
                    *a += v * w;
                }
            }
        }
        let line = &mut out[y * dwu * 4..(y + 1) * dwu * 4];
        for (o, p) in line.chunks_exact_mut(4).zip(acc.chunks_exact(4)) {
            let a = p[3].clamp(0.0, 1.0);
            if a <= 0.5 / 255.0 {
                continue; // Clear: stays 0, 0, 0, 0.
            }
            for (c, v) in o.iter_mut().zip(&p[..3]) {
                *c = (v / a).round().clamp(0.0, 255.0) as u8;
            }
            o[3] = (a * 255.0).round() as u8;
        }
    }
    out
}

/// Expands pixels of `channels` bytes each to RGBA without scaling.
pub(crate) fn to_rgba(src: &[u8], channels: usize) -> Vec<u8> {
    match channels {
        4 => src.to_vec(),
        3 => src.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        2 => src.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => src.iter().flat_map(|&v| [v, v, v, 255]).collect(),
    }
}
