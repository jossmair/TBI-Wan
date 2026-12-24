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
use image::{imageops, Rgba, RgbaImage};
use rayon::prelude::*;

pub type Corners = [[f32; 2]; 4];
pub const FRAME: Corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

pub fn valid(points: Corners) -> bool {
    points.iter().flatten().all(|v| (0.0..=1.0).contains(v))
        && (0..4).all(|i| {
            let [ax, ay] = points[i];
            let [bx, by] = points[(i + 1) % 4];
            let [cx, cy] = points[(i + 2) % 4];
            (bx - ax) * (cy - by) - (by - ay) * (cx - bx) > 0.015
        })
}

pub fn detect(image: &RgbaImage) -> Option<Corners> {
    detect_with_contrast(&imageops::thumbnail(image, 160, 120), 25)
}

pub fn suggest(image: &RgbaImage) -> Option<Corners> {
    let small = imageops::thumbnail(image, 160, 120);
    detect_with_contrast(&small, 25).or_else(|| detect_with_contrast(&small, 12))
}

fn detect_with_contrast(small: &RgbaImage, contrast: u8) -> Option<Corners> {
    let (w, h) = small.dimensions();
    if w < 24 || h < 24 {
        return None;
    }
    let luminance = |x, y| super::luma(&small[(x, y)].0);
    let mut border = (0..w)
        .flat_map(|x| [luminance(x, 0), luminance(x, h - 1)])
        .chain((1..h - 1).flat_map(|y| [luminance(0, y), luminance(w - 1, y)]))
        .collect::<Vec<_>>();
    let middle = border.len() / 2;
    let background = *border.select_nth_unstable(middle).1;
    let mut candidates = vec![false; (w * h) as usize];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let [r, g, b, _] = small[(x, y)].0;
            candidates[(y * w + x) as usize] = luminance(x, y)
                >= background.saturating_add(contrast).max(105)
                && r.max(g).max(b) - r.min(g).min(b) < 48;
        }
    }
    let mut queue = Vec::new();
    let mut best = None;
    let mut best_count = 0;
    for start in 0..candidates.len() {
        if !candidates[start] {
            continue;
        }
        candidates[start] = false;
        queue.clear();
        queue.push(start);
        let mut head = 0;
        let mut extrema = [f32::INFINITY; 4];
        let mut corners = FRAME;
        let mut border_hits = 0;
        while let Some(&index) = queue.get(head) {
            head += 1;
            let (x, y) = (index as u32 % w, index as u32 / w);
            border_hits += usize::from(x == 1 || y == 1 || x == w - 2 || y == h - 2);
            let (u, v) = (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
            for (i, score) in [u + v, v - u, -u - v, u - v].into_iter().enumerate() {
                if score < extrema[i] {
                    extrema[i] = score;
                    corners[i] = [u, v];
                }
            }
            for next in [index - 1, index + 1, index - w as usize, index + w as usize] {
                if candidates[next] {
                    candidates[next] = false;
                    queue.push(next);
                }
            }
        }
        let count = queue.len();
        if count <= best_count || border_hits > (w.min(h) / 10) as usize || !valid(corners) {
            continue;
        }
        let [a, b, c, d] = corners;
        let area = ((b[0] - d[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - d[1])).abs() * 0.5;
        let fill = count as f32 / (w * h) as f32 / area;
        if (0.14..=0.91).contains(&area) && (0.74..=1.14).contains(&fill) {
            best = Some(corners);
            best_count = count;
        }
    }
    best
}

#[derive(Default)]
pub struct Detector {
    checked: Option<std::time::Instant>,
    candidate: Option<Corners>,
    confirmed: Option<Corners>,
}

impl Detector {
    pub fn update(&mut self, image: &RgbaImage, stamp: std::time::Instant) -> Option<Corners> {
        if self
            .checked
            .is_none_or(|t| stamp.saturating_duration_since(t).as_millis() >= 170)
        {
            self.checked = Some(stamp);
            let measured = detect(image);
            let close = |a: Corners, b: Corners| {
                a.iter()
                    .flatten()
                    .zip(b.iter().flatten())
                    .all(|(a, b)| (a - b).abs() <= 0.023)
            };
            self.confirmed = match (self.confirmed, self.candidate, measured) {
                (Some(stable), _, Some(new)) if close(stable, new) => Some(stable),
                (_, Some(previous), Some(new)) if close(previous, new) => Some(new),
                _ => None,
            };
            self.candidate = measured;
        }
        self.confirmed
    }
}

pub fn rectify(source: &RgbaImage, corners: Corners) -> Option<RgbaImage> {
    if source.width() < 2 || source.height() < 2 || !valid(corners) {
        return None;
    }
    if corners == FRAME {
        return Some(source.clone());
    }
    let [a, b, c, d] = corners;
    let (dx1, dx2, dx3) = (b[0] - c[0], d[0] - c[0], a[0] - b[0] + c[0] - d[0]);
    let (dy1, dy2, dy3) = (b[1] - c[1], d[1] - c[1], a[1] - b[1] + c[1] - d[1]);
    let determinant = dx1 * dy2 - dx2 * dy1;
    if determinant.abs() < 0.00001 {
        return None;
    }
    let g = (dx3 * dy2 - dx2 * dy3) / determinant;
    let h = (dx1 * dy3 - dx3 * dy1) / determinant;
    let distance = |p: [f32; 2], q: [f32; 2]| {
        ((p[0] - q[0]) * source.width() as f32).hypot((p[1] - q[1]) * source.height() as f32)
    };
    let width = distance(a, b)
        .max(distance(d, c))
        .round()
        .clamp(2.0, source.width() as f32) as u32;
    let height = distance(a, d)
        .max(distance(b, c))
        .round()
        .clamp(2.0, source.height() as f32) as u32;
    let mut result = RgbaImage::new(width, height);
    result
        .par_chunks_exact_mut(4)
        .enumerate()
        .for_each(|(i, pixel)| {
            let u = (i % width as usize) as f32 / (width - 1) as f32;
            let v = (i / width as usize) as f32 / (height - 1) as f32;
            let div = g * u + h * v + 1.0;
            let project = |channel: usize| {
                (a[channel]
                    + (b[channel] * (1.0 + g) - a[channel]) * u
                    + (d[channel] * (1.0 + h) - a[channel]) * v)
                    / div
            };
            let x = project(0).clamp(0.0, 1.0) * (source.width() - 1) as f32;
            let y = project(1).clamp(0.0, 1.0) * (source.height() - 1) as f32;
            let (x0, y0) = (x as u32, y as u32);
            let (x1, y1) = (
                (x0 + 1).min(source.width() - 1),
                (y0 + 1).min(source.height() - 1),
            );
            let p: Rgba<u8> = Rgba(std::array::from_fn(|channel| {
                let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
                let a = mix(
                    f32::from(source[(x0, y0)][channel]),
                    f32::from(source[(x1, y0)][channel]),
                    x.fract(),
                );
                let b = mix(
                    f32::from(source[(x0, y1)][channel]),
                    f32::from(source[(x1, y1)][channel]),
                    x.fract(),
                );
                mix(a, b, y.fract()).round() as u8
            }));
            pixel.copy_from_slice(&p.0);
        });
    Some(result)
}

