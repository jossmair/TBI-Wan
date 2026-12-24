use super::{Content, compressed, ink, invalid, point, polyline, stroke};
use crate::{document::{NativeTextRun, Point}, render};
use lopdf::{Dictionary, Document as Pdf, Object, ObjectId, dictionary};
use std::{collections::HashMap, fmt::Write as _, io};
use ttf_parser::{Face, GlyphId, Permissions, name_id};

#[derive(Default)]
pub(super) struct Fonts {
    faces: Vec<Embedded>,
    files: HashMap<&'static str, Option<usize>>,
}

struct Embedded {
    id: ObjectId,
    bytes: Vec<u8>,
    chars: Vec<char>,
    cids: HashMap<char, u16>,
}

impl Fonts {
    fn load(&mut self, pdf: &mut Pdf, filename: &'static str) -> Option<usize> {
        if let Some(&known) = self.files.get(filename) { return known; }
        let bytes = render::font_bytes(filename).or_else(|| {
            filename.contains('/').then(|| std::fs::read(filename).ok()).flatten()
        });
        let result = bytes.and_then(|bytes| {
            let face = Face::parse(&bytes, 0).ok()?;
            if !font_supported(&face) { return None; }
            let index = self.faces.len();
            self.faces.push(Embedded { id: pdf.new_object_id(), bytes, chars: Vec::new(), cids: HashMap::new() });
            Some(index)
        });
        self.files.insert(filename, result);
        result
    }

    pub(super) fn draw(&mut self, pdf: &mut Pdf, content: &mut Content, run: &NativeTextRun,
                       family: &str, position: Point, size: f32, advance: Option<f32>) -> io::Result<()> {
        let (family, fallback) = render::font_files(family, run.bold, run.italic);
        let style_fallback = match (run.bold, run.italic) {
            (false, false) => "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            (true, false) => "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            (false, true) => "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
            (true, true) => "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf",
        };
        let names = [family, fallback, "seguisym.ttf", "arial.ttf", style_fallback,
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf"];
        let mut segments: Vec<(usize, String, f32)> = Vec::new();
        let mut width = 0.0;
        for ch in run.text.chars().filter(|ch| !matches!(ch, '\r' | '\n')) {
            let mut first = None;
            let selected = names.iter().find_map(|&name| {
                let index = self.load(pdf, name)?;
                let face = Face::parse(&self.faces[index].bytes, 0).ok()?;
                let units = f32::from(face.units_per_em());
                first.get_or_insert((index, f32::from(face.glyph_hor_advance(GlyphId(0)).unwrap_or(face.units_per_em())) / units));
                let glyph = face.glyph_index(ch)?;
                Some((index, f32::from(face.glyph_hor_advance(glyph).unwrap_or(face.units_per_em())) / units))
            });
            let (index, ratio) = selected.or(first).ok_or_else(|| invalid("Aucune police TrueType incorporable pour le texte du tableau."))?;
            let font = &mut self.faces[index];
            let cid = if let Some(&cid) = font.cids.get(&ch) { cid } else {
                let cid = u16::try_from(font.chars.len() + 1).map_err(invalid)?;
                font.chars.push(ch);
                font.cids.insert(ch, cid);
                cid
            };
            let advance = ratio * size;
            if let Some((last, hex, length)) = segments.last_mut() && *last == index {
                let _ = write!(hex, "{cid:04X}");
                *length += advance;
            } else {
                segments.push((index, format!("{cid:04X}"), advance));
            }
            width += advance;
        }
        let scaled = advance.filter(|a| *a > 0.01 && width > 0.01)
            .map_or(1.0, |a| (a / width).clamp(0.25, 4.0));
        ink(&mut content.commands, run.color, false);
        let mut x = position.x;
        for (index, hex, length) in segments {
            let name = content.resource("Font", self.faces[index].id);
            let _ = writeln!(content.commands,
                "BT /{name} {size:.4} Tf {scaled:.6} 0 0 -1 {x:.4} {:.4} Tm <{hex}> Tj ET", position.y);
            x += length * scaled;
        }
        if run.underline && x > position.x {
            stroke(&mut content.commands, run.color, (size * 0.05).max(0.8));
            let y = position.y + (size * 0.08).max(1.0);
            polyline(&mut content.commands, &[point(position.x, y), point(x, y)]);
            content.commands.push_str("S\n");
        }
        Ok(())
    }

    pub(super) fn finish(self, pdf: &mut Pdf) -> io::Result<()> {
        for font in self.faces.into_iter().filter(|font| !font.chars.is_empty()) {
            font.write(pdf)?;
        }
        Ok(())
    }
}

fn font_supported(face: &Face<'_>) -> bool {
    face.tables().glyf.is_some()
        && !face.is_variable()
        && face.is_outline_embedding_allowed()
        && face.permissions() != Some(Permissions::Restricted)
}

impl Embedded {
    fn write(self, pdf: &mut Pdf) -> io::Result<()> {
        let face = Face::parse(&self.bytes, 0).map_err(|_| invalid("Police PDF invalide."))?;
        let name = Object::Name(face.names().into_iter()
            .find_map(|name| (name.name_id == name_id::POST_SCRIPT_NAME).then(|| name.to_string()).flatten())
            .unwrap_or_else(|| format!("TBIWanFont{}", self.id.0)).into_bytes());
        let units = f32::from(face.units_per_em());
        let scale = |v| (f32::from(v) * 1000.0 / units).round() as i64;
        let bounds = face.global_bounding_box();
        let mut flags = 4;
        if face.is_monospaced() { flags |= 1; }
        if face.is_italic() { flags |= 64; }
        let descriptor = dictionary! {
            "Type" => "FontDescriptor", "FontName" => name.clone(), "Flags" => flags,
            "FontBBox" => [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max].into_iter().map(|n| scale(n).into()).collect::<Vec<Object>>(),
            "ItalicAngle" => face.italic_angle(), "Ascent" => scale(face.ascender()), "Descent" => scale(face.descender()),
            "CapHeight" => scale(face.capital_height().unwrap_or(face.ascender())), "StemV" => (if face.is_bold() { 110 } else { 80 }),
        };
        let mut widths = Vec::with_capacity(self.chars.len());
        let mut cid_to_gid = vec![0,0];
        let mut cmap = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /TBIWanUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
        for (chunk, chars) in self.chars.chunks(100).enumerate() {
            let _ = writeln!(cmap, "{} beginbfchar", chars.len());
            for (offset, &ch) in chars.iter().enumerate() {
                let cid = chunk * 100 + offset + 1;
                let glyph = face.glyph_index(ch).unwrap_or(GlyphId(0));
                cid_to_gid.extend(glyph.0.to_be_bytes());
                let width = face.glyph_hor_advance(glyph).unwrap_or(face.units_per_em());
                widths.push(Object::Integer((f32::from(width) * 1000.0 / units).round() as i64));
                let mut utf16 = [0; 2];
                let _ = write!(cmap, "<{cid:04X}> <");
                for part in ch.encode_utf16(&mut utf16) { let _ = write!(cmap, "{part:04X}"); }
                cmap.push_str(">\n");
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        let glyphs = pdf.add_object(compressed(Dictionary::new(), cid_to_gid)?);
        let unicode = pdf.add_object(compressed(Dictionary::new(), cmap.into_bytes())?);
        let file = pdf.add_object(compressed(dictionary! { "Length1" => self.bytes.len() as i64 }, self.bytes)?);
        let mut descriptor = descriptor;
        descriptor.set("FontFile2", file);
        let descriptor = pdf.add_object(descriptor);
        let descendant = pdf.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name.clone(),
            "CIDToGIDMap" => glyphs, "FontDescriptor" => descriptor,
            "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
            "W" => vec![1.into(), Object::Array(widths)],
        });
        pdf.set_object(self.id, dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name, "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Reference(descendant)], "ToUnicode" => unicode,
        });
        Ok(())
    }
}
