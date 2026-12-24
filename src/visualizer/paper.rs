/* Source : MandaLens 0.17.15 (Visualisator).
MIT License

Copyright (c) 2026 Visualisator contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
*/
use super::luma;
use image::RgbaImage;
use rayon::prelude::*;

pub fn classic(image: &mut RgbaImage) {
    correct(image, 1.0, true);
}

fn correct(image: &mut RgbaImage, whitening: f32, classic: bool) {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return;
    }
    let tile = (width.min(height) / 12).clamp(24, 104);
    let columns = width.div_ceil(tile);
    let rows = height.div_ceil(tile);
    let mut paper = Vec::with_capacity((columns * rows) as usize);
    for row in 0..rows {
        for column in 0..columns {
            let left = column * tile;
            let top = row * tile;
            let right = (left + tile).min(width);
            let bottom = (top + tile).min(height);
            let samples = || {
                (top..bottom)
                    .step_by(2)
                    .flat_map(|y| (left..right).step_by(2).map(move |x| (x, y)))
            };
            let mut hist = [0u32; 256];
            let mut count = 0u32;
            for (x, y) in samples() {
                hist[usize::from(luma(&image.get_pixel(x, y).0))] += 1;
                count += 1;
            }
            let mut seen = 0;
            let percentile = hist
                .iter()
                .position(|n| {
                    seen += n;
                    seen >= (count * 4).div_ceil(5)
                })
                .unwrap_or(255) as u8;
            let mut sum = [0.0; 3];
            let mut selected = 0;
            for (x, y) in samples() {
                let pixel = image.get_pixel(x, y);
                if luma(&pixel.0).abs_diff(percentile) <= 5 {
                    for (total, value) in sum.iter_mut().zip(pixel.0) {
                        *total += f32::from(value);
                    }
                    selected += 1;
                }
            }
            paper.push(sum.map(|value| value / selected.max(1) as f32));
        }
    }

    let target = if whitening < 1.0 {
        let mut levels = paper
            .iter()
            .map(|p| 0.212 * p[0] + 0.715 * p[1] + 0.073 * p[2])
            .collect::<Vec<_>>();
        let index = levels.len() * 4 / 5;
        *levels.select_nth_unstable_by(index, f32::total_cmp).1
    } else {
        247.0
    };
    let centres = |coord: usize, count: u32, size: u32| {
        let centre = |i: u32| (i * tile) as f32 + ((size - i * tile).min(tile) - 1) as f32 * 0.5;
        let a = ((coord as f32 / tile as f32 - 0.5).floor().max(0.0) as u32).min(count - 1);
        let b = (a + 1).min(count - 1);
        let blend = ((coord as f32 - centre(a)) / (centre(b) - centre(a)).max(1.0)).clamp(0.0, 1.0);
        (a, b, blend)
    };
    let get = |x: u32, y: u32| paper[(y * columns + x) as usize];
    image
        .par_chunks_exact_mut(width as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let (y0, y1, ty) = centres(y, rows, height);
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x0, x1, tx) = centres(x, columns, width);
                let (a, b, c, d) = (get(x0, y0), get(x1, y0), get(x0, y1), get(x1, y1));
                let local: [f32; 3] = std::array::from_fn(|i| {
                    let upper = a[i] + (b[i] - a[i]) * tx;
                    let lower = c[i] + (d[i] - c[i]) * tx;
                    upper + (lower - upper) * ty
                });
                let background = 0.212 * local[0] + 0.715 * local[1] + 0.073 * local[2];
                let raw = 0.212 * f32::from(pixel[0])
                    + 0.715 * f32::from(pixel[1])
                    + 0.073 * f32::from(pixel[2]);
                let gain = if whitening < 1.0 {
                    let span = local.iter().copied().fold(0., f32::max)
                        - local.iter().copied().fold(255., f32::min);
                    let neutral = ((62. - span) / 36.).clamp(0., 1.);
                    1. + ((target / background.max(64.) - 1.).clamp(-0.12, 0.80)) * neutral
                } else {
                    1.0
                };
                if whitening == 0.0 {
                    for c in &mut pixel[..3] {
                        *c = (f32::from(*c) * gain).round() as u8;
                    }
                    continue;
                }
                let deficit = background - raw;
                let ink = deficit.max(0.0);
                let white = if classic { 255.0 } else { 247.0 };
                let darkness = if classic {
                    (deficit - 2.5).max(0.0) * (255.0 / background.max(90.0)) * 1.18
                } else {
                    ink * (target / background.max(100.0)).min(2.10)
                        * (1.02 + 0.15 * (ink / 10.0).clamp(0.0, 1.0))
                };
                let highlight = if classic {
                    0.0
                } else {
                    (-deficit).max(0.0) * 0.42
                };
                let weight = ((background - 55.0) / 35.0).clamp(0.0, 1.0);
                for (i, channel) in pixel[..3].iter_mut().enumerate() {
                    // Remove the paper's colour cast while preserving the ink's own colour.
                    let difference = local[i] - f32::from(*channel) - deficit;
                    let chroma = if difference.abs() > 3.0 {
                        difference * 1.12
                    } else {
                        0.0
                    };
                    let corrected = (white + highlight - darkness - chroma).clamp(0.0, 255.0);
                    let base = (f32::from(*channel) * gain).min(255.0);
                    let weight = weight * whitening;
                    *channel = (base * (1.0 - weight) + corrected * weight).round() as u8;
                }
            }
        });
}

/// Increase the contrast of an existing fine rule only if the same coloured
/// stroke continues on both sides and the surrounding paper is brighter.
pub fn grid(image: &mut RgbaImage, amount: u8) {
    let (w, h) = image.dimensions();
    if amount == 0 || w < 7 || h < 7 {
        return;
    }
    let source = image.clone();
    let strength = f32::from(amount.min(100)) / 100.;
    image
        .par_chunks_exact_mut(w as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as u32;
            if y < 3 || y >= h - 3 {
                return;
            }
            for x in 3..w - 3 {
                let p = source[(x, y)];
                let value = luma(&p.0);
                if !(132..245).contains(&value) || p[2].abs_diff(p[0]) < 6 {
                    continue;
                }
                let coherent = |along: [(u32, u32); 2], across: [(u32, u32); 2]| {
                    along.iter().all(|&q| {
                        p.0[..3]
                            .iter()
                            .zip(source[q].0)
                            .all(|(a, b)| a.abs_diff(b) < 9)
                    }) && across
                        .iter()
                        .all(|&q| luma(&source[q].0) > value.saturating_add(7))
                };
                if coherent([(x - 3, y), (x + 3, y)], [(x, y - 2), (x, y + 2)])
                    || coherent([(x, y - 3), (x, y + 3)], [(x - 2, y), (x + 2, y)])
                {
                    let darken = (f32::from(255 - value) * 0.25 * strength).min(10.).round() as u8;
                    for c in &mut row[x as usize * 4..x as usize * 4 + 3] {
                        *c = c.saturating_sub(darken);
                    }
                }
            }
        });
}

