use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{Rgba, RgbaImage};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
struct Word { text: String, x: f32, y: f32, w: f32, h: f32 }

#[derive(Deserialize)]
struct Line { text: String, words: Vec<Word> }

pub struct Text {
    pub line: usize,
    pub text: String,
    pub bounds: [f32; 4],
    pub color: [u8; 3],
}

pub struct ResultImage { pub cleaned: Arc<str>, pub text: Vec<Text> }

pub fn recognize(encoded: &str) -> Result<ResultImage, String> {
    let bytes = STANDARD.decode(encoded).map_err(|error| error.to_string())?;
    let image = crate::render::decode_image(&bytes).map_err(|error| error.to_string())?;
    let (width, height) = (image.width(), image.height());
    if u64::from(width) * u64::from(height) > 24_000_000 {
        return Err("L’image est trop grande pour l’OCR local.".into());
    }
    let pixels = image.pixels().iter().flat_map(|pixel| {
        let c = pixel.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect();
    drop(image);
    let original = RgbaImage::from_raw(width, height, pixels).ok_or("Dimensions de l’image illisibles.")?;
    let scale = (2450.0 / width.max(height) as f32).min(1.0);
    let sample = if scale < 1.0 {
        image::imageops::resize(&original, (width as f32 * scale).round().max(1.0) as u32,
            (height as f32 * scale).round().max(1.0) as u32, image::imageops::FilterType::Triangle)
    } else { original.clone() };
    let lines = detect(&sample)?;
    compose(original, sample.width(), sample.height(), lines)
}

#[cfg(windows)]
fn detect(image: &RgbaImage) -> Result<Vec<Line>, String> {
    use std::{os::windows::process::CommandExt, process::Command, time::{Duration, Instant}};
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let input = directory.path().join("ocr.png");
    let output = directory.path().join("resultat.json");
    // Composite transparent pixels over white for detection. The reconstructed asset keeps its alpha channel.
    let mut readable = image.clone();
    for pixel in readable.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for i in 0..3 {
            pixel[i] = ((u16::from(pixel[i]) * alpha + 255 * (255 - alpha)) / 255) as u8;
        }
        pixel[3] = 255;
    }
    readable.save(&input).map_err(|error| error.to_string())?;
    let root = std::env::var_os("SystemRoot").ok_or("Dossier Windows introuvable.")?;
    let shell = std::path::PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let log = std::fs::File::create(directory.path().join("ocr.log")).map_err(|error| error.to_string())?;
    let mut process = Command::new(shell).creation_flags(0x0800_0000)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", include_str!("ocr.ps1")])
        .env("TBIWAN_OCR_INPUT", input).env("TBIWAN_OCR_OUTPUT", &output).stderr(log).spawn()
        .map_err(|error| format!("OCR Windows indisponible. {error}"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = process.try_wait().map_err(|error| error.to_string())? {
            if status.success() { break; }
            return Err("OCR Windows indisponible. Vérifiez la langue de reconnaissance installée.".into());
        }
        if start.elapsed() >= Duration::from_secs(30) {
            let _ = process.kill();
            let _ = process.wait();
            return Err("La reconnaissance OCR a dépassé 30 secondes.".into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    let bytes = crate::files::read_limit(&output, 2 * 1024 * 1024)?;
    serde_json::from_slice(&bytes).map_err(|error| format!("Résultat OCR illisible. {error}"))
}

#[cfg(not(windows))]
fn detect(_: &RgbaImage) -> Result<Vec<Line>, String> {
    Err("L’OCR local de cette version utilise la reconnaissance de texte de Windows.".into())
}

fn compose(original: RgbaImage, sample_w: u32, sample_h: u32, lines: Vec<Line>) -> Result<ResultImage, String> {
    let width = original.width();
    let height = original.height();
    let mut cleaned = original.clone();
    let mut text = Vec::new();
    for (line_number, line) in lines.into_iter().take(500).enumerate() {
        if line.text.trim().is_empty() { continue; }

        for word in line.words.into_iter().take(1000) {
            let x = width as f32 / sample_w as f32;
            let y = height as f32 / sample_h as f32;
            let left = (word.x * x).floor().clamp(0.0, width as f32) as u32;
            let top = (word.y * y).floor().clamp(0.0, height as f32) as u32;
            let right = ((word.x + word.w) * x).ceil().clamp(0.0, width as f32) as u32;
            let bottom = ((word.y + word.h) * y).ceil().clamp(0.0, height as f32) as u32;
            if right <= left || bottom <= top || word.text.trim().is_empty() { continue; }
            let bounds = [left, top, right, bottom];
            let color = estimate_ink(&original, bounds);
            restore_background(&original, &mut cleaned, bounds);
            text.push(Text { line: line_number, text: word.text, color, bounds: [
                left as f32 / width as f32, top as f32 / height as f32,
                right as f32 / width as f32, bottom as f32 / height as f32,
            ] });
        }
    }
    if text.is_empty() { return Err("Aucun texte reconnu dans cette image.".into()); }
    let mut png = std::io::Cursor::new(Vec::new());
    cleaned.write_to(&mut png, image::ImageFormat::Png).map_err(|error| error.to_string())?;
    Ok(ResultImage { cleaned: STANDARD.encode(png.into_inner()).into(), text })
}

fn estimate_ink(image: &RgbaImage, [left, top, right, bottom]: [u32; 4]) -> [u8; 3] {
    let background = image.get_pixel(left.saturating_sub(2), top.saturating_sub(2));
    let mut best = ([35,40,37], 0);
    for y in (top..bottom).step_by(2) {
        for x in (left..right).step_by(2) {
            let p = image.get_pixel(x,y);
            let contrast: u16 = (0..3).map(|i| u16::from(p[i].abs_diff(background[i]))).sum();
            if p[3] > 170 && contrast > best.1 { best = ([p[0],p[1],p[2]], contrast); }
        }
    }
    best.0
}

fn restore_background(original: &RgbaImage, cleaned: &mut RgbaImage, [left, top, right, bottom]: [u32; 4]) {
    let (w,h) = original.dimensions();
    let margin = ((bottom - top) / 11).clamp(1, 4);
    let x0 = left.saturating_sub(margin);
    let y0 = top.saturating_sub(margin);
    let x1 = right.saturating_add(margin).min(w);
    let y1 = bottom.saturating_add(margin).min(h);
    let mut edges = Vec::new();
    let mut sample = |x,y| edges.push(*original.get_pixel(x,y));
    if y0 > 0 { for x in x0..x1 { sample(x,y0 - 1); } }
    if y1 < h { for x in x0..x1 { sample(x,y1); } }
    if x0 > 0 { for y in y0..y1 { sample(x0 - 1,y); } }
    if x1 < w { for y in y0..y1 { sample(x1,y); } }
    if edges.is_empty() { return; }
    let fill = Rgba(std::array::from_fn(|channel| {
        let mut histogram = [0usize; 256];
        for pixel in &edges { histogram[pixel[channel] as usize] += 1; }
        let mut seen = 0;
        histogram.iter().position(|&n| { seen += n; seen > edges.len() / 2 }).unwrap_or(255) as u8
    }));
    for y in y0..y1 {
        for x in x0..x1 {
            let source = original.get_pixel(x,y);
            let ink_distance: u16 = (0..3).map(|i| u16::from(source[i].abs_diff(fill[i]))).sum();
            if ink_distance > 24 && source[3] >= fill[3].saturating_sub(12) {
                cleaned.put_pixel(x, y, fill);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "utilise une image locale et le moteur OCR Windows"]
    fn inspect_exercise_layout() {
        use crate::document::{Item, Point};
        let source = std::fs::read(std::env::var_os("TBIWAN_OCR_EXERCISE").unwrap()).unwrap();
        let image = crate::render::decode_image(&source).unwrap();
        let w = image.width();
        let h = image.height();
        let result = recognize(&STANDARD.encode(source)).unwrap();
        assert!(result.text.iter().any(|word| word.text == "28" && word.color[1] > word.color[0]));
        assert!(result.text.iter().any(|word| word.text.eq_ignore_ascii_case("proportion") && word.color.iter().all(|&x| x < 90)));
        let renderer = crate::render::Renderer::new();
        let end = Point { x: w as f32, y: h as f32 };
        let mut items = vec![Item::Raster { start: Point::default(), end, image: result.cleaned, placement: None }];
        let count = result.text.len();
        let block = crate::ocr_text_block(&renderer, result.text, end.x, end.y).unwrap();
        assert!(matches!(&block, Item::Text { text, style: Some(style), .. }
            if text.contains("Quelle est la proportion") && text.lines().count() > 5
            && style.native_layout.as_ref().is_some_and(|layout| layout.runs.len() == count)
            && !style.spans.is_empty()));
        items.push(block);
        let view = crate::render::View::new(Point::default(), end, 1.0, (w,h));
        renderer.layer(&items, view).save_png(std::env::var_os("TBIWAN_OCR_EXERCISE_OUTPUT").map(std::path::PathBuf::from).unwrap()).unwrap();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "utilise les langues OCR installées sous Windows"]
    fn windows_ocr_replaces_pixels_and_returns_editable_lines() {
        use crate::document::{Item, Point, WIDTH};
        let renderer = crate::render::Renderer::new();
        let mut page = crate::document::Page::new(crate::document::Background::White);
        page.items_mut().push(Item::Text { position: Point { x: 100.0, y: 120.0 }, text: "Bonjour le tableau".into(),
            color: [10,10,10], size: 60.0, style: None });
        let source = renderer.composite(&page, WIDTH).encode_png().unwrap();
        let result = recognize(&STANDARD.encode(source)).unwrap();
        assert!(result.text.iter().any(|line| line.text.to_lowercase().contains("bonjour")));
        let result = STANDARD.decode(result.cleaned.as_bytes()).unwrap();
        let picture = crate::render::decode_image(&result).unwrap();
        let leftover = picture.pixels().iter().filter(|pixel| pixel.red() < 200).count();
        assert!(leftover < 30, "{leftover} pixels d’encre restants");
    }
}
