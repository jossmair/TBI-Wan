use crate::{document::{Background, Document, Item, Page}, flipchart, render::decode_image};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{fs, io::{self, Write}, path::{Path, PathBuf}};

const DOCUMENT_LIMIT: u64 = 64 * 1024 * 1024;
const PDF_DOCUMENT_LIMIT: u64 = 480 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 24 * 1024 * 1024;
const FLIPCHART_LIMIT: u64 = 128 * 1024 * 1024;

pub enum Picker {
    Open,
    InsertImage,
    InsertMedia,
    ImportPdf,
    Save,
    SaveFlipchart,
    SaveFlipchartWithSource,
    Export,
    ExportPdf,
}

#[cfg(test)]
pub fn read(path: &Path) -> Result<(Document, bool), String> {
    open_document(path).map(|(document, native, _)| (document, native))
}

pub fn open_document(path: &Path) -> Result<(Document, bool, Option<Vec<u8>>), String> {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "tbiwan" => {
            let bytes = read_limit(path, PDF_DOCUMENT_LIMIT)?;
            let document: Document = serde_json::from_slice(&bytes)
                .map_err(|error| format!("Fichier TBI-Wan illisible. {error}"))?;
            document.validate().map_err(str::to_owned)?;
            validate_images(&document)?;
            Ok((document, true, None))
        }
        "png" | "jpg" | "jpeg" => {
            let bytes = read_limit(path, IMAGE_LIMIT)?;
            decode_image(&bytes).map_err(|err| format!("Image illisible. {err}"))?;
            let mut page = Page::new(Background::White);
            page.image = Some(STANDARD.encode(bytes).into());
            Ok((Document {
                version: 1, title: file_title(path, "Image"), pages: vec![page],
                import_note: None, import_warning: false, pdf_source: None,
            }, false, None))
        }
        "flipchart" => {
            let bytes = read_limit(path, FLIPCHART_LIMIT)?;
            if let Some(document) = flipchart::open_saved(&bytes)? {
                validate_images(&document)?;
                return Ok((document, true, Some(bytes)));
            }
            Ok((flipchart::open(&bytes, file_title(path, "Flipchart"))?, false, Some(bytes)))
        }
        "pdf" => crate::pdf_import::open(path, file_title(path, "PDF")).map(|doc| (doc, false, None)),
        "notebook" | "iwb" | "ubz" => Err(format!("L’import .{extension} n’est pas encore disponible.")),
        _ => Err("Formats pris en charge : TBI-Wan, Flipchart ActivInspire, PNG et JPEG.".into()),
    }
}

fn validate_images(document: &Document) -> Result<(), String> {
    let mut checked = std::collections::HashSet::new();
    for page in &document.pages {
        let images = page.items.iter().filter_map(|item| match item.unrotated() {
            Item::Raster { image, .. } => Some(image.as_ref()),
            _ => None,
        });
        for encoded in page.image.as_deref().into_iter().chain(images) {
            if checked.insert(encoded) {
                let bytes = STANDARD.decode(encoded).map_err(|_| "Image intégrée invalide.".to_owned())?;
                decode_image(&bytes).map_err(|err| format!("Image intégrée illisible. {err}"))?;
            }
        }
    }
    Ok(())
}

fn file_title(path: &Path, fallback: &str) -> String {
    let stem = path.file_stem().and_then(|stem| stem.to_str()).map(str::trim).unwrap_or_default();
    if stem.is_empty() { fallback.into() } else { stem.chars().take(90).collect() }
}

pub(crate) fn read_limit(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let file = fs::File::open(path).map_err(|error| format!("Ouverture impossible. {error}"))?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("Ce fichier dépasse la limite de {} Mio.", limit / (1024 * 1024)));
    }
    Ok(bytes)
}

pub fn image_bytes(path: &Path) -> Result<Vec<u8>, String> { read_limit(path, IMAGE_LIMIT) }

#[cfg(windows)]
pub fn clipboard_revision() -> Option<u32> { clipboard_win::seq_num().map(|n| n.get()) }
#[cfg(not(windows))]
pub fn clipboard_revision() -> Option<u32> { None }

#[cfg(windows)]
pub fn clipboard_image() -> Result<Option<Vec<u8>>, String> {
    use clipboard_win::{Clipboard, formats, is_format_avail, raw, register_format, size};
    let clipboard = Clipboard::new_attempts(10).map_err(|_| "Le presse-papiers Windows est occupé.")?;
    let png = register_format("PNG").map(|n| n.get());
    let mut image_error = None;
    for id in png.into_iter().chain([formats::CF_DIBV5, formats::CF_DIB]) {
        if !is_format_avail(id) {
            continue;
        }
        let is_png = Some(id) == png;
        let limit = if is_png { IMAGE_LIMIT as usize } else { 128 * 1024 * 1024 };
        let Some(length) = size(id).map(|length| length.get()) else {
            image_error = Some("Lecture de la capture impossible.".into());
            continue;
        };
        if length > limit {
            image_error = Some("La capture est trop volumineuse.".into());
            continue;
        }
        let mut bytes = vec![0; length];
        let Ok(read) = raw::get(id, &mut bytes) else {
            image_error = Some("Lecture de la capture impossible.".into());
            continue;
        };
        bytes.truncate(read);
        if is_png && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Ok(Some(bytes));
        }
        if !is_png {
            match decode_dib(&bytes) {
                Ok(image) => return Ok(Some(image)),
                Err(error) => image_error = Some(error),
            }
        }
    }
    if size(formats::CF_HDROP).is_some_and(|length| length.get() <= 128 * 1024) {
        let mut paths = Vec::new();
        if raw::get_file_list(&mut paths).is_ok() && paths.len() == 1
            && let Some(path) = paths.first().map(Path::new)
            && path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
                ["png", "jpg", "jpeg", "bmp"].iter().any(|format| ext.eq_ignore_ascii_case(format))
            })
        {
            drop(clipboard);
            return image_bytes(path).map(Some);
        }
    }
    image_error.map_or(Ok(None), Err)
}
#[cfg(not(windows))]
pub fn clipboard_image() -> Result<Option<Vec<u8>>, String> { Ok(None) }

#[cfg(windows)]
fn decode_dib(dib: &[u8]) -> Result<Vec<u8>, String> {
    use image::{ImageDecoder, ImageEncoder};

    fn pixel_offset(dib: &[u8]) -> Option<u32> {
        let read_u16 = |at| Some(u16::from_le_bytes(dib.get(at..at + 2)?.try_into().ok()?));
        let read_u32 = |at| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
        let header = read_u32(0)?;
        let (depth, colors, palette_entry, masks) = match header {
            12 => (read_u16(10)?, 0, 3, 0),
            40 | 52 | 56 | 108 | 124 => (
                read_u16(14)?,
                read_u32(32)?,
                4,
                if header == 40 && read_u32(16)? == 3 { 12 } else { 0 },
            ),
            _ => return None,
        };
        let colors = if colors == 0 && (1..=8).contains(&depth) { 1 << depth } else { colors };
        header.checked_add(masks)?.checked_add(colors.checked_mul(palette_entry)?)
            .filter(|&offset| offset as usize <= dib.len())
    }

    let offset = pixel_offset(dib).ok_or("En-tête de capture Windows illisible.")?;
    let mut header = [0; 14];
    header[..2].copy_from_slice(b"BM");
    header[2..6].copy_from_slice(&((dib.len() as u32) + 14).to_le_bytes());
    header[10..14].copy_from_slice(&(offset + 14).to_le_bytes());
    // V4/V5 bitmasks are inside the header. Supply the pixel offset explicitly.
    let data = [&header[..], dib].concat();
    let decoder = image::codecs::bmp::BmpDecoder::new(io::Cursor::new(data)).map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    if width > 8192 || height > 8192 || u64::from(width) * u64::from(height) * 4 > 128 * 1024 * 1024 {
        return Err("Dimensions de capture trop grandes.".into());
    }
    let picture = image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(picture.as_bytes(), width, height, picture.color().into())
        .map_err(|error| error.to_string())?;
    if png.len() as u64 > IMAGE_LIMIT {
        return Err("La capture est trop volumineuse.".into());
    }
    Ok(png)
}

#[cfg(all(windows, not(test)))]
pub fn copy_image(window: &slint::Window, data: &[u8]) -> Result<(), String> {
    use clipboard_win::{Clipboard, formats::CF_DIB, raw, register_format};
    let mut reader = image::ImageReader::new(io::Cursor::new(data)).with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader.decode().map_err(|error| error.to_string())?;
    let png = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        std::borrow::Cow::Borrowed(data)
    } else {
        let mut png = io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png).map_err(|error| error.to_string())?;
        std::borrow::Cow::Owned(png.into_inner())
    };
    let mut bmp = Vec::new();
    let rgb = picture.into_rgb8();
    image::codecs::bmp::BmpEncoder::new(&mut bmp).encode(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
        .map_err(|error| error.to_string())?;
    let owner = native_window(window).ok_or("Fenêtre indisponible.")?;
    let _open = Clipboard::new_attempts_for(owner.cast(), 10).map_err(|_| "Presse-papiers occupé.")?;
    raw::set(CF_DIB, &bmp[14..]).map_err(|_| "Copie de l’image impossible.")?;
    if let Some(format) = register_format("PNG") {
        let _ = raw::set_without_clear(format.get(), &png);
    }
    Ok(())
}

pub fn save(path: &Path, document: &Document) -> Result<(), String> {
    document.validate().map_err(str::to_owned)?;
    let bytes = serde_json::to_vec(document).map_err(|error| error.to_string())?;
    let limit = if document.pdf_source.is_some() { PDF_DOCUMENT_LIMIT } else { DOCUMENT_LIMIT };
    if bytes.len() as u64 > limit {
        return Err(format!("Ce tableau dépasse la limite de {} Mio.", limit / (1024 * 1024)));
    }
    write(path, &bytes).map_err(|error| format!("Enregistrement impossible. {error}"))
}

pub fn save_flipchart(path: &Path, document: &Document, renderer: &crate::render::Renderer) -> Result<(), String> {
    let bytes = flipchart::write(document, renderer)?;
    write(path, &bytes).map_err(|error| format!("Enregistrement du Flipchart impossible. {error}"))
}

pub fn export_pdf(path: &Path, document: &Document, renderer: &crate::Renderer) -> io::Result<()> {
    crate::pdf_export::export(path, document, renderer)
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub fn filename(title: &str) -> String {
    let safe: String = title.chars().map(|char| {
        if char.is_control() || "<>:\"/\\|?*".contains(char) { '_' } else { char }
    }).collect();
    let safe = safe.trim_matches([' ', '.']);
    if safe.is_empty() { "Tableau".into() } else { safe.to_owned() }
}

#[cfg(windows)]
pub(crate) fn native_window(window: &slint::Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match window.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as _),
        _ => None,
    }
}

#[cfg(windows)]
pub fn remove_frame_trim(window: &slint::Window) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMNCRP_DISABLED, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
    };

    if let Some(hwnd) = native_window(window) {
        for (attribute, value) in [
            (DWMWA_BORDER_COLOR, 0xffff_fffe_u32), // DWMWA_COLOR_NONE
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32),
            (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED as u32),
        ] {
            unsafe {
                DwmSetWindowAttribute(hwnd, attribute as u32, (&value as *const u32).cast(), 4);
            }
        }
    }
}

#[cfg(windows)]
pub fn choose_color(window: &slint::Window, [r, g, b]: [u8; 3]) -> Option<[u8; 3]> {
    use windows_sys::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};

    let owner = native_window(window)?;
    let mut samples = [0x00ff_ffff; 16];
    let mut picker = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: u32::from_le_bytes([r, g, b, 0]),
        lpCustColors: samples.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut picker) } == 0 { return None; }
    let [r, g, b, _] = picker.rgbResult.to_le_bytes();
    Some([r, g, b])
}

#[cfg(not(windows))]
pub fn choose_color(_window: &slint::Window, _initial: [u8; 3]) -> Option<[u8; 3]> { None }

#[cfg(windows)]
pub fn pick(window: &slint::Window, kind: Picker, suggested: &str) -> Result<Option<PathBuf>, String> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::{
            CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_EXPLORER,
            OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    };

    let owner = native_window(window).ok_or("Fenêtre TBI-Wan indisponible.")?;
    let (filter, title, extension, flags) = match kind {
        Picker::Open => (
            "Tableaux, PDF et images\0*.tbiwan;*.flipchart;*.png;*.jpg;*.jpeg;*.pdf\0Flipchart ActivInspire\0*.flipchart\0Tous les fichiers\0*.*\0\0",
            "Ouvrir dans TBI-Wan", "", OFN_FILEMUSTEXIST,
        ),
        Picker::InsertImage => ("Images\0*.png;*.jpg;*.jpeg;*.bmp\0\0", "Insérer une image sur la page", "", OFN_FILEMUSTEXIST),
        Picker::InsertMedia => ("Audio et vidéo\0*.mp3;*.wav;*.mp4;*.wmv\0\0", "Choisir un média", "", OFN_FILEMUSTEXIST),
        Picker::ImportPdf => ("Documents PDF\0*.pdf\0\0", "Importer un PDF", "", OFN_FILEMUSTEXIST),
        Picker::Save => ("Tableau TBI-Wan\0*.tbiwan\0\0", "Enregistrer le tableau", "tbiwan", OFN_OVERWRITEPROMPT),
        Picker::SaveFlipchartWithSource => ("Flipchart ActivInspire\0*.flipchart\0\0", "Enregistrer le Flipchart avec son original intégré", "flipchart", OFN_OVERWRITEPROMPT),
        Picker::SaveFlipchart => ("Flipchart ActivInspire\0*.flipchart\0\0", "Enregistrer en Flipchart", "flipchart", OFN_OVERWRITEPROMPT),
        Picker::ExportPdf => ("Document PDF\0*.pdf\0\0", "Exporter le tableau en PDF", "pdf", OFN_OVERWRITEPROMPT),
        Picker::Export => ("Image PNG\0*.png\0\0", "Exporter la page", "png", OFN_OVERWRITEPROMPT),
    };
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (filter, title, extension) = (wide(filter), wide(title), wide(extension));
    let mut buffer = vec![0_u16; 32_768];
    for (out, unit) in buffer.iter_mut().zip(suggested.encode_utf16().take(32_767)) {
        *out = unit;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: title.as_ptr(),
        lpstrDefExt: extension.as_ptr(),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | flags,
        ..Default::default()
    };
    let success = unsafe {
        match kind {
            Picker::Open | Picker::InsertImage | Picker::InsertMedia | Picker::ImportPdf => GetOpenFileNameW(&mut dialog),
            Picker::Save | Picker::SaveFlipchart | Picker::SaveFlipchartWithSource | Picker::Export | Picker::ExportPdf => GetSaveFileNameW(&mut dialog),
        }
    };
    if success == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 { Ok(None) } else { Err(format!("Sélecteur de fichiers indisponible ({error:#x}).")) };
    }
    let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&buffer[..length]))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Item, Point, Shape};

    #[cfg(windows)]
    #[test]
    fn windows_clipboard_bitmaps_preserve_color_and_transparency() {
        let rgb = [200, 30, 70, 31, 80, 120];
        let rgba = [200, 30, 70, 128, 31, 80, 120, 255];
        for (samples, color) in [
            (rgb.as_slice(), image::ExtendedColorType::Rgb8),
            (rgba.as_slice(), image::ExtendedColorType::Rgba8),
        ] {
            let mut bmp = Vec::new();
            image::codecs::bmp::BmpEncoder::new(&mut bmp).encode(samples, 2, 1, color).unwrap();
            let dib = &bmp[14..];
            let png = decode_dib(dib).unwrap();
            let pixels = image::load_from_memory(&png).unwrap();
            assert_eq!(pixels.as_bytes(), samples);
            assert!(decode_dib(&dib[..dib.len() - 3]).is_err());
        }
    }

    #[test]
    fn document_round_trip_preserves_editable_objects_and_pages() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Géométrie.tbiwan");
        let mut document = Document::empty();
        document.title = "Figures et mesures".into();
        document.pages.push(Page::new(Background::Axes));
        document.pages[1].items_mut().push(Item::Shape {
            shape: Shape::Compass,
            start: Point { x: 120.0, y: 210.0 },
            end: Point { x: 170.0, y: 210.0 },
            color: [36, 91, 157],
            width: 4.0,
            fill: None, hatch: Default::default(),
        });
        save(&path, &document).unwrap();
        document.pages[0].background = Background::Seyes;
        save(&path, &document).unwrap();

        assert_eq!(read(&path).unwrap(), (document, true));
    }

    #[test]
    fn invalid_flipchart_produces_an_explicit_import_error() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cours.flipchart");
        fs::write(&path, "fichier de test").unwrap();
        let error = read(&path).unwrap_err();
        assert!(error.contains("Signature Flipchart"));
    }
}

#[cfg(not(windows))]
pub fn pick(_window: &slint::Window, kind: Picker, suggested: &str) -> Result<Option<PathBuf>, String> {
    let mut command = std::process::Command::new("zenity");
    command.arg("--file-selection");
    match kind {
        Picker::InsertImage => command.args(["--title=Insérer une image", "--file-filter=Images | *.png *.jpg *.jpeg *.bmp"]),
        Picker::ImportPdf => command.args(["--title=Importer un PDF", "--file-filter=PDF | *.pdf"]),
        Picker::InsertMedia => command.args(["--title=Choisir un média", "--file-filter=Audio et vidéo | *.mp3 *.wav *.mp4 *.wmv"]),
        Picker::Open => command.arg("--title=Ouvrir dans TBI-Wan"),
        Picker::Save | Picker::SaveFlipchart | Picker::SaveFlipchartWithSource | Picker::Export | Picker::ExportPdf => command.args(["--save", "--confirm-overwrite"]).arg(format!("--filename={suggested}")),
    };
    let output = command.output().map_err(|err| format!("Sélecteur de fichiers indisponible. {err}"))?;
    let path = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        Ok(Some(PathBuf::from(path.trim_end_matches(['\r', '\n']))))
    } else if output.status.code() == Some(1) {
        Ok(None)
    } else {
        Err("Le sélecteur de fichiers a échoué.".into())
    }
}
