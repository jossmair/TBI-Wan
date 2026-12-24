use crate::document::{Background, Document, Page, Point, HEIGHT, WIDTH};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{fs, path::Path, process::Command};

pub fn open(source: &Path, title: String) -> Result<Document, String> {
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    let size = fs::metadata(source).map_err(|error| error.to_string())?.len();
    if size > 256 * 1024 * 1024 { return Err("Le PDF dépasse 256 Mio.".into()); }
    let original = fs::read(source).map_err(|error| error.to_string())?;
    if original.len() > 256 * 1024 * 1024 { return Err("Le PDF dépasse 256 Mio.".into()); }
    let pdf = lopdf::Document::load_mem(&original).map_err(|error| format!("Structure PDF illisible. {error}"))?;
    if pdf.is_encrypted() { return Err("Le PDF est protégé par mot de passe.".into()); }
    let page_numbers = pdf.get_pages();
    if !(1..=200).contains(&page_numbers.len()) { return Err("Le PDF doit contenir entre 1 et 200 pages.".into()); }

    let input = staging.path().join("original.pdf");
    fs::write(&input, &original).map_err(|error| error.to_string())?;
    let rendered = render(&input, staging.path(), None)?;
    let mut files = fs::read_dir(rendered).map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let position = name.to_str()?.split('.').next()?.strip_prefix("page-")?.parse::<usize>().ok()?;
            Some((position, entry.path()))
        }).collect::<Vec<_>>();
    files.sort_by_key(|(index, _)| *index);
    if files.len() != page_numbers.len() { return Err("Toutes les pages du PDF n’ont pas pu être rendues.".into()); }
    let mut total = 0;
    let mut pages = Vec::with_capacity(files.len());
    for (expected, (index, path)) in files.into_iter().enumerate() {
        if index != expected + 1 { return Err("Une page du PDF n’a pas pu être rendue.".into()); }
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        total += bytes.len();
        if total > 44 * 1024 * 1024 { return Err("Les pages du PDF dépassent la capacité du tableau.".into()); }
        let image = crate::render::decode_image(&bytes).map_err(|error| error.to_string())?;
        let scale = (WIDTH as f32 / image.width() as f32).min(HEIGHT as f32 / image.height() as f32);
        let (w,h) = (image.width() as f32 * scale, image.height() as f32 * scale);
        let start = Point { x: (WIDTH as f32 - w) / 2.0, y: (HEIGHT as f32 - h) / 2.0 };
        let end = start.offset(Point { x: w, y: h });
        let mut page = Page::new(Background::White);
        page.source_extent = Some([start, end]);
        page.pdf_page = Some(index as u32);
        page.pdf_text = pdf.extract_text(&[index as u32]).ok()
            .map(|text| text.chars().take(80_000).collect::<String>().trim().to_owned())
            .filter(|text| !text.is_empty()).map(Into::into);
        page.image = Some(STANDARD.encode(bytes).into());
        pages.push(page);
    }
    Ok(Document { version: 1, title, pages, import_note: None, import_warning: false,
        pdf_source: Some(STANDARD.encode(original).into()) })
}

pub type BookPage = (image::RgbImage, u32, u32);

pub fn book_page(source: &Path, requested: u32, known_count: Option<u32>) -> Result<BookPage, String> {
    let source = source.canonicalize().map_err(|error| format!("Livre introuvable. {error}"))?;
    if fs::metadata(&source).map_err(|error| error.to_string())?.len() > 256 * 1024 * 1024 {
        return Err("Le PDF dépasse 256 Mio.".into());
    }
    let count = if let Some(count) = known_count {
        count
    } else {
        let pdf = lopdf::Document::load(&source).map_err(|error| format!("PDF illisible. {error}"))?;
        if pdf.is_encrypted() { return Err("PDF protégé par mot de passe.".into()); }
        pdf.get_pages().len() as u32
    };
    if count == 0 { return Err("Le PDF ne contient aucune page.".into()); }
    let page = requested.clamp(1, count);
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    let output = render(&source, staging.path(), Some(page))?;
    let file = fs::read_dir(output).map_err(|error| error.to_string())?
        .filter_map(Result::ok).map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "png"))
        .ok_or("La page PDF n’a pas pu être rendue.")?;
    let bytes = fs::read(file).map_err(|error| error.to_string())?;
    let image = crate::render::decode_image(&bytes).map_err(|error| error.to_string())?;
    let rgb = image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let pixel = image.pixels()[(y * image.width() + x) as usize];
        let white = 255 - pixel.alpha();
        image::Rgb([pixel.red() + white, pixel.green() + white, pixel.blue() + white])
    });
    Ok((rgb, page, count))
}

fn render(source: &Path, staging: &Path, page: Option<u32>) -> Result<std::path::PathBuf, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(root) = std::env::var_os("SystemRoot") {
            let shell = std::path::PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
            let native = staging.join("windows");
            fs::create_dir(&native).map_err(|error| error.to_string())?;
            let result = Command::new(shell).creation_flags(0x0800_0000)
                .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", include_str!("pdf_import.ps1")])
                .env("TBIWAN_PDF_INPUT", source)
                .env("TBIWAN_PDF_PAGE", page.map(|n| n.to_string()).unwrap_or_default())
                .env("TBIWAN_PDF_OUTPUT", &native)
                .output();
            if result.is_ok_and(|process| process.status.success()) { return Ok(native); }
        }
    }
    // Poppler is the portable fallback on non-Windows platforms and for PDFs
    // the Windows renderer cannot open.
    let mut poppler = Command::new("pdftoppm");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        poppler.creation_flags(0x0800_0000);
    }
    let result = poppler.arg("-f").arg(page.unwrap_or(1).to_string())
        .arg("-l").arg(page.unwrap_or(200).to_string())
        .args(["-cropbox", "-scale-to", if page.is_some() { "3200" } else { "1800" },
            if page.is_some() { "-png" } else { "-jpeg" }])
        .arg(source).arg(staging.join("page")).output()
        .map_err(|_| "Le PDF est illisible ou le moteur PDF est indisponible.".to_owned())?;
    if result.status.success() { Ok(staging.to_owned()) } else { Err("Le PDF est illisible ou protégé par mot de passe.".into()) }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "utilise un PDF de contrôle et le moteur PDF de la machine"]
    fn book_renders_selected_page() {
        let path = std::path::PathBuf::from(std::env::var_os("TBIWAN_TEST_PDF").unwrap());
        let (first, page, count) = super::book_page(&path, 1, None).unwrap();
        assert_eq!(page, 1);
        assert!(first.width().max(first.height()) >= 3100);
        let (last, page, last_count) = super::book_page(&path, u32::MAX, Some(count)).unwrap();
        assert_eq!((page, last_count), (count, count));
        assert!(last.width() > 0 && last.height() > 0);
    }

    #[test]
    #[ignore = "utilise un PDF de contrôle et le moteur PDF de la machine"]
    fn pdf_import_and_export() {
        let path = std::path::PathBuf::from(std::env::var_os("TBIWAN_TEST_PDF").unwrap());
        let (document, _, _) = crate::files::open_document(&path).unwrap();
        assert_eq!(document.pages.len(), 31);
        assert!(document.pages.iter().all(|page| page.image.is_some() && page.source_extent.is_some()));
        if let Some(output) = std::env::var_os("TBIWAN_TEST_PDF_OUTPUT") {
            let renderer = crate::render::Renderer::new();
            crate::files::export_pdf(std::path::Path::new(&output), &document, &renderer).unwrap();
        }
    }
}
