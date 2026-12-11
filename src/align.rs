//! Face alignment onto the 112x112 five-landmark template, like
//! `facecore.align_crop` et `cv::FaceRecognizerSF::alignCrop`.

use image::{Rgb, RgbImage};

pub const SIZE: u32 = 112;

/// Left eye in the image, right eye, nose, left and right corners of the mouth.
pub const TEMPLATE: [[f64; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

/// Similarity (scale, rotation, translation) that maps `src` onto `dst` in
/// the least-squares sense. In 2D, Umeyama's solution has this closed form:
/// [u, v] = [[a, -b], [b, a]] · [x, y] + t.
pub fn similarity(src: &[[f32; 2]; 5], dst: &[[f64; 2]; 5]) -> [f64; 6] {
    let n = src.len() as f64;
    let (mut sx, mut sy, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
    for (s, d) in src.iter().zip(dst) {
        sx += s[0] as f64;
        sy += s[1] as f64;
        dx += d[0];
        dy += d[1];
    }
    let (sx, sy, dx, dy) = (sx / n, sy / n, dx / n, dy / n);
    let (mut num_a, mut num_b, mut den) = (0.0, 0.0, 0.0);
    for (s, d) in src.iter().zip(dst) {
        let (x, y) = (s[0] as f64 - sx, s[1] as f64 - sy);
        let (u, v) = (d[0] - dx, d[1] - dy);
        num_a += x * u + y * v;
        num_b += x * v - y * u;
        den += x * x + y * y;
    }
    let (a, b) = (num_a / den, num_b / den);
    [a, -b, dx - (a * sx - b * sy), b, a, dy - (b * sx + a * sy)]
}

/// Crops the aligned 112x112 face, bilinear interpolation, black border.
pub fn align_crop(img: &RgbImage, landmarks: &[[f32; 2]; 5]) -> RgbImage {
    let m = similarity(landmarks, &TEMPLATE);
    // Inverse of [[a, -b, tx], [b, a, ty]].
    let (a, b, tx, ty) = (m[0], m[3], m[2], m[5]);
    let det = a * a + b * b;
    let (ia, ib) = (a / det, b / det);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let raw = img.as_raw();
    let px = |x: i64, y: i64, c: usize| -> f64 {
        if x < 0 || y < 0 || x >= w || y >= h {
            0.0
        } else {
            raw[((y * w + x) * 3) as usize + c] as f64
        }
    };

    let mut out = RgbImage::new(SIZE, SIZE);
    for v in 0..SIZE {
        for u in 0..SIZE {
            let (du, dv) = (u as f64 - tx, v as f64 - ty);
            let x = ia * du + ib * dv;
            let y = -ib * du + ia * dv;
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy) = (x - x0, y - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let mut rgb = [0u8; 3];
            for (c, val) in rgb.iter_mut().enumerate() {
                let top = px(x0, y0, c) * (1.0 - fx) + px(x0 + 1, y0, c) * fx;
                let bottom = px(x0, y0 + 1, c) * (1.0 - fx) + px(x0 + 1, y0 + 1, c) * fx;
                *val = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(u, v, Rgb(rgb));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similarity_maps_template_onto_itself() {
        let src = TEMPLATE.map(|p| [p[0] as f32, p[1] as f32]);
        let m = similarity(&src, &TEMPLATE);
        for (got, want) in m.iter().zip([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]) {
            assert!((got - want).abs() < 1e-5, "{m:?}");
        }
    }

    #[test]
    fn similarity_recovers_scale_rotation_translation() {
        let (s, t): (f64, f64) = (2.0, 0.3);
        let (a, b) = (s * t.cos(), s * t.sin());
        let src = TEMPLATE.map(|p| [(a * p[0] - b * p[1] + 10.0) as f32, (b * p[0] + a * p[1] - 5.0) as f32]);
        let m = similarity(&src, &TEMPLATE);
        // Must be the inverse: scale 1/2.
        assert!(((m[0] * m[0] + m[3] * m[3]).sqrt() - 0.5).abs() < 1e-5);
    }
}
