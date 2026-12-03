use crate::{ArtworkFilter, TbiWan};
use image::{RgbaImage, imageops::FilterType};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;

const CACHE_LIMIT: usize = 192;

struct Icon {
    original: Image,
    size: (u32, u32),
    filtered: Image,
}

pub fn install(ui: &TbiWan) {
    let cache = RefCell::new(Vec::<Icon>::new());
    ui.global::<ArtworkFilter>().on_fit(move |original, width, height| {
        let Some(size) = fit_size(&original, width, height) else { return original };
        let mut cache = cache.borrow_mut();
        if let Some(icon) = cache.iter().find(|icon| icon.size == size && icon.original == original) {
            return icon.filtered.clone();
        }
        let Some(filtered) = filtered(&original, size) else { return original };
        if cache.len() >= CACHE_LIMIT { cache.clear(); }
        cache.push(Icon { original, size, filtered: filtered.clone() });
        filtered
    });
}

fn fit_size(original: &Image, width: i32, height: i32) -> Option<(u32, u32)> {
    let source = original.size();
    // The vector glyphs in the palette are authored on 24 px or 32 px grids.
    // Leave their rasterization to Slint at the output resolution.
    if source.width.max(source.height) <= 32 || source.width.min(source.height) == 0
        || !(1..=2048).contains(&width) || !(1..=2048).contains(&height)
    {
        return None;
    }
    let scale = (width as f64 / f64::from(source.width)).min(height as f64 / f64::from(source.height));
    let size = ((f64::from(source.width) * scale).round().max(1.0) as u32,
                (f64::from(source.height) * scale).round().max(1.0) as u32);
    (size != (source.width, source.height)).then_some(size)
}

fn filtered(original: &Image, (width, height): (u32, u32)) -> Option<Image> {
    let pixels = original.to_rgba8_premultiplied()?;
    let raster = RgbaImage::from_raw(pixels.width(), pixels.height(), pixels.as_bytes().to_vec())?;
    // Slint's software renderer samples PNGs with nearest-neighbor filtering.
    // Resample before compositing and keep translucent edges premultiplied.
    let mut resampled = image::imageops::resize(&raster, width, height, FilterType::Lanczos3);
    for pixel in resampled.pixels_mut() {
        let alpha = pixel[3];
        for channel in &mut pixel.0[..3] { *channel = (*channel).min(alpha); }
    }
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(resampled.as_raw(), width, height);
    Some(Image::from_rgba8_premultiplied(buffer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_keeps_its_proportions_and_transparent_edges_at_multiple_densities() {
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(120, 60);
        for y in 10..50 {
            for x in 20..100 { pixels.make_mut_slice()[y * 120 + x] = Rgba8Pixel::new(0, 100, 220, 255); }
        }
        let original = Image::from_rgba8(pixels);
        for (box_size, expected) in [(25, (25, 13)), (50, (50, 25))] {
            let size = fit_size(&original, box_size, box_size).unwrap();
            assert_eq!(size, expected);
            let result = filtered(&original, size).unwrap().to_rgba8_premultiplied().unwrap();
            assert_eq!((result.width(), result.height()), expected);
            assert_eq!(result.as_slice()[0].a, 0);
            let center = result.as_slice()[(size.1 / 2 * size.0 + size.0 / 2) as usize];
            assert_eq!(center, Rgba8Pixel::new(0, 100, 220, 255));
            assert!(result.as_slice().iter().any(|pixel| (1..=254).contains(&pixel.a)));
        }
    }
}
