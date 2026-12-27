#![cfg_attr(windows, windows_subsystem = "windows")]
mod recovery;
mod classroom;
mod media;

mod artwork;
mod ocr;
mod visualizer;
mod calculator;
#[cfg(windows)]
mod classwiz;
mod pdf_export;
mod pdf_import;
mod document;
mod equation;
mod countdown;
mod files;
mod flipchart;
mod instruments;
mod render;
mod recognition;
mod settings;
#[cfg(test)]
mod ui_checks;
mod text_format;
mod table;

use document::{Activity, ActivityAppearance, Background, COLORS, Document, Item, Page, Point, Shape, Tool, WIDTH};
use files::Picker;
use instruments::{Guide, Instrument, Kind as InstrumentKind, p};
use render::{Renderer, View};
use slint::{CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer, VecModel};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::{event::WindowEvent, window::ResizeDirection}};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc, time::{Duration, Instant}};

slint::include_modules!();

const HISTORY_LIMIT: usize = 32;
const TAB_LIMIT: usize = 10;
const PAGE_LIMIT: usize = 200;

#[derive(Clone, Copy)]
enum InsertPage {
    Before,
    After,
    Duplicate,
}

#[derive(Clone)]
struct Snapshot {
    document: Document,
    page: usize,
    revision: u64,
}

enum Gesture {
    Draw(Item),
    Text(Point),
    Marquee(Point),
    Table(Point),
    MoveMany(Point),
    ExtendLine(LineExtension),
    Crop(CropGesture),
    Transform(TransformGesture),
    Erase { before: Snapshot, changed: bool },
}

struct CropGesture {
    index: usize,
    grab: Point,
    direction: [i32; 2],
    placement: document::RasterPlacement,
}

impl CropGesture {
    fn limits(&self, cursor: Point) -> [f32; 4] {
        let d = cursor - self.grab;
        let a = self.placement.across;
        let b = self.placement.down;
        let determinant = a.x * b.y - a.y * b.x;
        if determinant.abs() < 0.001 { return [0.0, 0.0, 1.0, 1.0]; }
        let x = (d.x * b.y - d.y * b.x) / determinant;
        let y = (a.x * d.y - a.y * d.x) / determinant;
        let [dx,dy] = self.direction;
        [if dx < 0 { x.clamp(0.0, 0.99) } else { 0.0 },
         if dy < 0 { y.clamp(0.0, 0.99) } else { 0.0 },
         if dx > 0 { (1.0 + x).clamp(0.01, 1.0) } else { 1.0 },
         if dy > 0 { (1.0 + y).clamp(0.01, 1.0) } else { 1.0 }]
    }

    fn corners(&self, [left, top, right, bottom]: [f32; 4]) -> [Point; 4] {
        let at = |x, y| self.placement.origin.offset(p(
            self.placement.across.x * x + self.placement.down.x * y,
            self.placement.across.y * x + self.placement.down.y * y,
        ));
        [at(left,top), at(right,top), at(right,bottom), at(left,bottom)]
    }

    fn crop(&self, image: &str, cursor: Point) -> Result<Option<Item>, String> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let [l,t,r,b] = self.limits(cursor);
        if [l,t,r,b] == [0.0,0.0,1.0,1.0] { return Ok(None); }
        let bytes = STANDARD.decode(image).map_err(|error| error.to_string())?;
        let source = render::decode_image(&bytes).map_err(|error| error.to_string())?;
        let (w,h) = (source.width() as f32, source.height() as f32);
        let (l,t,r,b) = ((l*w).floor() as i32, (t*h).floor() as i32, (r*w).ceil() as i32, (b*h).ceil() as i32);
        let rect = tiny_skia::IntRect::from_ltrb(l,t,r,b).ok_or("Zone de rognage invalide.")?;
        let result = source.clone_rect(rect).ok_or("Rognage impossible.")?.encode_png().map_err(|error| error.to_string())?;
        let corners = self.corners([l as f32/w,t as f32/h,r as f32/w,b as f32/h]);
        let [start,end] = corners.iter().fold([corners[0];2], |[min,max], c| [
            p(min.x.min(c.x), min.y.min(c.y)), p(max.x.max(c.x), max.y.max(c.y)),
        ]);
        let placement = document::RasterPlacement { origin: corners[0], across: corners[1]-corners[0],
            down: corners[3]-corners[0], viewport: self.placement.viewport, video_mp4: None };
        Ok(Some(Item::Raster { start, end, image: STANDARD.encode(result).into(), placement: Some(placement) }))
    }
}

struct LineExtension {
    index: usize,
    grab: Point,
    fixed: Point,
    direction: Point,
    length: f32,
    end: bool,
    previewed: bool,
}

impl LineExtension {
    fn endpoint(&self, cursor: Point) -> Point {
        let travel = cursor - self.grab;
        let length = (self.length + travel.x * self.direction.x + travel.y * self.direction.y).max(3.0);
        self.fixed.offset(p(length * self.direction.x, length * self.direction.y))
    }
}

struct TransformGesture {
    index: usize,
    start: Point,
    bounds: [Point; 2],
    resize: Option<(i8, i8)>,
    rotation: Option<RotationGeometry>,
    corners: [Point; 4],
    proportional: bool,
    text_box: bool,
    sprite: Option<(Point, Point)>,
    rotation_source: Option<tiny_skia::Pixmap>,
}

#[derive(Clone, Copy)]
struct RotationGeometry {
    // Board coordinates of the top-left, top-right, bottom-right and bottom-left.
    corners: [Point; 4],
    radians: f32,
}

impl RotationGeometry {
    fn pivot(self) -> Point { self.corners[0] }

    fn preview_bounds(self, radians: f32) -> [Point; 2] {
        self.corners.into_iter()
            .map(|point| point.rotate(self.pivot(), radians))
            .fold(
                [p(f32::INFINITY, f32::INFINITY), p(f32::NEG_INFINITY, f32::NEG_INFINITY)],
                |[min, max], point| [
                    p(min.x.min(point.x), min.y.min(point.y)),
                    p(max.x.max(point.x), max.y.max(point.y)),
                ],
            )
    }
}

#[derive(Clone, Copy)]
struct ObjectTransform {
    anchor: Point,
    scale: Point,
    shift: Point,
    radians: f32,
}

impl ObjectTransform {
    fn apply(self, p: Point) -> Point {
        let p = p - self.anchor;
        self.anchor.offset(Point { x: p.x * self.scale.x, y: p.y * self.scale.y })
            .rotate(self.anchor, self.radians).offset(self.shift)
    }
}

impl TransformGesture {
    fn at(&self, point: Point) -> ObjectTransform {
        let delta = point - self.start;
        let one = Point { x: 1.0, y: 1.0 };
        let zero = Point { x: 0.0, y: 0.0 };
        if let Some(rotation) = self.rotation {
            let center = rotation.pivot();
            let from = self.start - center;
            let to = point - center;
            let cross = from.x * to.y - from.y * to.x;
            let dot = from.x * to.x + from.y * to.y;
            return ObjectTransform { anchor: center, scale: one, shift: zero, radians: cross.atan2(dot) };
        }
        let Some((x, y)) = self.resize else {
            return ObjectTransform { anchor: zero, scale: one, shift: delta, radians: 0.0 };
        };
        if self.proportional {
            let [corner, right, _, bottom] = self.corners;
            let scaled = |point: Point, factor| p(point.x * factor, point.y * factor);
            let across = right - corner;
            let down = bottom - corner;
            let anchor = corner.offset(scaled(across, (1.0 - f32::from(x)) * 0.5))
                .offset(scaled(down, (1.0 - f32::from(y)) * 0.5));
            let drag = scaled(across, f32::from(x)).offset(scaled(down, f32::from(y)));
            let square = drag.x * drag.x + drag.y * drag.y;
            let ratio = if square > 0.001 { (1.0 + (delta.x * drag.x + delta.y * drag.y) / square).clamp(0.02, 30.0) } else { 1.0 };
            return ObjectTransform { anchor, scale: p(ratio, ratio), shift: zero, radians: 0.0 };
        }
        let [min, max] = self.bounds;
        let span = max - min;
        let opposite = |dir: i8, min: f32, max: f32| match dir {
            -1 => max,
            1 => min,
            _ => (min + max) * 0.5,
        };
        let anchor = Point { x: opposite(x, min.x, max.x), y: opposite(y, min.y, max.y) };
        let drag = Point { x: span.x * f32::from(x), y: span.y * f32::from(y) };
        let scale = if self.proportional || (!self.text_box && x != 0 && y != 0) {
            let ratio = 1.0 + (delta.x * drag.x + delta.y * drag.y) / (drag.x * drag.x + drag.y * drag.y);
            let ratio = ratio.clamp((8.0 / span.x.min(span.y)).min(1.0), 30.0);
            Point { x: ratio, y: ratio }
        } else {
            let scale = |dir: i8, delta: f32, span: f32| {
                (1.0 + delta * f32::from(dir) / span).clamp((8.0 / span).min(1.0), 30.0)
            };
            Point { x: scale(x, delta.x, span.x), y: scale(y, delta.y, span.y) }
        };
        ObjectTransform { anchor, scale, shift: zero, radians: 0.0 }
    }
}

#[derive(Clone, Copy)]
enum Dialog {
    Text(Point, Option<Point>),
    EditText(usize),
    TableCell(usize, u16),
    PdfSearch,
    OcrReview,
    Rename,
    CloseTab(usize),
    CloseNext(usize),
}

struct Tab {
    current: Snapshot,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    saved_revision: Option<u64>,
    original_flipchart: Option<(u64, std::sync::Arc<[u8]>)>,
    filename: Option<PathBuf>,
}

impl Tab {
    fn new(document: Document, filename: Option<PathBuf>, revision: u64, saved: bool) -> Self {
        Self {
            current: Snapshot { document, page: 0, revision },
            undo: Vec::new(),
            redo: Vec::new(),
            saved_revision: saved.then_some(revision),
            original_flipchart: None,
            filename,
        }
    }

    fn save_flipchart(&self, path: &Path, renderer: &Renderer) -> Result<(), String> {
        if let Some((revision, bytes)) = &self.original_flipchart
            && *revision == self.current.revision {
            return files::write(path, bytes).map_err(|error| format!("Enregistrement du Flipchart impossible. {error}"));
        }
        if let Some((_, source)) = &self.original_flipchart {
            let bytes = flipchart::write_with_original(&self.current.document, renderer, Some(source))?;
            return files::write(path, &bytes).map_err(|error| error.to_string());
        }
        files::save_flipchart(path, &self.current.document, renderer)
    }

    fn dirty(&self) -> bool {
        Some(self.current.revision) != self.saved_revision
    }
}

struct OcrJob {
    tab: usize,
    page: usize,
    revision: u64,
    index: usize,
    result: std::sync::mpsc::Receiver<Result<ocr::ResultImage, String>>,
}

type BookRender = std::sync::mpsc::Receiver<Result<pdf_import::BookPage, String>>;

fn render_book_in_background(path: PathBuf, page: u32, count: Option<u32>) -> std::io::Result<BookRender> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("tbiwan-book".into()).spawn(move || {
        let _ = send.send(pdf_import::book_page(&path, page, count));
    })?;
    Ok(receive)
}

struct App {
    renderer: Renderer,
    thumbnails: Rc<VecModel<PageCard>>,
    tab: Tab,
    tabs: Vec<Option<Tab>>,
    active_tab: usize,
    next_revision: u64,
    untitled_counter: usize,
    tool: Tool,
    color: usize,
    width: f32,
    shape_fill: Option<[u8; 3]>,
    selected: Option<usize>,
    multiple: Vec<usize>,
    multi_frame: Option<RotationGeometry>,
    clipboard: Option<Vec<Item>>,
    copied_at: Option<u32>,
    gesture: Option<Gesture>,
    curve_chord: Option<[Point; 2]>,
    last_ink_preview: Option<Instant>,
    pending_ink_preview: bool,
    pending_thumbnail: Option<Instant>,
    dialog: Option<Dialog>,
    text_draft: text_format::Draft,
    board_size: Point,
    view: View,
    instruments: Vec<BoardInstrument>,
    instrument_cards: Rc<VecModel<InstrumentCard>>,
    instrument_drag: Option<(usize, i32, Point, Instrument)>,
    instrument_cursor: Option<Point>,
    compass_arc: Option<(f32, f32)>,
    ink_guide: Option<Guide>,
    countdown: countdown::Countdown,
    classroom: classroom::Classroom,
    wheel_spin: Option<classroom::WheelSpin>,
    projection_zoom: f32,
    revealed: std::collections::HashSet<usize>,
    associations: std::collections::BTreeMap<usize, Point>,
    association_selected: Option<usize>,
    pending_activity: Option<(Activity, ActivityAppearance)>,
    editing_activity: Option<usize>,
    pending_link_target: Option<usize>,
    media_player: Option<media::Player>,
    #[cfg(windows)]
    camera: Option<visualizer::camera::Feed>,
    camera_frame: Option<image::RgbImage>,
    camera_dirty: bool,
    book_index: usize,
    book_job: Option<BookRender>,
    book_prefetch: Option<(u32, BookRender)>,
    media_area: Option<[Point; 2]>,
    media_opened: Option<Instant>,
    ocr_job: Option<OcrJob>,
    ocr_review: Option<(OcrJob, Vec<Item>)>,
    pdf_query: String,
    settings: settings::Settings,
}

struct BoardInstrument {
    tool: Instrument,
    art: tiny_skia::Pixmap,
    motion_art: Option<tiny_skia::Pixmap>,
    preview: Image,
    offset: Point,
    size: Point,
}

impl BoardInstrument {
    fn new(tool: Instrument, art: tiny_skia::Pixmap) -> Self {
        let mut instrument = Self { tool, art, motion_art: None, preview: Image::default(), offset: Point::default(), size: Point::default() };
        instrument.update_preview();
        instrument
    }

    fn update_preview(&mut self) {
        let origin = Point::default() - self.tool.pivot();
        let size = self.tool.size();
        let art = self.motion_art.as_ref().unwrap_or(&self.art);
        let (image, offset, size) = if self.tool.angle.abs() < f32::EPSILON {
            (art.clone(), origin, size)
        } else {
            render::rotate_sprite(art, origin, size, Point::default(), self.tool.angle)
        };
        self.preview = as_image(image);
        self.offset = offset;
        self.size = size;
    }
}

impl App {
    fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            thumbnails: Rc::new(VecModel::default()),
            tab: Tab::new(Document::empty(), None, 0, true),
            tabs: vec![None],
            active_tab: 0,
            next_revision: 1,
            untitled_counter: 1,
            tool: Tool::Pen,
            color: 0,
            width: 4.0,
            shape_fill: None,
            selected: None, multiple: Vec::new(), multi_frame: None,
            clipboard: None, copied_at: None,
            gesture: None,
            curve_chord: None,
            last_ink_preview: None,
            pending_ink_preview: false,
            pending_thumbnail: None,
            dialog: None,
            text_draft: text_format::Draft::default(),
            board_size: Point { x: 1118.0, y: 612.0 },
            view: View::standard(1200),
            instruments: vec![],
            instrument_cards: Rc::new(VecModel::default()),
            instrument_drag: None,
            instrument_cursor: None,
            compass_arc: None,
            ink_guide: None,
            countdown: countdown::Countdown::default(),
            classroom: classroom::Classroom::default(),
            wheel_spin: None,
            projection_zoom: 1.0,
            revealed: std::collections::HashSet::new(),
            associations: std::collections::BTreeMap::new(),
            association_selected: None,
            pending_activity: None,
            editing_activity: None,
            pending_link_target: None,
            media_player: None,
            #[cfg(windows)]
            camera: None,
            camera_frame: None,
            camera_dirty: false,
            book_index: 0,
            book_job: None,
            book_prefetch: None,
            media_area: None,
            media_opened: None,
            ocr_job: None,
            ocr_review: None,
            pdf_query: String::new(),
            settings: settings::Settings::default(),
        }
    }

    fn page(&self) -> &Page {
        &self.tab.current.document.pages[self.tab.current.page]
    }

    fn page_mut(&mut self) -> &mut Page {
        &mut self.tab.current.document.pages[self.tab.current.page]
    }

    fn tab_at(&self, index: usize) -> &Tab {
        self.tabs[index].as_ref().unwrap_or(&self.tab)
    }

    fn workspace_dirty(&self) -> bool {
        self.tab.dirty() || self.tabs.iter().flatten().any(Tab::dirty)
    }

    fn refresh_tabs(&self, ui: &TbiWan) {
        let rows: Vec<_> = (0..self.tabs.len()).map(|index| {
            let tab = self.tab_at(index);
            TabCard { title: tab.current.document.title.as_str().into(), edited: tab.dirty() }
        }).collect();
        ui.set_tabs(ModelRc::new(VecModel::from(rows)));
        ui.set_active_tab(self.active_tab as i32);
    }

    fn recover(&mut self, session: recovery::Session) {
        self.active_tab = session.active;
        let mut tabs = session.courses.into_iter().map(|course| {
            let mut tab = Tab::new(course.document, course.filename, course.revision, false);
            tab.current.page = course.page;
            tab.saved_revision = course.saved_revision;
            tab.original_flipchart = course.source_revision.zip(course.original);
            Some(tab)
        }).collect::<Vec<_>>();
        self.next_revision = tabs.iter().flatten().map(|tab| tab.current.revision.max(
            tab.original_flipchart.as_ref().map_or(0, |(revision, _)| *revision),
        )).max().unwrap_or(0) + 1;
        self.untitled_counter = tabs.iter().flatten()
            .filter_map(|tab| tab.current.document.title.strip_prefix("Tableau sans titre ")?.parse::<usize>().ok())
            .max().unwrap_or(1);
        self.tab = tabs[self.active_tab].take().expect("onglet de reprise validé");
        self.tabs = tabs;
    }

    fn recovery_draft(&mut self, ui: &TbiWan) -> Option<Item> {
        let dialog = self.dialog?;
        let text: String = ui.get_entry().chars().take(8000).collect();
        if text.trim().is_empty() { return None; }
        let position = match dialog {
            Dialog::Text(position, _) => position,
            Dialog::EditText(_) => self.view.point(ui.get_entry_x(), ui.get_entry_y()),
            _ => return None,
        };
        let base = Self::entry_format(ui);
        self.text_draft.sync(&text);
        let style = self.entry_style(ui, &text, &base);
        let mut item = Item::Text { position, text, color: base.color, size: base.size, style: Some(style) };
        let angle = ui.get_entry_angle().to_radians();
        if angle.abs() >= 0.0001 { item.rotate_by(position, angle); }
        Some(item)
    }

    fn recovery_stamp(&self, draft: Option<Item>) -> recovery::Stamp {
        let courses = (0..self.tabs.len()).map(|index| {
            let tab = self.tab_at(index);
            (tab.current.revision, tab.current.page, tab.saved_revision, tab.filename.clone())
        }).collect();
        recovery::Stamp { active: self.active_tab, courses, draft }
    }

    fn recovery_session(&self, draft: Option<&Item>) -> recovery::Session {
        let courses = (0..self.tabs.len()).map(|index| {
            let tab = self.tab_at(index);
            let mut document = tab.current.document.clone();
            let mut revision = tab.current.revision;
            let mut saved_revision = tab.saved_revision;
            if index == self.active_tab && let Some(draft) = draft {
                let items = document.pages[tab.current.page].items_mut();
                if let Some(Dialog::EditText(index)) = self.dialog
                    && let Some(item) = items.get_mut(index) {
                    *item = draft.clone();
                } else {
                    items.push(draft.clone());
                }
                revision = self.next_revision;
                saved_revision = None;
            }
            recovery::Course {
                document, revision, saved_revision, page: tab.current.page, filename: tab.filename.clone(),
                source_revision: tab.original_flipchart.as_ref().map(|(revision, _)| *revision),
                original: tab.original_flipchart.as_ref().map(|(_, original)| original.clone()),
            }
        }).collect();
        recovery::Session { active: self.active_tab, courses }
    }

    fn start(&mut self, ui: &TbiWan) {
        let compass = Instrument::new(InstrumentKind::Compass, self.board_size, 0);
        ui.set_compass_icon(as_image(self.renderer.instrument_art_during_drag(compass, 2.0)));
        self.color = self.settings.pen_color;
        self.width = self.settings.pen_width;
        self.shape_fill = self.settings.shape_fill;
        ui.set_active_width(self.width);
        if let Some([x, y]) = self.settings.text_palette_position {
            ui.set_format_palette_x(x);
            ui.set_format_palette_y(y);
        }
        self.renderer.smooth_ink.set(self.settings.smooth_ink);
        ui.set_dock_right(self.settings.dock_right);
        ui.set_pages_open(self.settings.pages_on_open);
        ui.set_instruments(ModelRc::from(self.instrument_cards.clone()));
        self.refresh_settings(ui);
        self.refresh_colors(ui);
        self.refresh_countdown(ui);
        ui.set_drawing_names(self.settings.drawing_names.as_str().into());
        let last = self.settings.drawing_lists.iter().position(|list| list.names == self.settings.drawing_names);
        ui.set_drawing_active(last.map_or(-1, |index| index as i32));
        ui.set_drawing_title(last.map_or("", |index| self.settings.drawing_lists[index].title.as_str()).into());
        self.refresh_drawing_lists(ui);
        let backgrounds: Vec<_> = Background::PAPERS.into_iter().map(|background| BackgroundCard {
            title: background.label().into(),
            preview: as_image(self.renderer.paper(background, None, 240)),
        }).collect();
        ui.set_backgrounds(ModelRc::new(VecModel::from(backgrounds)));
        ui.set_pages(ModelRc::from(self.thumbnails.clone()));
        self.refresh_document(ui);
    }

    fn refresh_settings(&self, ui: &TbiWan) {
        let rows: Vec<_> = self.settings.order.iter().map(|&id| ToolbarPreference {
            id, enabled: !self.settings.hidden.contains(&id),
        }).collect();
        let visible: Vec<_> = rows.iter().filter(|row| row.enabled).map(|row| row.id).collect();
        let colors_at = visible.iter().position(|&id| matches!(id, 10 | 11))
            .or_else(|| visible.iter().position(|&id| (12..=19).contains(&id)))
            .unwrap_or(visible.len());
        ui.set_color_slot(colors_at as i32);
        ui.set_toolbar(ModelRc::new(VecModel::from(visible)));
        ui.set_toolbar_preferences(ModelRc::new(VecModel::from(rows)));
        ui.set_smooth_ink(self.settings.smooth_ink);
        ui.set_pages_on_open(self.settings.pages_on_open);
        ui.set_palette_factor(self.settings.palette_size as f32 / 100.0);
        ui.set_grid_step(self.settings.grid_step as f32);
        ui.set_hatch_spacing(self.settings.hatch_spacing as f32);
        self.renderer.hatch_spacing.set(self.settings.hatch_spacing as usize);
        let [r,g,b] = self.settings.grid_color;
        ui.set_grid_color(slint::Color::from_rgb_u8(r,g,b));
        ui.set_recognize_shapes(self.settings.recognize_shapes);
        self.renderer.grid_settings.set((self.settings.grid_step as usize, self.settings.grid_color));
    }

    fn ink_color(&self) -> [u8; 3] { self.settings.colors[self.color] }

    fn parse_color(value: &str) -> Option<[u8; 3]> {
        let hex = value.trim().trim_start_matches('#');
        if hex.len() != 6 { return None; }
        let rgb = u32::from_str_radix(hex, 16).ok()?;
        Some([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
    }

    fn refresh_colors(&self, ui: &TbiWan) {
        let rows = self.settings.colors.iter().map(|&[r, g, b]| Swatch {
            name: format!("#{r:02X}{g:02X}{b:02X}").into(),
            ink: slint::Color::from_rgb_u8(r, g, b),
        }).collect::<Vec<_>>();
        ui.set_colors(ModelRc::new(VecModel::from(rows)));
        ui.set_active_color(self.color as i32);
        let count = self.settings.colors.len();
        let index = match self.shape_fill {
            None => count + 1,
            Some(color) => self.settings.colors.iter().position(|&entry| entry == color).unwrap_or(count),
        };
        ui.set_active_fill(index as i32);
        ui.set_active_hatch(self.settings.hatch as i32);
    }

    fn edit_color(&mut self, action: i32, index: i32, value: &str, ui: &TbiWan) {
        let index = index as usize;
        let color = Self::parse_color(value);
        let colors = &mut self.settings.colors;
        match (action, color) {
            (0, Some(color)) if index < colors.len() => colors[index] = color,
            (1, Some(color)) if colors.len() < settings::MAX_COLORS => {
                colors.push(color);
                self.color = colors.len() - 1;
            }
            (2, _) if index < colors.len() && colors.len() > 1 => {
                colors.remove(index);
                if self.color > index { self.color -= 1; }
                self.color = self.color.min(colors.len() - 1);
            }
            (3, _) => {
                *colors = COLORS.to_vec();
                self.color = self.color.min(colors.len() - 1);
            }
            _ => {
                ui.set_settings_error("Saisir une couleur au format #RRGGBB.".into());
                return;
            }
        }
        self.refresh_colors(ui);
        self.refresh_text_entry(ui);
    }

    fn edit_settings(&mut self, action: i32, value: i32, ui: &TbiWan) {
        match action {
            4 => {
                self.settings.dock_right = value != 0;
                ui.set_dock_right(self.settings.dock_right);
            }
            5 => {
                self.settings.smooth_ink = value != 0;
                self.renderer.smooth_ink.set(self.settings.smooth_ink);
                self.refresh_document(ui);
            }
            6 => self.settings.pages_on_open = value != 0,
            8 => self.settings.palette_size = value.clamp(85, 130),
            9 => {
                self.settings.grid_step = value.clamp(12, 150);
                self.renderer.grid_settings.set((self.settings.grid_step as usize, self.settings.grid_color));
                self.refresh_document(ui);
            }
            10 => self.settings.recognize_shapes = value != 0,
            11 => {
                self.settings.hatch_spacing = value.clamp(12, 96);
                self.renderer.hatch_spacing.set(self.settings.hatch_spacing as usize);
                self.refresh_document(ui);
            }
            _ => self.settings.edit(action, value as usize),
        }
        self.refresh_settings(ui);
        if let Err(message) = self.settings.save() {
            ui.set_settings_error(message.into());
        } else {
            ui.set_settings_error("".into());
        }
    }

    fn read_activity_appearance(ui: &TbiWan, label: String) -> ActivityAppearance {
        let rgb = |color: slint::Color| [color.red(), color.green(), color.blue()];
        ActivityAppearance { label, size: ui.get_activity_size().clamp(8.0, 96.0),
            ink: rgb(ui.get_activity_ink()), fill: rgb(ui.get_activity_fill()), bold: ui.get_activity_bold() }
    }

    fn activity_panel(&mut self, section: i32, ui: &TbiWan) {
        self.editing_activity = None;
        let (label, fill) = match section {
            3 => ("Ouvrir la page", [240, 246, 254]),
            5 => ("Révéler", [240, 246, 254]),
            _ => ("", [233, 247, 241]),
        };
        ui.set_activity_label(label.into());
        ui.set_activity_size(22.0);
        ui.set_activity_ink(slint::Color::from_rgb_u8(26, 51, 76));
        ui.set_activity_fill(slint::Color::from_rgb_u8(fill[0], fill[1], fill[2]));
        ui.set_activity_bold(true);
        ui.set_classroom_feedback("".into());
        ui.set_classroom_section(section);
        ui.set_classroom_open(true);
    }

    fn edit_activity(&mut self, index: usize, ui: &TbiWan) {
        let Item::Panel { activity: Some(activity), appearance, color, .. } = self.page().items[index].unrotated() else { return };
        let (r, g, b) = (color[0], color[1], color[2]);
        let fill = slint::Color::from_rgb_u8(r, g, b);
        let mut style = ActivityAppearance { label: activity.label().to_owned(), size: 22.0,
            ink: [26, 51, 76], fill: [fill.red(), fill.green(), fill.blue()], bold: true };
        if let Some(appearance) = appearance { style = appearance.clone(); }
        ui.set_activity_label(style.label.into());
        ui.set_activity_size(style.size);
        ui.set_activity_bold(style.bold);
        ui.set_activity_ink(slint::Color::from_rgb_u8(style.ink[0], style.ink[1], style.ink[2]));
        ui.set_activity_fill(slint::Color::from_rgb_u8(style.fill[0], style.fill[1], style.fill[2]));
        ui.set_classroom_feedback("".into());
        ui.set_classroom_section(6);
        ui.set_classroom_open(true);
        self.editing_activity = Some(index);
    }

    fn save_activity_appearance(&mut self, ui: &TbiWan) {
        let Some(index) = self.editing_activity.take() else { return };
        let label = ui.get_activity_label().trim().chars().take(160).collect();
        let style = Self::read_activity_appearance(ui, label);
        let before = self.tab.current.clone();
        if let Some(item) = self.page_mut().items_mut().get_mut(index) {
            if let Item::Panel { activity: Some(_), appearance, .. } = item.unrotated_mut() {
                *appearance = Some(style);
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
        }
        ui.set_classroom_open(false);
    }

    fn prepare_activity(&mut self, action: i32, ui: &TbiWan) {
        self.select_tool(0, ui);
        let activity = match action {
            13 => Activity::Reveal,
            14 => {
                let target = ui.get_activity_target();
                if target < 1 || target as usize > self.tab.current.document.pages.len() {
                    return ui.set_classroom_feedback("Choisir une page de destination.".into());
                }
                let index = (target - 1) as usize;
                let key = self.tab.current.document.pages[index].key.unwrap_or_else(|| {
                    use std::hash::{BuildHasher, Hasher};
                    let mut key = std::collections::hash_map::RandomState::new().build_hasher().finish() | 1;
                    while self.tab.current.document.pages.iter().any(|page| page.key == Some(key)) {
                        key = key.wrapping_add(2);
                    }
                    self.pending_link_target = Some(index);
                    key
                });
                Activity::PageLink { target: key }
            }
            15 => {
                let path = match files::pick(ui.window(), Picker::InsertMedia, "") {
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(error) => return notice(ui, &error, true),
                };
                match media::read(&path) {
                    Ok(activity) => activity,
                    Err(error) => return notice(ui, &error, true),
                }
            }
            16 | 17 => {
                let label: String = ui.get_activity_label().trim().chars().take(90).collect();
                if label.is_empty() {
                    return ui.set_classroom_feedback("Donner un libellé à la carte ou au conteneur.".into());
                }
                let pair = ui.get_activity_pair().clamp(1, 99) as u32;
                if action == 16 { Activity::Card { pair, label } } else { Activity::Container { pair, label } }
            }
            _ => return,
        };
        let edited = ui.get_classroom_open() && matches!(ui.get_classroom_section(), 3..=5) && action != 15;
        let label = if edited { ui.get_activity_label().trim().chars().take(160).collect() }
            else { activity.label().to_owned() };
        let style = if edited { Self::read_activity_appearance(ui, label) } else {
            ActivityAppearance { label, size: 22.0, ink: [26, 51, 76], fill: [240, 246, 254], bold: true }
        };
        self.pending_activity = Some((activity, style));
        ui.set_placing_activity(true);
        ui.set_classroom_open(false);
        notice(ui, "Tracer le rectangle de l’objet sur la page.", false);
    }

    fn open_media(&mut self, index: usize, format: media::Format, name: &str, data: &str, ui: &TbiWan) {
        let Some(item) = self.page().items.get(index) else { return };
        let area = self.bounds(item);
        self.close_media(ui);
        match media::Player::open(ui.window(), format, data) {
            Ok(player) => {
                if self.classroom.slideshow.running() {
                    self.classroom.slideshow.toggle(Instant::now());
                }
                self.media_player = Some(player);
                self.media_area = Some(area);
                self.sync_media_area(ui);
                self.media_opened = Some(Instant::now());
                ui.set_media_title(name.into());
                ui.set_media_video(format.video());
                ui.set_media_ready(false);
                ui.set_media_playing(false);
                ui.set_media_status("Ouverture du média…".into());
                ui.set_media_open(true);
            }
            Err(error) => notice(ui, &error, true),
        }
    }

    fn media_action(&mut self, action: i32, ui: &TbiWan) {
        if action == 3 {
            self.close_media(ui);
        } else if let Some(player) = &self.media_player && let Err(error) = player.action(action) {
            ui.set_media_status(error.into());
        }
    }

    fn camera_action(&mut self, action: i32, index: i32, ui: &TbiWan) {
        match action {
            0 if ui.get_camera_open() && !ui.get_camera_book() => self.camera_action(3, 0, ui),
            0 | 1 => {
                self.accept_inline_text(ui);
                if self.dialog.is_some() || ui.get_projecting() { return; }
                if ui.get_camera_book() { self.camera_action(3, 0, ui); }
                #[cfg(windows)] {
                    self.camera = None;
                    ui.set_camera_strength(self.settings.camera_strength.min(100) as f32);
                    self.camera_frame = None;
                    ui.set_camera_image(Image::default());
                    ui.set_camera_open(true);
                    ui.set_camera_paused(false);
                    ui.set_camera_notice("Ouverture de la caméra…".into());
                    match visualizer::camera::Feed::start(index.max(0) as usize, ui.get_camera_cahier()) {
                        Ok(feed) => {
                            feed.strength.store(self.settings.camera_strength.min(100), std::sync::atomic::Ordering::Relaxed);
                            self.camera = Some(feed);
                        }
                        Err(error) => ui.set_camera_notice(error.into()),
                    }
                }
                #[cfg(not(windows))]
                notice(ui, "Le visualiseur est disponible sous Windows.", true);
            }
            2 => {
                ui.set_camera_cahier(!ui.get_camera_cahier());
                #[cfg(windows)]
                if let Some(feed) = &self.camera {
                    feed.cahier.store(ui.get_camera_cahier(), std::sync::atomic::Ordering::Relaxed);
                }
            }
            3 => {
                if ui.get_camera_fullscreen() { self.camera_action(5, 0, ui); }
                self.book_job = None;
                self.book_prefetch = None;
                ui.set_camera_book(false);
                ui.set_book_busy(false);
                #[cfg(windows)] { self.camera = None; }
                self.camera_frame = None;
                ui.set_camera_image(Image::default());
                ui.set_camera_open(false);
                ui.set_camera_paused(false);
                ui.set_camera_draw_mask(false);
                ui.set_camera_mask(false);
                ui.set_camera_trace(false);
                ui.set_camera_insert_region(false);
            }
            4 => {
                let paused = !ui.get_camera_paused();
                ui.set_camera_paused(paused);
                #[cfg(windows)]
                if let Some(feed) = &self.camera { feed.set_paused(paused); }
            }
            5 => {
                let fullscreen = !ui.get_camera_fullscreen();
                ui.set_camera_fullscreen(fullscreen);
                self.present_camera(ui);
                ui.window().with_winit_window(|native| {
                    use slint::winit_030::winit::window::Fullscreen;
                    native.set_fullscreen(fullscreen.then(|| Fullscreen::Borderless(native.current_monitor())));
                });
            }
            6 => self.camera_dirty = true,
            7 => {
                self.settings.camera_strength = index.clamp(0, 100) as u8;
                #[cfg(windows)]
                if let Some(feed) = &self.camera {
                    feed.strength.store(self.settings.camera_strength, std::sync::atomic::Ordering::Relaxed);
                }
            }
            8 => self.persist_preferences(ui),
            _ => {}
        }
    }

    fn sync_books(&self, ui: &TbiWan) {
        let titles = self.settings.books.iter().map(|book| slint::SharedString::from(book.name.as_str())).collect::<Vec<_>>();
        ui.set_book_titles(ModelRc::new(VecModel::from(titles)));
        ui.set_book_index(if self.settings.books.is_empty() { -1 } else { self.book_index as i32 });
    }

    fn load_book_page(&mut self, page: u32, ui: &TbiWan) {
        let Some(book) = self.settings.books.get(self.book_index) else {
            ui.set_camera_notice("Ajoutez un livre PDF pour commencer.".into());
            return;
        };
        let count = u32::try_from(ui.get_book_pages()).ok().filter(|&count| count > 0);
        self.camera_frame = None;
        ui.set_camera_draw_mask(false);
        ui.set_camera_mask(false);
        ui.set_camera_trace(false);
        ui.set_camera_insert_region(false);
        if count.is_none() {
            ui.set_camera_image(Image::default());
            ui.set_camera_notice("Chargement de la page…".into());
        } else {
            ui.set_camera_notice("".into());
        }
        ui.set_book_busy(true);
        let prefetched = self.book_prefetch.take()
            .filter(|(index, _)| Some(*index) == count.map(|count| page.clamp(1, count)));
        let render = match prefetched {
            Some((_, job)) => Ok(job),
            None => render_book_in_background(book.path.clone(), page, count),
        };
        match render {
            Ok(job) => self.book_job = Some(job),
            Err(error) => {
                ui.set_camera_notice(error.to_string().into());
                ui.set_book_busy(false);
            }
        }
    }

    fn book_action(&mut self, action: i32, index: i32, name: &str, ui: &TbiWan) {
        match action {
            0 if ui.get_camera_book() => self.camera_action(3, 0, ui),
            0 => {
                self.accept_inline_text(ui);
                if self.dialog.is_some() || ui.get_projecting() { return; }
                self.camera_action(3, 0, ui);
                ui.set_camera_book(true);
                ui.set_camera_open(true);
                ui.set_book_pages(0);
                self.sync_books(ui);
                let page = self.settings.books.get(self.book_index).map_or(1, |book| book.page);
                self.load_book_page(page, ui);
            }
            1 if !ui.get_book_busy() => {
                match files::pick(ui.window(), Picker::ImportPdf, "") {
                    Ok(Some(path)) => {
                        self.book_index = self.settings.books.iter().position(|book| book.path == path).unwrap_or_else(|| {
                            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                            self.settings.books.push(settings::Book { name, path, page: 1 });
                            self.settings.books.len() - 1
                        });
                        ui.set_book_pages(0);
                        self.persist_preferences(ui);
                        self.sync_books(ui);
                        self.load_book_page(self.settings.books[self.book_index].page, ui);
                    }
                    Ok(None) => {}
                    Err(error) => ui.set_camera_notice(error.into()),
                }
            }
            2 if !ui.get_book_busy() && index >= 0 => {
                if let Some(book) = self.settings.books.get(index as usize) {
                    self.book_index = index as usize;
                    ui.set_book_index(index);
                    ui.set_book_pages(0);
                    self.load_book_page(book.page, ui);
                }
            }
            3 if !ui.get_book_busy() && ui.get_book_pages() > 0 => {
                let current = ui.get_book_page();
                let page = (current + index).clamp(1, ui.get_book_pages());
                if (page != current && index != 0) || self.camera_frame.is_none() {
                    self.load_book_page(page as u32, ui);
                }
            }
            5 if !ui.get_book_busy() && ui.get_book_pages() > 0 => {
                if let Some(page) = (index > 0).then_some(index).or_else(|| name.trim().parse().ok()) {
                    let page = page.clamp(1, ui.get_book_pages());
                    if page != ui.get_book_page() || self.camera_frame.is_none() {
                        self.load_book_page(page as u32, ui);
                    }
                }
            }
            4 if !name.trim().is_empty() => {
                if let Some(book) = self.settings.books.get_mut(self.book_index) {
                    book.name = name.trim().chars().take(120).collect();
                    self.persist_preferences(ui);
                    self.sync_books(ui);
                }
            }
            _ => {}
        }
    }

    fn poll_camera(&mut self, ui: &TbiWan) {
        let refresh = std::mem::take(&mut self.camera_dirty);
        if refresh && (ui.get_camera_book() || ui.get_camera_paused()) { self.present_camera(ui); }
        if let Some(job) = &self.book_job {
            use std::sync::mpsc::TryRecvError;
            let result = match job.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("Le rendu PDF s’est interrompu.".into()),
            };
            self.book_job = None;
            ui.set_book_busy(false);
            match result {
                Ok((frame, page, count)) => {
                    ui.set_book_page(page as i32);
                    ui.set_book_pages(count as i32);
                    ui.set_camera_notice("".into());
                    if let Some(book) = self.settings.books.get_mut(self.book_index) {
                        book.page = page;
                        self.book_prefetch = (page < count).then(|| {
                            render_book_in_background(book.path.clone(), page + 1, Some(count))
                                .ok().map(|job| (page + 1, job))
                        }).flatten();
                        self.persist_preferences(ui);
                    }
                    self.camera_frame = Some(frame);
                    self.present_camera(ui);
                }
                Err(error) => {
                    ui.set_camera_image(Image::default());
                    ui.set_camera_notice(error.into());
                }
            }
        }
        #[cfg(windows)] {
            let Some(feed) = &self.camera else { return };
            while let Ok(status) = feed.status.try_recv() {
                match status {
                    Ok(devices) => {
                        ui.set_camera_notice(if devices.is_empty() { "Aucune caméra détectée".into() } else { "En attente de l’image…".into() });
                        ui.set_camera_devices(ModelRc::new(VecModel::from(devices.into_iter().map(slint::SharedString::from).collect::<Vec<_>>())));
                    }
                    Err(error) => ui.set_camera_notice(format!("Caméra indisponible. {error}").into()),
                }
            }
            if ui.get_camera_paused() { return; }
            let Some(frame) = feed.frame.lock().ok().and_then(|mut slot| slot.take()) else {
                if refresh { self.present_camera(ui); }
                return;
            };
            ui.set_camera_notice("".into());
            self.camera_frame = Some(frame);
            self.present_camera(ui);
        }
    }

    fn present_camera(&self, ui: &TbiWan) {
        let Some(frame) = &self.camera_frame else { return };
        let (width, height) = frame.dimensions();
        // Slint scales the live texture. Keep the CPU filter for static PDF pages.
        let scale = if ui.get_camera_book() { (3200.0 / width.max(height) as f32).min(1.0) } else { 1.0 };
        let preview_width = (width as f32 * scale).max(1.0) as u32;
        let preview_height = (height as f32 * scale).max(1.0) as u32;
        // Keep the PDF downsampling filter. Live frames go straight to the display buffer.
        let source = if scale < 1.0 && ui.get_camera_book() {
            std::borrow::Cow::Owned(image::imageops::resize(frame, preview_width,
                preview_height, image::imageops::FilterType::Triangle))
        } else { std::borrow::Cow::Borrowed(frame) };
        let (width, height) = (preview_width, preview_height);
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(source.as_raw(), width, height);
        if ui.get_camera_mask() {
            let [l,t,r,b] = visualizer::region(ui.get_camera_left(), ui.get_camera_top(), ui.get_camera_right(), ui.get_camera_bottom());
            let left = (l * width as f32).floor() as usize;
            let right = (r * width as f32).ceil() as usize;
            let top = (t * height as f32).floor() as usize;
            let bottom = (b * height as f32).ceil() as usize;
            let white = Rgb8Pixel::new(255,255,255);
            for (y, row) in buffer.make_mut_slice().chunks_exact_mut(width as usize).enumerate() {
                if y < top || y >= bottom { row.fill(white); }
                else { row[..left].fill(white); row[right..].fill(white); }
            }
        }
        ui.set_camera_image(Image::from_rgb8(buffer));
    }

    fn camera_capture(&mut self, insert: bool, area: visualizer::Region, ui: &TbiWan) {
        let Some(frame) = &self.camera_frame else { return };
        let result = visualizer::capture(frame, area).and_then(|bytes| {
            if insert {
                let item = self.image_item(bytes, None)?;
                let before = self.tab.current.clone();
                self.camera_action(3, 0, ui);
                self.select_tool(0, ui);
                self.selected = Some(self.page().items.len());
                self.page_mut().items_mut().push(item);
                self.record(before, ui);
                self.refresh_page(ui, false);
            } else {
                #[cfg(all(windows, not(test)))]
                files::copy_image(ui.window(), &bytes)?;
            }
            Ok(())
        });
        if let Err(error) = result { ui.set_camera_notice(error.into()); }
    }

    fn close_media(&mut self, ui: &TbiWan) {
        self.media_player = None;
        self.media_area = None;
        self.media_opened = None;
        ui.set_media_open(false);
    }

    fn sync_media_area(&self, ui: &TbiWan) {
        let Some([a, b]) = self.media_area else { return };
        let a = a - self.view.origin;
        let b = b - self.view.origin;
        ui.set_media_left(a.x / self.view.extent.x);
        ui.set_media_top(a.y / self.view.extent.y);
        ui.set_media_right(b.x / self.view.extent.x);
        ui.set_media_bottom(b.y / self.view.extent.y);
    }

    fn media_tick(&self, ui: &TbiWan, now: Instant) {
        let Some(player) = &self.media_player else { return };
        self.sync_media_area(ui);
        let scale = ui.window().scale_factor();
        let pixels = |length: f32| (length * scale).round() as i32;
        if ui.get_media_hidden() { player.bounds(0, 0, 0, 0); }
        else {
            player.bounds(pixels(ui.get_media_x()), pixels(ui.get_media_y()),
                pixels(ui.get_media_w()), pixels(ui.get_media_h()));
        }
        let ready = player.ready();
        if ready && !ui.get_media_ready() {
            ui.set_media_ready(true);
            ui.set_media_status(player.action(0).err().unwrap_or_default().into());
        } else if !ready && !ui.get_media_ready()
            && self.media_opened.is_some_and(|start| now.saturating_duration_since(start) >= Duration::from_secs(8)) {
            ui.set_media_status("Ce fichier ou son codec n’a pas pu être chargé.".into());
        }
        let playing = player.playing();
        if ui.get_media_playing() != playing { ui.set_media_playing(playing); }
    }

    fn activate_activity(&mut self, at: Point, ui: &TbiWan) {
        let items = &self.page().items;
        let hit = |item: &Item, point| item.hit(point, |text, size| self.renderer.text_width(text, size));
        let index = self.associations.iter().rev().find_map(|(&index, &shift)| {
            hit(&items[index], at - shift).then_some(index)
        }).or_else(|| items.iter().enumerate().rev().find_map(|(index, item)| {
            (!self.associations.contains_key(&index) && hit(item, at)).then_some(index)
        }));
        let Some(index) = index else { return };
        let activity = items[index].activity().cloned();
        match activity {
            Some(Activity::Reveal) => {
                if !self.revealed.remove(&index) { self.revealed.insert(index); }
                self.refresh_ink(ui);
            }
            Some(Activity::PageLink { target }) => {
                if let Some(page) = self.tab.current.document.pages.iter().position(|page| page.key == Some(target)) {
                    self.classroom.slideshow = classroom::Slideshow::default();
                    self.select_page(page as i32, ui);
                } else {
                    notice(ui, "La page liée n’existe plus.", true);
                }
            }
            Some(Activity::Media { ext, name, data }) => self.open_media(index, ext, &name, &data, ui),
            Some(Activity::Card { label, .. }) => {
                let label = match items[index].unrotated() {
                    Item::Panel { appearance: Some(style), .. } if !style.label.is_empty() => &style.label,
                    _ => &label,
                };
                let message = format!("« {label} » sélectionné. Choisir un conteneur.");
                self.association_selected = Some(index);
                notice(ui, &message, false);
            }
            Some(Activity::Container { pair, .. }) => {
                let Some(card) = self.association_selected else {
                    return notice(ui, "Sélectionner d’abord une carte.", false);
                };
                if !matches!(items[card].activity(), Some(Activity::Card { pair: key, .. }) if *key == pair) {
                    return notice(ui, "Essaie un autre conteneur.", true);
                }
                let [a, b] = self.bounds(&items[card]);
                let [c, d] = self.bounds(&items[index]);
                let shift = p((c.x + d.x - a.x - b.x) * 0.5, (c.y + d.y - a.y - b.y) * 0.5);
                self.associations.insert(card, shift);
                self.association_selected = None;
                self.refresh_ink(ui);
                notice(ui, "Association correcte.", false);
            }
            None => {
                if let Some((_, placement)) = self.page().items[index].raster_geometry()
                    && let Some(data) = placement.video_mp4 {
                    self.open_media(index, media::Format::Mp4, "Vidéo Flipchart", &data, ui);
                }
            }
        }
    }

    fn refresh_layers(&self, ui: &TbiWan) {
        if !ui.get_layers_open() { return; }
        let rows = self.page().items.iter().enumerate().rev().map(|(index, item)| {
            let label = if let Some(activity) = item.activity() {
                activity.label().into()
            } else {
                match item.unrotated() {
                    Item::Text { text, .. } => text.lines().next().unwrap_or("").chars().take(35).collect::<String>().into(),
                    Item::Stroke { .. } => "Tracé".into(),
                    Item::Raster { .. } => "Image".into(),
                    Item::Collection { .. } => "Groupe".into(),
                    Item::Table { .. } => "Tableau".into(),
                    _ => "Forme".into(),
                }
            };
            LayerCard { index: index as i32, title: label, locked: item.locked(), selected: self.selected == Some(index) }
        }).collect::<Vec<_>>();
        ui.set_layers(ModelRc::new(VecModel::from(rows)));
    }

    fn pick_layer(&mut self, index: i32, ui: &TbiWan) {
        if !(0..self.page().items.len() as i32).contains(&index) { return; }
        self.select_tool(0, ui);
        self.selected = Some(index as usize);
        self.refresh_selection(ui);
    }

    fn move_layer(&mut self, from: i32, to: i32, ui: &TbiWan) {
        if self.dialog.is_some() || from == to { return; }
        self.abort(ui);
        let (from, to) = (from as usize, to as usize);
        let items = &self.page().items;
        if to >= items.len() || items.get(from).is_none_or(Item::locked) { return; }
        let before = self.tab.current.clone();
        let items = self.page_mut().items_mut();
        let item = items.remove(from);
        items.insert(to, item);
        let remap = |index| match index {
            i if i == from => to,
            i if from < i && i <= to => i - 1,
            i if to <= i && i < from => i + 1,
            i => i,
        };
        self.revealed = self.revealed.drain().map(remap).collect();
        self.associations = std::mem::take(&mut self.associations).into_iter()
            .map(|(index, offset)| (remap(index), offset)).collect();
        self.association_selected = self.association_selected.map(remap);
        self.editing_activity = self.editing_activity.map(remap);
        self.multiple.clear();
        self.multi_frame = None;
        self.select_tool(0, ui);
        self.selected = Some(to);
        self.record(before, ui);
        self.refresh_page(ui, false);
    }

    fn classroom_action(&mut self, action: i32, ui: &TbiWan) {
        let now = Instant::now();
        match action {
            0 => {
                let first = ui.get_slide_first();
                let last = ui.get_slide_last();
                let count = self.tab.current.document.pages.len() as i32;
                if first < 1 || last < first || last > count {
                    return ui.set_classroom_feedback(format!("Plage invalide. Choisir de 1 à {count}.").into());
                }
                self.accept_inline_text(ui);
                self.abort(ui);
                self.classroom.slideshow.start(now, (first - 1) as usize, (last - 1) as usize,
                    ui.get_slide_seconds().clamp(1, 3600) as u64, ui.get_slide_repeat());
                self.select_page(first - 1, ui);
                self.project(true, ui);
            }
            1 => self.classroom.slideshow.toggle(now),
            2 => self.project(false, ui),
            3 => {
                self.accept_inline_text(ui);
                self.abort(ui);
                self.project(!ui.get_projecting(), ui);
            }
            4 => self.classroom.stopwatch.toggle(now),
            5 => self.classroom.stopwatch = classroom::Stopwatch::default(),
            6 if self.wheel_spin.is_none() => {
                if let Some((names, winner)) = self.classroom.drawing.spin(ui.get_drawing_names().as_str()) {
                    self.wheel_spin = Some(classroom::WheelSpin::new(self.renderer.draw_wheel(&names),
                        names[winner].clone(), winner, names.len(), now));
                    ui.set_wheel_running(true);
                    ui.set_drawing_result("".into());
                    ui.set_drawing_feedback("".into());
                    self.wheel_tick(ui);
                } else {
                    ui.set_drawing_feedback("Aucun prénom à tirer. Ajoute des prénoms ou relance la série.".into());
                }
            }
            7 => {
                self.classroom.drawing.reset();
                self.wheel_spin = None;
                ui.set_wheel_running(false);
                ui.set_drawing_result("".into());
                ui.set_drawing_feedback("".into());
                self.preview_wheel(ui);
            }
            18 => {
                let names = classroom::saved_names(ui.get_drawing_names().as_str());
                let title: String = ui.get_drawing_title().trim().chars().take(40).collect();
                if title.is_empty() || names.is_empty() {
                    return ui.set_drawing_feedback("Indiquez le nom de la liste et au moins un prénom.".into());
                }
                let active = usize::try_from(ui.get_drawing_active()).ok()
                    .filter(|&index| index < self.settings.drawing_lists.len());
                let same_title = self.settings.drawing_lists.iter().position(|list| list.title.eq_ignore_ascii_case(&title));
                if same_title.is_some() && same_title != active {
                    return ui.set_drawing_feedback("Ce nom de liste est déjà utilisé.".into());
                }
                let index = active;
                let list = classroom::DrawingList { title, names: names.clone() };
                let before = self.settings.drawing_lists.clone();
                let previous = std::mem::replace(&mut self.settings.drawing_names, names);
                if let Some(index) = index { self.settings.drawing_lists[index] = list; }
                else { self.settings.drawing_lists.push(list); }
                #[cfg(not(test))]
                if let Err(error) = self.settings.save() {
                    self.settings.drawing_lists = before;
                    self.settings.drawing_names = previous;
                    ui.set_drawing_feedback(error.into());
                    return;
                }
                #[cfg(test)]
                let _ = (before, previous);
                ui.set_drawing_active(index.unwrap_or(self.settings.drawing_lists.len() - 1) as i32);
                ui.set_drawing_title(self.settings.drawing_lists[ui.get_drawing_active() as usize].title.as_str().into());
                self.refresh_drawing_lists(ui);
                ui.set_drawing_feedback("Liste enregistrée.".into());
            }
            19 if self.wheel_spin.is_none() => self.preview_wheel(ui),
            26 if self.wheel_spin.is_none() => {
                ui.set_drawing_active(-1);
                ui.set_drawing_title("".into());
                ui.set_drawing_names("".into());
                self.classroom_action(7, ui);
            }
            21 if ui.get_projecting() => {
                if let Some(first) = self.classroom.slideshow.restart(now) { self.select_page(first as i32, ui); }
            }
            8 | 9 if ui.get_projecting() => {
                let current = self.tab.current.page;
                let next = self.classroom.slideshow.nudge(current, action == 9, now).unwrap_or_else(|| {
                    if action == 9 { (current + 1).min(self.tab.current.document.pages.len() - 1) }
                    else { current.saturating_sub(1) }
                });
                self.select_page(next as i32, ui);
            }
            10..=12 if ui.get_projecting() => {
                self.projection_zoom = match action {
                    10 => (self.projection_zoom / 1.25).max(1.0),
                    11 => (self.projection_zoom * 1.25).min(4.0),
                    _ => 1.0,
                };
                self.fit_board(ui);
            }
            13..=17 => self.prepare_activity(action, ui),
            22..=24 => self.activity_panel(action - 19, ui),
            25 => self.save_activity_appearance(ui),
            20 => {
                self.accept_inline_text(ui);
                ui.set_layers_open(!ui.get_layers_open());
                self.refresh_layers(ui);
            }
            _ => {}
        }
        self.refresh_classroom(ui, now);
    }

    fn project(&mut self, enabled: bool, ui: &TbiWan) {
        ui.set_projecting(enabled);
        self.revealed.clear();
        self.associations.clear();
        self.association_selected = None;
        self.pending_activity = None;
        self.pending_link_target = None;
        ui.set_placing_activity(false);
        self.close_media(ui);
        ui.set_classroom_open(false);
        ui.set_classroom_feedback("".into());
        ui.set_palette_menu(0);
        ui.set_presentation_mode(0);
        self.selected = None;
        self.multiple.clear();
        self.multi_frame = None;
        if !enabled {
            self.classroom.slideshow = classroom::Slideshow::default();
            self.projection_zoom = 1.0;
        }
        self.fit_board(ui);
    }

    fn refresh_classroom(&self, ui: &TbiWan, now: Instant) {
        let watch = &self.classroom.stopwatch;
        ui.set_stopwatch_running(watch.running());
        if ui.get_classroom_open() {
            ui.set_stopwatch_display(classroom::time_label(watch.elapsed(now).as_secs()).into());
        }
        let slides = &self.classroom.slideshow;
        ui.set_slide_active(slides.active());
        ui.set_slide_finished(slides.finished());
        ui.set_slide_running(slides.running());
        if ui.get_projecting() {
            let time = slides.remaining(now).as_secs_f32().ceil() as u64;
            ui.set_slide_remaining(classroom::time_label(time).into());
            ui.set_projection_scale((self.projection_zoom * 100.0).round() as i32);
        }
    }

    fn refresh_drawing_lists(&self, ui: &TbiWan) {
        ui.set_drawing_lists(ModelRc::new(VecModel::from(self.settings.drawing_lists.iter()
            .map(|list| slint::SharedString::from(list.title.as_str())).collect::<Vec<_>>())));
    }

    fn load_drawing_list(&mut self, index: i32, ui: &TbiWan) {
        if self.wheel_spin.is_some() { return; }
        if let Some(list) = self.settings.drawing_lists.get(index as usize) {
            ui.set_drawing_active(index);
            ui.set_drawing_title(list.title.as_str().into());
            ui.set_drawing_names(list.names.as_str().into());
            self.classroom_action(7, ui);
        }
    }

    fn preview_wheel(&self, ui: &TbiWan) {
        let names = classroom::saved_names(ui.get_drawing_names().as_str());
        let names: Vec<_> = names.lines().map(str::to_owned).collect();
        ui.set_wheel_image(as_image(self.renderer.draw_wheel(&names)));
    }

    fn wheel_tick(&mut self, ui: &TbiWan) {
        let Some(spin) = &self.wheel_spin else { return };
        let (angle, done) = spin.frame(Instant::now());
        if ui.get_classroom_open() && ui.get_classroom_section() == 1 {
            ui.set_wheel_image(as_image(render::turn_wheel(&spin.art, angle)));
        }
        if done {
            ui.set_drawing_result(spin.result.as_str().into());
            ui.set_wheel_running(false);
            self.wheel_spin = None;
        }
    }

    fn classroom_tick(&mut self, ui: &TbiWan) {
        let now = Instant::now();
        if let Some(page) = self.classroom.slideshow.advance(self.tab.current.page, now) {
            self.select_page(page as i32, ui);
        }
        if ui.get_projecting() || ui.get_classroom_open() {
            self.refresh_classroom(ui, now);
        }
        self.media_tick(ui, now);
    }

    fn refresh_countdown(&self, ui: &TbiWan) {
        ui.set_timer_display(self.countdown.display().into());
        ui.set_timer_running(self.countdown.running());
        ui.set_timer_ended(self.countdown.ended());
    }

    fn mark_time(&mut self, action: i32, ui: &TbiWan) {
        let was_ended = self.countdown.ended();
        let result = match action {
            0 => self.countdown.toggle(&ui.get_timer_input(), Instant::now()),
            1 => self.countdown.reset(&ui.get_timer_input()),
            _ => { self.countdown.tick(Instant::now()); Ok(()) }
        };
        if action < 2 { ui.set_timer_error(result.err().unwrap_or("").into()); }
        self.refresh_countdown(ui);
        if self.countdown.ended() && !was_ended { ui.set_timer_open(true); }
    }

    fn instrument_card(&self, index: usize) -> InstrumentCard {
        let instrument = &self.instruments[index];
        let tool = instrument.tool;
        let [drag, rotate, close, adjust, circle, resize, trace] = tool.controls();
        InstrumentCard { image: instrument.preview.clone(), name: tool.kind.name().into(), index: index as i32,
            compass: tool.kind == InstrumentKind::Compass,
            x: tool.position.x + instrument.offset.x, y: tool.position.y + instrument.offset.y,
            width: instrument.size.x, height: instrument.size.y,
            drag_x: drag.x, drag_y: drag.y, rotate_x: rotate.x, rotate_y: rotate.y,
            close_x: close.x, close_y: close.y, adjust_x: adjust.x, adjust_y: adjust.y, trace_x: trace.x, trace_y: trace.y,
            resize_x: resize.x, resize_y: resize.y, circle_x: circle.x, circle_y: circle.y }
    }

    fn refresh_instruments(&self) {
        self.instrument_cards.set_vec((0..self.instruments.len()).map(|index| self.instrument_card(index)).collect::<Vec<_>>());
    }

    fn toggle_instrument(&mut self, kind: InstrumentKind, ui: &TbiWan) {
        self.abort(ui);
        if let Some(index) = self.instruments.iter().position(|instrument| instrument.tool.kind == kind) {
            self.instruments.remove(index);
        } else {
            let tool = Instrument::new(kind, self.board_size, self.instruments.len());
            let art = self.renderer.instrument_art(tool, ui.window().scale_factor());
            self.instruments.push(BoardInstrument::new(tool, art));
        }
        self.instrument_drag = None;
        self.refresh_instruments();
    }

    fn start_instrument(&mut self, index: i32, action: i32, x: f32, y: f32) {
        let index = index as usize;
        if let Some(instrument) = self.instruments.get(index) {
            self.instrument_drag = Some((index, action, p(x, y), instrument.tool));
            if action == 4 && instrument.tool.kind == InstrumentKind::Compass {
                let offset = p(x, y) - instrument.tool.position;
                self.compass_arc = Some((offset.y.atan2(offset.x), 0.0));
            }
        }
    }

    fn queue_instrument_move(&mut self, x: f32, y: f32, ui: &TbiWan) {
        if let Some((_, _, _, original)) = self.instrument_drag {
            if original.kind == InstrumentKind::Compass { self.instrument_cursor = Some(p(x, y)); }
            else { self.move_instrument(x, y, ui); }
        }
    }

    fn flush_instrument_move(&mut self, ui: &TbiWan) {
        if let Some(cursor) = self.instrument_cursor.take() {
            self.move_instrument(cursor.x, cursor.y, ui);
        }
    }

    fn move_instrument(&mut self, x: f32, y: f32, ui: &TbiWan) {
        let Some((index, action, start, original)) = self.instrument_drag else { return };
        let Some(instrument) = self.instruments.get_mut(index) else { return };
        let tool = &mut instrument.tool;
        let cursor = p(x, y);
        if tool.kind == InstrumentKind::Compass && matches!(action, 1 | 4) && instrument.motion_art.is_none() {
            instrument.motion_art = Some(self.renderer.instrument_art_during_drag(*tool, ui.window().scale_factor()));
        }
        match action {
            0 => {
                let center = original.position.offset(cursor - start);
                tool.position = p(center.x.clamp(22.0, self.board_size.x.max(44.0) - 22.0),
                    center.y.clamp(45.0, self.board_size.y.max(90.0) - 45.0));
            }
            1 => {
                let anchor = original.position;
                let before = start - anchor;
                let after = cursor - anchor;
                tool.angle = original.angle + after.y.atan2(after.x) - before.y.atan2(before.x);
                instrument.update_preview();
            }
            2 if tool.kind == InstrumentKind::Compass => {
                let local = cursor.rotate(original.position, -original.angle) - original.position;
                let moved = local.x - (start.rotate(original.position, -original.angle).x - original.position.x);
                let radius = (original.radius + moved / original.scale).clamp(42.0, 245.0);
                if (radius - tool.radius).abs() >= 0.25 {
                    tool.radius = radius;
                    instrument.motion_art = Some(self.renderer.instrument_art_during_drag(*tool, ui.window().scale_factor()));
                    instrument.update_preview();
                }
            }
            3 => {
                let arm = start - original.position;
                let delta = cursor - start;
                let ratio = 1.0 + (delta.x * arm.x + delta.y * arm.y) / (arm.x * arm.x + arm.y * arm.y);
                let scale = (original.scale * ratio).clamp(0.65, 2.0);
                if (tool.scale - scale).abs() >= 0.003 {
                    tool.scale = scale;
                    if tool.kind == InstrumentKind::Compass {
                        instrument.motion_art = Some(self.renderer.instrument_art_during_drag(*tool, ui.window().scale_factor()));
                    } else {
                        instrument.art = self.renderer.instrument_art_during_drag(*tool, ui.window().scale_factor());
                    }
                    instrument.update_preview();
                }
            }
            4 if tool.kind == InstrumentKind::Compass => {
                let offset = cursor - original.position;
                if offset.distance(Point::default()) < 4.0 { return; }
                let Some((previous, accumulated)) = &mut self.compass_arc else { return };
                let angle = offset.y.atan2(offset.x);
                let delta = (angle - *previous + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                *previous = angle;
                *accumulated = (*accumulated + delta).clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
                tool.angle = original.angle + *accumulated;
                instrument.update_preview();
            }
            _ => return,
        }
        self.instrument_cards.set_row_data(index, self.instrument_card(index));
        if action == 4 && let Some((_, sweep)) = self.compass_arc {
            self.draw_local_draft(&self.arc_item(original, sweep), ui);
        }
    }

    fn draw_local_draft(&self, item: &Item, ui: &TbiWan) {
        let (image, offset, size) = self.renderer.draft_sprite(item, self.view);
        ui.set_local_draft_x(offset.x / self.view.extent.x);
        ui.set_local_draft_y(offset.y / self.view.extent.y);
        ui.set_local_draft_w(size.x / self.view.extent.x);
        ui.set_local_draft_h(size.y / self.view.extent.y);
        ui.set_local_draft(as_image(image));
    }

    fn arc_item(&self, tool: Instrument, sweep: f32) -> Item {
        let center = self.view.point(tool.position.x / self.board_size.x, tool.position.y / self.board_size.y);
        let radius = tool.radius * tool.scale * self.view.extent.x / self.board_size.x;
        let steps = ((sweep.abs() * 48.0).ceil() as usize).max(2);
        let points = (0..=steps).map(|step| {
            let angle = tool.angle + sweep * (step as f32 / steps as f32);
            center.offset(p(radius * angle.cos(), radius * angle.sin()))
        }).collect();
        let [r, g, b] = self.ink_color();
        Item::Vector { points, outline: Default::default(), stroke: [r, g, b, 255],
            width: self.width, fill: [0; 4] }
    }

    fn instrument_action(&mut self, index: i32, action: i32, ui: &TbiWan) {
        let index = index as usize;
        let Some(instrument) = self.instruments.get(index) else { return };
        let tool = instrument.tool;
        if action == 0 {
            self.instruments.remove(index);
            self.instrument_drag = None;
            self.refresh_instruments();
        } else if tool.kind == InstrumentKind::Compass {
            let center = self.view.point(tool.position.x / self.board_size.x, tool.position.y / self.board_size.y);
            let radius = tool.radius * tool.scale * self.view.extent.x / self.board_size.x;
            let offset = p(radius, radius);
            let item = Item::Shape { shape: Shape::Ellipse, start: center - offset, end: center.offset(offset),
                color: self.ink_color(), width: self.width, fill: None, hatch: Default::default() };
            let before = self.tab.current.clone();
            self.page_mut().items_mut().push(item);
            self.record(before, ui);
            self.refresh_page(ui, false);
        }
    }

    fn finish_instrument(&mut self, x: f32, y: f32, cancelled: bool, ui: &TbiWan) {
        let Some((index, action, _, original)) = self.instrument_drag else { return };
        self.instrument_cursor = None;
        if !cancelled { self.move_instrument(x, y, ui); }
        self.instrument_drag = None;
        let Some(instrument) = self.instruments.get_mut(index) else { return };
        let compass = original.kind == InstrumentKind::Compass;
        let dimensions_changed = instrument.tool.radius != original.radius || instrument.tool.scale != original.scale;
        if cancelled { instrument.tool = original; }
        if dimensions_changed && (compass != cancelled) {
            instrument.art = self.renderer.instrument_art(instrument.tool, ui.window().scale_factor());
        }
        if instrument.motion_art.take().is_some() || cancelled {
            instrument.update_preview();
            self.instrument_cards.set_row_data(index, self.instrument_card(index));
        }
        if action == 4 {
            ui.set_local_draft(Image::default());
            let arc = self.compass_arc.take();
            if !cancelled && let Some((_, sweep)) = arc && sweep.abs() > 0.025 {
                let before = self.tab.current.clone();
                let item = self.arc_item(original, sweep);
                self.page_mut().items_mut().push(item);
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
        }
    }

    fn nearest_guide(&self, x: f32, y: f32) -> Option<Guide> {
        let cursor = p(x * self.board_size.x, y * self.board_size.y);
        let mut nearest = None;
        let mut distance = 9.0;
        for guide in self.instruments.iter().flat_map(|instrument| instrument.tool.guides()) {
            let candidate = cursor.distance(guide.project(cursor));
            if candidate < distance { nearest = Some(guide); distance = candidate; }
        }
        nearest
    }

    fn pointer_position(&self, x: f32, y: f32) -> Point {
        if let Some(guide) = self.ink_guide {
            let cursor = guide.project(p(x * self.board_size.x, y * self.board_size.y));
            self.view.point(cursor.x / self.board_size.x, cursor.y / self.board_size.y)
        } else { self.view.point(x, y) }
    }

    fn refresh_info(&self, ui: &TbiWan) {
        let background = if self.page().image.is_some() {
            -1
        } else {
            Background::PAPERS.iter().position(|&b| b == self.page().background).map_or(-1, |index| index as i32)
        };
        self.refresh_tabs(ui);
        ui.set_active_bg(background);
        ui.set_has_flipchart_source(self.tab.original_flipchart.is_some());
        ui.set_has_pdf_source(self.tab.current.document.pages.iter().any(|page| page.pdf_page.is_some()));
        ui.set_pdf_page_editable(self.page().pdf_page.is_some() && self.page().image.is_some());
        ui.set_has_import_note(self.tab.current.document.import_note.is_some());
        ui.set_active_page(self.tab.current.page as i32);
        ui.set_can_delete(self.tab.current.document.pages.len() > 1);
        ui.set_can_insert(self.tab.current.document.pages.len() < PAGE_LIMIT);
        ui.set_can_undo(!self.tab.undo.is_empty());
        ui.set_can_redo(!self.tab.redo.is_empty());
    }

    fn refresh_paper(&self, ui: &TbiWan) {
        let page = self.page();
        ui.set_paper(as_image(self.renderer.paper_view(page.background, page.image.as_deref(), self.view)));
    }

    fn refresh_ink(&self, ui: &TbiWan) {
        ui.set_sprite_visible(false);
        ui.set_moving_ink(Image::default());
        ui.set_above_ink(Image::default());
        ui.set_local_draft(Image::default());
        let hidden = match self.dialog { Some(Dialog::EditText(index)) => Some(index), _ => None };
        let items = &self.page().items;
        let ink = if ui.get_projecting() && (!self.revealed.is_empty() || !self.associations.is_empty()) {
            self.renderer.layer_projected(items, self.view, &self.revealed, &self.associations)
        } else {
            self.renderer.layer_except(items, self.view, hidden)
        };
        ui.set_ink(as_image(ink));
        self.refresh_selection(ui);
    }

    fn bounds(&self, item: &Item) -> [Point; 2] {
        let (min, max) = item.bounds(|text, size| self.renderer.text_width(text, size));
        let pad_x = ((10.0 - (max.x - min.x)) * 0.5).max(0.0);
        let pad_y = ((10.0 - (max.y - min.y)) * 0.5).max(0.0);
        let pad = Point { x: pad_x, y: pad_y };
        [min - pad, max.offset(pad)]
    }

    fn set_selection_bounds(&self, bounds: [Point; 2], ui: &TbiWan) {
        let [min, max] = bounds;
        let offset = min - self.view.origin;
        let size = max - min;
        ui.set_selection_x(offset.x / self.view.extent.x);
        ui.set_selection_y(offset.y / self.view.extent.y);
        ui.set_selection_width(size.x / self.view.extent.x);
        ui.set_selection_height(size.y / self.view.extent.y);
    }

    fn show_selection_corners(&self, corners: [Point; 4], ui: &TbiWan) {
        let outline = Item::Vector {
            points: [corners[0], corners[1], corners[2], corners[3], corners[0]].into(),
            stroke: [167, 175, 184, 255], width: (self.view.extent.x / self.board_size.x.max(1.0)).max(0.1),
            fill: [0; 4], outline: Default::default(),
        };
        let view = if ui.get_rotating() { self.view.preview_density() } else { self.view };
        let (image, origin, size) = self.renderer.sprite(&outline, view);
        ui.set_selection_outline(as_image(image));
        ui.set_frame_x(origin.x / self.view.extent.x);
        ui.set_frame_y(origin.y / self.view.extent.y);
        ui.set_frame_width(size.x / self.view.extent.x);
        ui.set_frame_height(size.y / self.view.extent.y);
        self.set_corner_positions(corners, ui);
    }

    fn set_corner_positions(&self, corners: [Point; 4], ui: &TbiWan) {
        let corners = corners.map(|point| {
            let offset = point - self.view.origin;
            SelectionCorner { x: offset.x / self.view.extent.x, y: offset.y / self.view.extent.y }
        });
        ui.set_selection_corners(ModelRc::new(VecModel::from(Vec::from(corners))));
    }

    fn multi_bounds(&self) -> [Point; 2] {
        self.multiple.iter().filter_map(|&i| self.page().items.get(i)).map(|item| self.bounds(item))
            .reduce(|[a,b],[c,d]| [p(a.x.min(c.x),a.y.min(c.y)),p(b.x.max(d.x),b.y.max(d.y))])
            .unwrap_or_default()
    }

    fn show_marquee(&self, a: Point, b: Point, ui: &TbiWan) {
        let [min, max] = rectangle(a, b);
        let offset = min - self.view.origin;
        let span = max - min;
        ui.set_marquee_x(offset.x / self.view.extent.x);
        ui.set_marquee_y(offset.y / self.view.extent.y);
        ui.set_marquee_width(span.x / self.view.extent.x);
        ui.set_marquee_height(span.y / self.view.extent.y);
        ui.set_marquee_visible(true);
    }

    fn refresh_selection(&self, ui: &TbiWan) {
        ui.set_selection_count(if self.multiple.is_empty() { i32::from(self.selected.is_some()) } else { self.multiple.len() as i32 });
        let item = self.selected.and_then(|index| self.page().items.get(index));
        ui.set_selection_visible(item.is_some());
        ui.set_rotating(false);
        ui.set_selection_multiple(self.multiple.len() > 1);
        ui.set_selection_locked(item.is_some_and(Item::locked));
        let can_crop = self.multiple.is_empty() && item.is_some_and(|item| {
            !item.locked() && item.raster_geometry().is_some_and(|(_, p)| p.video_mp4.is_none())
        });
        ui.set_selection_image(can_crop);
        if !can_crop { ui.set_crop_mode(false); }
        ui.set_selection_group(item.is_some_and(Item::is_group));
        ui.set_selection_segment(self.multiple.len() < 2 && item.is_some_and(|item|
            item.straight_segment().is_some_and(|([start, end], _)| start.distance(end) >= 0.1)));
        if let Some(item) = item {
            let multi = self.multiple.len() > 1;
            let bounds = if multi { self.multi_bounds() } else { self.bounds(item) };
            self.set_selection_bounds(bounds, ui);
            let rotation = if multi { self.multi_geometry() } else { self.rotation_geometry(item) };
            self.show_selection_corners(rotation.corners, ui);
            let normalized = |point: Point| {
                let offset = point - self.view.origin;
                p(offset.x / self.view.extent.x, offset.y / self.view.extent.y)
            };
            let handle = normalized(rotation.corners[2]);
            ui.set_rotation_handle_x(handle.x);
            ui.set_rotation_handle_y(handle.y);
            ui.set_selection_video(!multi && item.raster_geometry().is_some_and(|(_, p)| p.video_mp4.is_some()));
            ui.set_selection_text(!multi && matches!(item.unrotated(), Item::Text { .. }));
            ui.set_selection_media(matches!(item.activity(), Some(Activity::Media { .. })));
            ui.set_selection_activity(!multi && item.activity().is_some());
        } else {
            ui.set_selection_media(false);
            ui.set_selection_activity(false);
        }
        self.refresh_layers(ui);
    }

    fn multi_geometry(&self) -> RotationGeometry {
        self.multi_frame.unwrap_or_else(|| {
            let [a, b] = self.multi_bounds();
            RotationGeometry { corners: [a, p(b.x, a.y), b, p(a.x, b.y)], radians: 0.0 }
        })
    }

    fn rotation_geometry(&self, item: &Item) -> RotationGeometry {
        if let Some(([start, end], width)) = item.straight_segment() {
            let axis = end - start;
            let length = axis.x.hypot(axis.y);
            if length >= 0.1 {
                let pad = width * 0.5 + 3.0 * self.view.extent.x / self.board_size.x.max(1.0);
                let normal = p(-axis.y * pad / length, axis.x * pad / length);
                return RotationGeometry { corners: [start - normal, end - normal, end.offset(normal), start.offset(normal)],
                    radians: axis.y.atan2(axis.x) };
            }
        }
        if let Some((_, placement)) = item.raster_geometry() {
            let origin = placement.origin;
            let across = origin.offset(placement.across);
            let down = origin.offset(placement.down);
            return RotationGeometry {
                corners: [origin, across, across.offset(placement.down), down],
                radians: placement.across.y.atan2(placement.across.x),
            };
        }
        let (min, max) = item.unrotated().bounds(|text, size| self.renderer.text_width(text, size));
        let mut corners = [min, p(max.x, min.y), max, p(min.x, max.y)];
        let mut angle = 0.0;
        if let Item::Rotated { center, radians, .. } = item {
            corners = corners.map(|point| point.rotate(*center, *radians));
            angle = *radians;
        }
        RotationGeometry { corners, radians: angle }
    }

    fn begin_transform(&mut self, index: usize, start: Point, resize: Option<(i8, i8)>) {
        let item = &self.page().items[index];
        let geometry = self.rotation_geometry(item);
        self.gesture = Some(Gesture::Transform(TransformGesture {
            index, start, bounds: self.bounds(item), resize, rotation: None, corners: geometry.corners, proportional: geometry.radians.abs() > 0.0001 || (item.maintains_aspect_ratio() && !matches!(item.unrotated(), Item::Text { style, .. } if style.as_ref().is_none_or(|s| !s.equation))),
            text_box: matches!(item.unrotated(), Item::Text { style, .. } if style.as_ref().is_none_or(|s| !s.equation)),
            sprite: None, rotation_source: None,
        }));
    }

    fn begin_resize(&mut self, x: f32, y: f32, x_direction: i32, y_direction: i32, ui: &TbiWan) {
        if ui.get_dialog() == 0 && self.multiple.is_empty() && let Some(index) = self.selected
            && let Some(item) = self.page().items.get(index) && !item.locked() {
            let segment = item.straight_segment();
            let crop = if ui.get_crop_mode() { item.raster_geometry().map(|(_, p)| p).filter(|p| p.video_mp4.is_none()) } else { None };
            self.abort(ui);
            let grab = self.view.point(x, y);
            if let Some(placement) = crop {
                self.gesture = Some(Gesture::Crop(CropGesture { index, grab, direction: [x_direction,y_direction], placement }));
            } else if let Some(([start, end], _)) = segment
                && x_direction != 0 && y_direction == 0 && start.distance(end) >= 0.1 {
                let end_handle = x_direction > 0;
                let (fixed, tip) = if end_handle { (start, end) } else { (end, start) };
                let delta = tip - fixed;
                let length = fixed.distance(tip);
                self.gesture = Some(Gesture::ExtendLine(LineExtension { index, grab, fixed,
                    direction: p(delta.x / length, delta.y / length), length, end: end_handle, previewed: false }));
            } else if segment.is_none() {
                self.begin_transform(index, grab, Some((x_direction as i8, y_direction as i8)));
            }
        }
    }

    fn begin_rotation(&mut self, x: f32, y: f32, ui: &TbiWan) {
        if ui.get_dialog() == 0 && let Some(index) = self.selected
            && let Some(item) = self.page().items.get(index)
            && !item.locked()
        {
            let rotation = if self.multiple.len() > 1 { self.multi_geometry() } else { self.rotation_geometry(item) };
            self.abort(ui);
            let start = self.view.point(x, y);
            if start.distance(rotation.pivot()) < 2.0 { return; }
            self.begin_transform(index, start, None);
            if let Some(Gesture::Transform(gesture)) = &mut self.gesture {
                gesture.rotation = Some(rotation);
                gesture.corners = rotation.corners;
            }
            ui.set_rotating(true);
        }
    }

    fn commit_rotation(&mut self, index: usize, pivot: Point, radians: f32, ui: &TbiWan) -> bool {
        if radians.abs() < 0.00001 {
            self.refresh_ink(ui);
            return true;
        }
        let before = self.tab.current.clone();
        let multi = self.multiple.len() > 1;
        let frame = multi.then(|| self.multi_geometry());
        let indices = if multi { self.multiple.clone() } else { vec![index] };
        for index in indices { self.page_mut().items_mut()[index].rotate_by(pivot, radians); }
        if self.tab.current.document.validate().is_err() {
            self.tab.current = before;
            self.refresh_ink(ui);
            return false;
        }
        if let Some(frame) = frame {
            self.multi_frame = Some(RotationGeometry {
                corners: frame.corners.map(|point| point.rotate(pivot, radians)),
                radians: frame.radians + radians,
            });
        }
        self.record(before, ui);
        self.refresh_page(ui, false);
        true
    }

    fn fit_board(&mut self, ui: &TbiWan) {
        let density = (4096.0 / self.board_size.x.max(self.board_size.y))
            .min(ui.window().scale_factor());
        self.view = self.renderer.fit_page(self.page(), self.board_size, density, !ui.get_projecting())
            .zoom(self.projection_zoom);
        self.refresh_paper(ui);
        self.refresh_ink(ui);
        self.refresh_text_entry(ui);
    }

    fn new_entry_size(&self, formula: bool) -> f32 {
        if formula { self.settings.formula_size.unwrap_or(self.settings.text.size) }
        else { self.settings.text.size }
    }

    fn refresh_text_entry(&self, ui: &TbiWan) {
        let metrics = match self.dialog {
            Some(Dialog::Text(position, _)) => {
                let formula = ui.get_formula_mode();
                let color = if formula { self.ink_color() } else { self.settings.text.color };
                Some((position, self.new_entry_size(formula), color, None))
            }
            Some(Dialog::EditText(index)) => self.page().items.get(index).and_then(|item| {
                let Item::Text { position, size, color, style, .. } = item.unrotated() else { return None };
                let position = match item {
                    Item::Rotated { center, radians, .. } => position.rotate(*center, *radians),
                    _ => *position,
                };
                Some((position, *size, *color, style.as_ref()))
            }),
            _ => None,
        };
        if let Some((position, size, [r, g, b], style)) = metrics {
            let offset = position - self.view.origin;
            ui.set_entry_x(offset.x / self.view.extent.x);
            ui.set_entry_y(offset.y / self.view.extent.y);
            ui.set_entry_board_height(self.view.extent.y);
            let box_size = match self.dialog { Some(Dialog::Text(_, size)) => size, _ => None };
            ui.set_entry_multiline(box_size.is_some() || matches!(self.dialog, Some(Dialog::EditText(_))));
            ui.set_entry_height_fraction(box_size.map_or(0.0, |size| size.y / self.view.extent.y));
            ui.set_entry_width_fraction(box_size.map_or_else(
                || style.map_or(0.0, |style| style.width / self.view.extent.x),
                |size| size.x / self.view.extent.x,
            ));
            if ui.get_dialog() == 1 { return; }
            ui.set_entry_size(size);
            let angle = match self.dialog {
                Some(Dialog::EditText(index)) => match self.page().items.get(index) {
                    Some(Item::Rotated { radians, .. }) => radians.to_degrees(),
                    _ => 0.0,
                },
                _ => 0.0,
            };
            ui.set_entry_angle((angle + 180.0).rem_euclid(360.0) - 180.0);
            if matches!(self.dialog, Some(Dialog::Text(..))) {
                let text = &self.settings.text;
                ui.set_entry_font(text.family.as_str().into());
                ui.set_entry_bold(text.bold);
                ui.set_entry_italic(text.italic);
                ui.set_entry_underline(text.underline);
                ui.set_entry_alignment(text.alignment);
                ui.set_entry_color(slint::Color::from_rgb_u8(r, g, b));
                return;
            }
            ui.set_entry_underline(style.is_some_and(|style| style.underline));
            ui.set_entry_color(slint::Color::from_rgb_u8(r, g, b));
            ui.set_entry_bold(style.is_some_and(|style| style.bold));
            ui.set_entry_italic(style.is_some_and(|style| style.italic));
            ui.set_entry_alignment(style.map_or(0, |style| match style.alignment {
                document::TextAlignment::Left => 0,
                document::TextAlignment::Center => 1,
                document::TextAlignment::Right => 2,
            }));
            let font = style.map_or("Segoe UI", |style| if style.family.is_empty() { "Calibri" } else { &style.family });
            ui.set_entry_font(font.into());
        }
    }

    fn resize_board(&mut self, width: f32, height: f32, ui: &TbiWan) {
        ui.window().with_winit_window(|native| ui.set_window_maximized(native.is_maximized()));
        if width >= 1.0 && height >= 1.0 {
            if let Some(Gesture::Erase { before, .. }) = self.gesture.take() {
                self.tab.current = before;
            }
            self.board_size = Point { x: width, y: height };
            for instrument in &mut self.instruments {
                instrument.tool.position.x = instrument.tool.position.x.clamp(22.0, width.max(44.0) - 22.0);
                instrument.tool.position.y = instrument.tool.position.y.clamp(45.0, height.max(90.0) - 45.0);
            }
            self.instrument_drag = None;
            self.refresh_instruments();
            self.fit_board(ui);
        }
    }

    fn refresh_document(&mut self, ui: &TbiWan) {
        self.pending_thumbnail = None;
        self.thumbnails.set_vec(
            self.tab.current.document.pages.iter().enumerate()
                .map(|(index, page)| self.thumbnail(index, page)).collect::<Vec<_>>(),
        );
        self.fit_board(ui);
        self.refresh_info(ui);
    }

    fn thumbnail(&self, index: usize, page: &Page) -> PageCard {
        PageCard {
            title: format!("Page {}", index + 1).into(),
            preview: as_image(self.renderer.composite(page, 192)),
        }
    }

    fn refresh_page(&self, ui: &TbiWan, paper_changed: bool) {
        self.thumbnails.set_row_data(self.tab.current.page, self.thumbnail(self.tab.current.page, self.page()));
        if paper_changed {
            self.refresh_paper(ui);
        }
        self.refresh_info(ui);
        self.refresh_ink(ui);
    }

    fn record(&mut self, before: Snapshot, ui: &TbiWan) {
        if self.tab.undo.len() == HISTORY_LIMIT {
            self.tab.undo.remove(0);
        }
        self.tab.undo.push(before);
        self.tab.redo.clear();
        if self.tab.current.document.pdf_source.is_some() && self.tab.current.document.pages.iter().all(|page| page.pdf_page.is_none()) {
            self.tab.current.document.pdf_source = None;
        }
        self.tab.current.revision = self.next_revision;
        self.next_revision += 1;
        notice(ui, "", false);
    }

    fn undo(&mut self, ui: &TbiWan) {
        self.abort(ui);
        if let Some(previous) = self.tab.undo.pop() {
            self.tab.redo.push(std::mem::replace(&mut self.tab.current, previous));
            self.selected = None;
            self.multiple.clear();
            self.multi_frame = None;
            notice(ui, "Action annulée", false);
            self.refresh_document(ui);
        }
    }

    fn redo(&mut self, ui: &TbiWan) {
        self.abort(ui);
        if let Some(next) = self.tab.redo.pop() {
            self.tab.undo.push(std::mem::replace(&mut self.tab.current, next));
            self.selected = None;
            self.multiple.clear();
            self.multi_frame = None;
            notice(ui, "Action rétablie", false);
            self.refresh_document(ui);
        }
    }

    fn select_tool(&mut self, index: i32, ui: &TbiWan) {
        self.accept_inline_text(ui);
        self.pending_activity = None;
        self.pending_link_target = None;
        ui.set_placing_activity(false);
        ui.set_formula_mode(false);
        if let Some(kind) = InstrumentKind::from_tool(index) {
            self.toggle_instrument(kind, ui);
            return;
        }
        if let Some(&tool) = Tool::ALL.get(index as usize) {
            self.abort(ui);
            self.tool = tool;
            self.selected = None;
            self.multiple.clear();
            self.multi_frame = None;
            ui.set_active_tool(index);
            notice(ui, "", false);
            self.refresh_selection(ui);
        }
    }

    fn select_color(&mut self, index: i32, ui: &TbiWan) {
        if self.settings.colors.get(index as usize).is_some() {
            self.color = index as usize;
            if ui.get_dialog() == 1 {
                if ui.get_formula_mode() {
                    let [r, g, b] = self.ink_color();
                    ui.set_entry_color(slint::Color::from_rgb_u8(r, g, b));
                    self.edit_preview(ui);
                } else {
                    self.format_text(3, index as f32, "", ui);
                }
            }
            ui.set_active_color(index);
            self.refresh_text_entry(ui);
            notice(ui, "", false);
            if self.dialog.is_none() && self.tool == Tool::Select && let Some(selected) = self.selected {
                let color = self.ink_color();
                let before = self.tab.current.clone();
                let changed = match self.page_mut().items_mut()[selected].unrotated_mut() {
                    Item::Stroke { color: ink, .. } | Item::Shape { color: ink, .. } | Item::Text { color: ink, .. } => {
                        std::mem::replace(ink, color) != color
                    }
                    Item::Vector { stroke, .. } if stroke[3] > 0 => {
                        let updated = [color[0], color[1], color[2], stroke[3]];
                        std::mem::replace(stroke, updated) != updated
                    }
                    _ => false,
                };
                if changed {
                    self.record(before, ui);
                    self.refresh_page(ui, false);
                }
            }
        }
    }

    fn select_width(&mut self, width: f32, ui: &TbiWan) {
        if width.is_finite() {
            self.width = width.clamp(1.0, 32.0);
            ui.set_active_width(self.width);
            self.refresh_text_entry(ui);
            notice(ui, "", false);
        }
    }

    fn select_hatch(&mut self, index: i32, ui: &TbiWan) {
        use document::Hatch;
        let hatch = match index { 0 => Hatch::Solid, 1 => Hatch::Diagonal, 2 => Hatch::Crossed, _ => return };
        self.settings.hatch = hatch;
        ui.set_active_hatch(index);
        let color = self.shape_fill.unwrap_or_else(|| self.ink_color());
        if hatch != Hatch::Solid && self.shape_fill.is_none() {
            self.shape_fill = Some(color);
            self.refresh_colors(ui);
        }
        if let Some(selected) = self.selected {
            self.abort(ui);
            let before = self.tab.current.clone();
            let changed = match self.page_mut().items_mut()[selected].unrotated_mut() {
                Item::Shape { shape, fill, hatch: current, .. } if shape.is_closed() => {
                    let changed = std::mem::replace(current, hatch) != hatch;
                    if hatch != Hatch::Solid && fill.is_none() {
                        *fill = Some(color);
                        true
                    } else { changed }
                }
                Item::Vector { outline, fill, points, .. } if points.len() > 2 && points.first() == points.last() => {
                    let changed = std::mem::replace(&mut outline.hatch, hatch) != hatch;
                    if hatch != Hatch::Solid && fill[3] == 0 {
                        *fill = [color[0], color[1], color[2], 255];
                        true
                    } else { changed }
                }
                _ => false,
            };
            if changed {
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
        }
    }

    fn select_fill(&mut self, index: i32, ui: &TbiWan) {
        let index = index as usize;
        let colors = &self.settings.colors;
        if index <= colors.len() + 1 {
            let fill = colors.get(index).copied().or((index == colors.len()).then_some([255; 3]));
            self.shape_fill = fill;
            ui.set_active_fill(index as i32);
            if let Some(selected) = self.selected {
                self.abort(ui);
                let before = self.tab.current.clone();
                let changed = match self.page_mut().items_mut()[selected].unrotated_mut() {
                    Item::Shape { shape, fill: current, .. } if shape.is_closed() => {
                        std::mem::replace(current, fill) != fill
                    }
                    Item::Vector { points, fill: current, .. } if points.len() > 2 && points.first() == points.last() => {
                        let updated = fill.map_or([0; 4], |[r, g, b]| [r, g, b, 255]);
                        std::mem::replace(current, updated) != updated
                    }
                    _ => false,
                };
                if changed {
                    self.record(before, ui);
                    self.refresh_page(ui, false);
                }
            }
        }
    }

    fn select_background(&mut self, index: i32, ui: &TbiWan) {
        if let Some(&background) = Background::PAPERS.get(index as usize)
            && (self.page().background != background || self.page().image.is_some())
        {
            self.abort(ui);
            let before = self.tab.current.clone();
            let page = self.page_mut();
            page.background = background;
            page.image = None;
            page.pdf_page = None;
            page.pdf_text = None;
            self.record(before, ui);
            self.refresh_page(ui, true);
        }
    }

    fn select_page(&mut self, index: i32, ui: &TbiWan) {
        self.flush_thumbnail();
        if index >= 0 && (index as usize) < self.tab.current.document.pages.len() && index as usize != self.tab.current.page {
            self.abort(ui);
            self.tab.current.page = index as usize;
            self.revealed.clear();
            self.associations.clear();
            self.association_selected = None;
            self.close_media(ui);
            self.pending_activity = None;
            self.pending_link_target = None;
            ui.set_placing_activity(false);
            self.selected = None;
            self.multiple.clear();
            self.multi_frame = None;
            self.refresh_info(ui);
            self.fit_board(ui);
        }
    }

    fn next_page(&mut self, ui: &TbiWan) {
        let next = self.tab.current.page + 1;
        if next < self.tab.current.document.pages.len() {
            self.select_page(next as i32, ui);
        } else {
            self.insert_page(InsertPage::After, ui);
        }
    }

    fn insert_page(&mut self, mode: InsertPage, ui: &TbiWan) {
        if self.tab.current.document.pages.len() >= PAGE_LIMIT {
            notice(ui, &format!("Ce tableau compte déjà {PAGE_LIMIT} pages."), true);
            return;
        }
        self.abort(ui);
        let before = self.tab.current.clone();
        let page = match mode {
            InsertPage::Duplicate => Page { key: None, flipchart_origin: None, ..self.page().clone() },
            InsertPage::Before | InsertPage::After => Page::new(Background::White),
        };
        if !matches!(mode, InsertPage::Before) {
            self.tab.current.page += 1;
        }
        self.tab.current.document.pages.insert(self.tab.current.page, page);
        self.selected = None;
        self.multiple.clear();
        self.multi_frame = None;
        self.record(before, ui);
        self.refresh_document(ui);
    }

    fn delete_page(&mut self, ui: &TbiWan) {
        if self.tab.current.document.pages.len() > 1 {
            self.abort(ui);
            let before = self.tab.current.clone();
            self.tab.current.document.pages.remove(self.tab.current.page);
            self.tab.current.page = self.tab.current.page.min(self.tab.current.document.pages.len() - 1);
            self.selected = None;
            self.multiple.clear();
            self.multi_frame = None;
            self.record(before, ui);
            self.refresh_document(ui);
            notice(ui, "Page supprimée. Ctrl+Z pour annuler.", false);
        }
    }

    fn move_page(&mut self, from: i32, to: i32, ui: &TbiWan) {
        self.flush_thumbnail();
        let (from, to) = (from as usize, to as usize);
        let count = self.tab.current.document.pages.len();
        if from == to || from >= count || to >= count {
            return;
        }
        self.abort(ui);
        let before = self.tab.current.clone();
        let page = self.tab.current.document.pages.remove(from);
        self.tab.current.document.pages.insert(to, page);
        self.tab.current.page = to;
        self.selected = None;
        self.multiple.clear();
        self.multi_frame = None;
        self.record(before, ui);
        let mut previews: Vec<_> = (0..count).filter_map(|index| self.thumbnails.row_data(index)).collect();
        if previews.len() != count {
            self.refresh_document(ui);
            return;
        }
        let preview = previews.remove(from);
        previews.insert(to, preview);
        for (index, card) in previews.iter_mut().enumerate().take(from.max(to) + 1).skip(from.min(to)) {
            card.title = format!("Page {}", index + 1).into();
        }
        self.thumbnails.set_vec(previews);
        self.fit_board(ui);
        self.refresh_info(ui);
    }

    fn make_pdf_editable(&mut self, ui: &TbiWan) {
        if self.dialog.is_some() { return; }
        let page = self.page();
        let (Some(_), Some(image), Some([start,end])) = (page.pdf_page, page.image.clone(), page.source_extent) else { return };
        self.select_tool(0, ui);
        let before = self.tab.current.clone();
        let page = self.page_mut();
        page.pdf_page = None;
        page.pdf_text = None;
        page.image = None;
        page.items_mut().insert(0, Item::Raster { start, end, image, placement: None });
        self.selected = Some(0);
        self.record(before, ui);
        self.refresh_page(ui, true);
    }

    fn context_select(&mut self, x: f32, y: f32, ui: &TbiWan) {
        if ui.get_dialog() == 1 { self.accept_inline_text(ui); }
        let point = self.view.point(x, y);
        if self.multiple.len() > 1 {
            let [min, max] = self.multi_bounds();
            if point.x >= min.x && point.x <= max.x && point.y >= min.y && point.y <= max.y {
                return;
            }
        }
        self.select_tool(0, ui);
        self.selected = self.item_at(point);
        self.refresh_selection(ui);
    }

    fn item_at(&self, point: Point) -> Option<usize> {
        self.page().items.iter().rposition(|item| item.hit(point, |text, size| self.renderer.text_width(text, size)))
    }

    fn begin_marquee(&mut self, x: f32, y: f32, ui: &TbiWan) {
        self.abort(ui);
        self.selected = None;
        self.multiple.clear();
        self.multi_frame = None;
        self.gesture = Some(Gesture::Marquee(self.view.point(x,y)));
        self.refresh_selection(ui);
    }

    fn begin(&mut self, x: f32, y: f32, ui: &TbiWan) {
        self.pending_ink_preview = false;
        self.last_ink_preview = None;
        if ui.get_projecting() {
            self.activate_activity(self.view.point(x, y), ui);
            return;
        }
        if ui.get_dialog() == 1 {
            self.accept_inline_text(ui);
            return;
        }
        if ui.get_dialog() != 0 {
            return;
        }
        if let Some([start, end]) = self.curve_chord.take() {
            let item = self.curved_segment(start, end, self.view.point(x, y));
            let before = self.tab.current.clone();
            self.page_mut().items_mut().push(item);
            notice(ui, "", false);
            self.record(before, ui);
            self.refresh_page(ui, false);
            return;
        }
        self.abort(ui);
        if let Some((activity, appearance)) = self.pending_activity.take() {
            ui.set_placing_activity(false);
            let start = self.view.point(x, y);
            self.gesture = Some(Gesture::Draw(Item::Panel { start, end: start, color: appearance.fill,
                activity: Some(activity), appearance: Some(appearance) }));
            return;
        }
        if self.tool == Tool::Select {
            if let Some(index) = self.selected
                && self.page().items.get(index).is_some_and(|item| !item.locked())
                && on_selection_edge(ui, x, y, self.board_size.x, self.board_size.y)
            {
                let point = self.view.point(x, y);
                if self.multiple.len() > 1 {
                    self.gesture = Some(Gesture::MoveMany(point));
                } else {
                    self.begin_transform(index, point, None);
                }
                return;
            }
            let cursor = p(x * self.board_size.x, y * self.board_size.y);
            if let Some(index) = self.instruments.iter().rposition(|instrument| instrument.tool.hit(cursor)) {
                self.selected = None;
                self.multiple.clear();
                self.multi_frame = None;
                self.refresh_selection(ui);
                self.start_instrument(index as i32, 0, cursor.x, cursor.y);
                return;
            }
        }
        self.ink_guide = if matches!(self.tool, Tool::Pen | Tool::Marker) { self.nearest_guide(x, y) } else { None };
        let point = self.pointer_position(x, y);
        let color = self.ink_color();
        let width = self.width;
        if self.tool == Tool::Select && self.multiple.len() > 1 {
            let [min, max] = self.multi_bounds();
            if point.x >= min.x && point.x <= max.x && point.y >= min.y && point.y <= max.y {
                self.gesture = Some(Gesture::MoveMany(point));
                return;
            }
        }
        self.selected = None;
        self.multiple.clear();
        self.multi_frame = None;
        notice(ui, "", false);
        match self.tool {
            Tool::Select => {
                self.selected = self.item_at(point);
                if let Some(index) = self.selected {
                    if !self.page().items[index].locked() {
                        self.begin_transform(index, point, None);
                    }
                } else {
                    self.gesture = Some(Gesture::Marquee(point));
                }
            }
            Tool::Eraser => {
                if let Some(index) = self.item_at(point).filter(|&i| !self.page().items[i].locked()) {
                    let before = self.tab.current.clone();
                    self.page_mut().items_mut().remove(index);
                    self.gesture = Some(Gesture::Erase { before, changed: true });
                } else {
                    self.gesture = Some(Gesture::Erase {
                        before: self.tab.current.clone(), changed: false,
                    });
                }
            }
            Tool::Table => { self.gesture = Some(Gesture::Table(point)); }
            Tool::Text => {
                self.gesture = Some(Gesture::Text(point));
            }
            Tool::Pen | Tool::Marker => {
                let marker = self.tool == Tool::Marker;
                let width = if marker { width * 5.0 } else { width };
                self.gesture = Some(Gesture::Draw(Item::Stroke { points: vec![point], color, width, marker }));
            }
            tool => {
                if let Some(shape) = Shape::from_tool(tool) {
                    let shape = if tool == Tool::Curve { Shape::Line } else { shape };
                    let fill = if shape.is_closed() { self.shape_fill } else { None };
                    self.gesture = Some(Gesture::Draw(Item::Shape { shape, start: point, end: point, color, width, fill, hatch: self.settings.hatch }));
                }
            }
        }
        match &self.gesture {
            Some(Gesture::Erase { changed: true, .. }) => self.refresh_ink(ui),
            Some(Gesture::Draw(item)) => {
                self.refresh_selection(ui);
                self.draw_local_draft(item, ui);
            }
            _ => self.refresh_selection(ui),
        }
    }

    fn curved_segment(&self, start: Point, end: Point, middle: Point) -> Item {
        // The quadratic passes through the indicated point halfway between the endpoints.
        let control = middle.offset(middle - p((start.x + end.x) * 0.5, (start.y + end.y) * 0.5));
        let points = (0..=48).map(|step| {
            let t = step as f32 / 48.0;
            let u = 1.0 - t;
            p(start.x * u * u + 2.0 * control.x * t * u + end.x * t * t,
                start.y * u * u + 2.0 * control.y * t * u + end.y * t * t)
        }).collect();
        let [r, g, b] = self.ink_color();
        Item::Vector { points, stroke: [r, g, b, 255], width: self.width, fill: [0; 4],
            outline: Default::default() }
    }

    fn bend_curve(&mut self, x: f32, y: f32, ui: &TbiWan) {
        let Some([start, end]) = self.curve_chord else { return };
        let now = Instant::now();
        if self.last_ink_preview.is_some_and(|last| now.duration_since(last) < Duration::from_millis(12)) { return; }
        self.last_ink_preview = Some(now);
        self.draw_local_draft(&self.curved_segment(start, end, self.view.point(x, y)), ui);
    }

    fn flush_thumbnail(&mut self) {
        if self.pending_thumbnail.take().is_some() && self.tab.current.page < self.thumbnails.row_count() {
            self.thumbnails.set_row_data(self.tab.current.page, self.thumbnail(self.tab.current.page, self.page()));
        }
    }

    fn flush_drawing(&mut self, ui: &TbiWan) {
        if std::mem::take(&mut self.pending_ink_preview) && let Some(Gesture::Draw(item)) = &self.gesture {
            self.draw_local_draft(item, ui);
            self.last_ink_preview = Some(Instant::now());
        }
        if self.gesture.is_none() && self.pending_thumbnail.is_some_and(|t| t.elapsed() >= Duration::from_millis(180)) {
            self.flush_thumbnail();
        }
    }

    fn drag(&mut self, x: f32, y: f32, ui: &TbiWan) {
        if self.instrument_drag.is_some() {
            self.queue_instrument_move(x * self.board_size.x, y * self.board_size.y, ui);
            return;
        }
        let Some(mut gesture) = self.gesture.take() else { return; };
        let point = self.pointer_position(x, y);
        match &mut gesture {
            Gesture::Table(start) | Gesture::Text(start) | Gesture::Marquee(start) => self.show_marquee(*start, point, ui),
            Gesture::MoveMany(start) => {
                let [min, max] = self.multi_bounds();
                let delta = point - *start;
                self.show_marquee(min.offset(delta), max.offset(delta), ui);
            }
            Gesture::Draw(item) => {
                item.push(constrained_point(self.tool, item, point));
                let now = Instant::now();
                self.pending_ink_preview = self.last_ink_preview.is_some_and(|last| now.duration_since(last) < Duration::from_millis(8));
                if !self.pending_ink_preview {
                    self.draw_local_draft(item, ui);
                    self.last_ink_preview = Some(now);
                }
            }
            Gesture::Crop(crop) => self.show_selection_corners(crop.corners(crop.limits(point)), ui),
            Gesture::ExtendLine(extension) => {
                let items = &self.page().items;
                if !extension.previewed {
                    ui.set_ink(as_image(self.renderer.layer_except(items, self.view, Some(extension.index))));
                    extension.previewed = true;
                }
                let mut preview = items[extension.index].clone();
                preview.move_segment_endpoint(extension.end, extension.endpoint(point));
                self.set_selection_bounds(self.bounds(&preview), ui);
                self.show_selection_corners(self.rotation_geometry(&preview).corners, ui);
                self.draw_local_draft(&preview, ui);
            }
            Gesture::Transform(gesture) if point.distance(gesture.start) >= 0.6 || gesture.sprite.is_some() => {
                if gesture.sprite.is_none() {
                    let index = gesture.index;
                    let items = &self.page().items;
                    let (preview, origin, size) = if gesture.rotation.is_some() && self.multiple.len() > 1 {
                        let mut moving = Vec::new();
                        let mut remaining = Vec::new();
                        for (index, item) in items.iter().cloned().enumerate() {
                            if self.multiple.contains(&index) { moving.push(item); } else { remaining.push(item); }
                        }
                        ui.set_ink(as_image(self.renderer.layer(&remaining, self.view)));
                        self.renderer.sprite(&Item::Collection { members: moving, locked: false, grouped: true }, self.view)
                    } else {
                        ui.set_ink(as_image(self.renderer.layer(&items[..index], self.view)));
                        let above = &items[index + 1..];
                        if !above.is_empty() { ui.set_above_ink(as_image(self.renderer.layer(above, self.view))); }
                        self.renderer.sprite(&items[index], self.view)
                    };
                    if gesture.rotation.is_some() { gesture.rotation_source = Some(preview); }
                    else { ui.set_moving_ink(as_image(preview)); }
                    gesture.sprite = Some((self.view.origin.offset(origin), size));
                    ui.set_sprite_visible(true);
                }
                let transform = gesture.at(point);
                let (origin, size) = gesture.sprite.unwrap();
                if gesture.rotation.is_none() && gesture.resize.is_some() {
                    let mut item = self.page().items[gesture.index].clone();
                    if gesture.text_box {
                        resize_text_box(&self.renderer, &mut item, transform.anchor, transform.scale);
                    } else {
                        item.resize(transform.anchor, transform.scale);
                    }
                    self.set_selection_bounds(self.bounds(&item), ui);
                    self.show_selection_corners(self.rotation_geometry(&item).corners, ui);
                    let (preview, offset, size) = self.renderer.draft_sprite(&item, self.view);
                    ui.set_moving_ink(as_image(preview));
                    ui.set_sprite_x(offset.x / self.view.extent.x);
                    ui.set_sprite_y(offset.y / self.view.extent.y);
                    ui.set_sprite_width(size.x / self.view.extent.x);
                    ui.set_sprite_height(size.y / self.view.extent.y);
                } else {
                let corners = gesture.corners.map(|point| transform.apply(point));
                let (position, size) = if let (Some(rotation), Some(source)) = (gesture.rotation, &gesture.rotation_source) {
                    self.show_selection_corners(corners, ui);
                    let (preview, offset, dimensions) = render::rotate_preview(source, origin, size, transform.anchor, transform.radians);
                    ui.set_moving_ink(as_image(preview));
                    self.set_selection_bounds(rotation.preview_bounds(transform.radians), ui);
                    (offset, dimensions)
                } else {
                    self.show_selection_corners(corners, ui);
                    self.set_selection_bounds(gesture.bounds.map(|point| transform.apply(point)), ui);
                    (transform.apply(origin), p(size.x * transform.scale.x, size.y * transform.scale.y))
                };
                let position = position - self.view.origin;
                ui.set_sprite_x(position.x / self.view.extent.x);
                ui.set_sprite_y(position.y / self.view.extent.y);
                ui.set_sprite_width(size.x / self.view.extent.x);
                ui.set_sprite_height(size.y / self.view.extent.y);
                }
            }
            Gesture::Transform(_) => {}
            Gesture::Erase { changed, .. } => {
                if let Some(index) = self.item_at(point).filter(|&i| !self.page().items[i].locked()) {
                    self.page_mut().items_mut().remove(index);
                    *changed = true;
                    self.refresh_ink(ui);
                }
            }
        }
        self.gesture = Some(gesture);
    }

    fn finish(&mut self, x: f32, y: f32, cancelled: bool, ui: &TbiWan) {
        if self.instrument_drag.is_some() {
            self.finish_instrument(x * self.board_size.x, y * self.board_size.y, cancelled, ui);
            return;
        }
        if cancelled {
            self.abort(ui);
            return;
        }
        let point = self.pointer_position(x, y);
        self.ink_guide = None;
        ui.set_rotating(false);
        ui.set_marquee_visible(false);
        match self.gesture.take() {
            Some(Gesture::Marquee(start)) if start.distance(point) > 3.0 => {
                let [min,max] = rectangle(start,point);
                self.multi_frame = None;
                self.multiple = self.page().items.iter().enumerate().filter_map(|(index,item)| {
                    let [a,b] = self.bounds(item);
                    (!item.locked() && b.x >= min.x && b.y >= min.y && a.x <= max.x && a.y <= max.y).then_some(index)
                }).collect();
                self.selected = self.multiple.last().copied();
                if self.multiple.len() == 1 { self.multiple.clear(); }
                self.refresh_selection(ui);
            }
            Some(Gesture::MoveMany(start)) if start.distance(point) >= 0.6 => {
                let before = self.tab.current.clone();
                let indices = self.multiple.clone();
                for index in indices { self.page_mut().items_mut()[index].translate(point - start); }
                if self.tab.current.document.validate().is_ok() {
                    if let Some(frame) = &mut self.multi_frame {
                        frame.corners = frame.corners.map(|corner| corner.offset(point - start));
                    }
                    self.record(before, ui);
                }
                else { self.tab.current = before; }
                self.refresh_page(ui, false);
            }
            Some(Gesture::Table(start)) => {
                let rows = ui.get_table_rows().clamp(1, 24) as usize;
                let columns = ui.get_table_columns().clamp(1, 24) as usize;
                let [a,b] = rectangle(start,point);
                let end = if b.x - a.x < 8.0 || b.y - a.y < 8.0 {
                    a.offset(p((columns as f32 * 76.0).min(self.view.extent.x * 0.6),
                        (rows as f32 * 49.0).min(self.view.extent.y * 0.6)))
                } else { b };
                let item = Item::Table { start: a, end, rows: rows as u8, columns: columns as u8,
                    color: self.ink_color(), width: self.width.clamp(1.0, 3.0), cells: Default::default() };
                let before = self.tab.current.clone();
                self.page_mut().items_mut().push(item);
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
            Some(Gesture::Text(start)) => {
                let bounds = rectangle(start,point);
                let is_box = (bounds[1].x - bounds[0].x) > 12.0 && (bounds[1].y - bounds[0].y) > 12.0;
                let position = if is_box { bounds[0] } else { start };
                let offset = position - self.view.origin;
                let font_fraction = self.new_entry_size(ui.get_formula_mode()) / self.view.extent.y;
                let x = (offset.x / self.view.extent.x).clamp(0.0, (1.0 - 64.0 / self.board_size.x).max(0.0));
                let y = (offset.y / self.view.extent.y).clamp(0.0, (1.0 - font_fraction * 1.3).max(0.0));
                self.dialog = Some(Dialog::Text(self.view.point(x, y), is_box.then(|| bounds[1] - bounds[0])));
                self.text_draft = text_format::Draft::default();
                ui.set_editing_object(false);
                ui.set_entry_custom(ui.get_formula_mode());
                ui.set_entry("".into());
                self.refresh_text_entry(ui);
                ui.set_dialog(1);
                ui.invoke_reset_entry_selection();
                ui.invoke_focus_entry();
                self.edit_preview(ui);
            }
            Some(Gesture::Draw(Item::Shape { start, .. })) if self.tool == Tool::Curve && start.distance(point) >= 3.0 => {
                self.curve_chord = Some([start, point]);
                self.last_ink_preview = None;
                self.draw_local_draft(&self.curved_segment(start, point, p((start.x + point.x) * 0.5, (start.y + point.y) * 0.5)), ui);
                notice(ui, "Cliquer pour placer la courbure. Échap pour annuler.", false);
            }
            Some(Gesture::Draw(mut item)) => {
                item.push(constrained_point(self.tool, &item, point));
                if let Item::Panel { start, end, .. } = &mut item {
                    [*start, *end] = rectangle(*start, *end);
                    if end.x - start.x < 8.0 || end.y - start.y < 8.0 {
                        *end = start.offset(p(155.0, 64.0));
                    }
                }
                if matches!(item, Item::Shape { shape, start, end, .. } if start.distance(end) < 3.0
                    || (shape.is_closed() && ((start.x - end.x).abs() < 2.0 || (start.y - end.y).abs() < 2.0)))
                {
                    self.refresh_ink(ui);
                    return;
                }
                let before = self.tab.current.clone();
                if self.settings.recognize_shapes {
                    item = recognition::shape(&item).unwrap_or(item);
                }
                if let Some(Activity::PageLink { target }) = item.activity()
                    && let Some(index) = self.pending_link_target.take()
                    && let Some(page) = self.tab.current.document.pages.get_mut(index) {
                    page.key = Some(*target);
                }
                let handwriting = matches!(item, Item::Stroke { .. });
                self.page_mut().items_mut().push(item);
                self.record(before, ui);
                if handwriting {
                    self.pending_thumbnail = Some(Instant::now());
                    self.refresh_info(ui);
                    self.refresh_ink(ui);
                } else {
                    self.refresh_page(ui, false);
                }
            }
            Some(Gesture::Crop(crop)) => {
                let result = self.page().items.get(crop.index).and_then(Item::raster_geometry)
                    .map(|(image, _)| crop.crop(image, point));
                match result {
                    Some(Ok(Some(item))) => {
                        let before = self.tab.current.clone();
                        self.page_mut().items_mut()[crop.index] = item;
                        self.record(before, ui);
                        self.refresh_page(ui, false);
                    }
                    Some(Err(error)) => { self.refresh_selection(ui); notice(ui, &error, true); }
                    _ => self.refresh_selection(ui),
                }
            }
            Some(Gesture::ExtendLine(extension)) => {
                let target = extension.endpoint(point);
                if target.distance(extension.endpoint(extension.grab)) < 0.1 {
                    if extension.previewed { self.refresh_ink(ui); }
                    return;
                }
                let before = self.tab.current.clone();
                let item = &mut self.page_mut().items_mut()[extension.index];
                item.move_segment_endpoint(extension.end, target);
                if self.tab.current.document.validate().is_ok() { self.record(before, ui); }
                else { self.tab.current = before; }
                self.refresh_page(ui, false);
            }
            Some(Gesture::Transform(gesture)) if gesture.start.distance(point) >= 0.6 => {
                let transform = gesture.at(point);
                if gesture.rotation.is_some() {
                    if !self.commit_rotation(gesture.index, transform.anchor, transform.radians, ui) {
                        notice(ui, "La rotation dépasse les limites du tableau.", true);
                    }
                    return;
                }
                let before = self.tab.current.clone();
                let mut moved = self.page().items[gesture.index].clone();
                let item = &mut moved;
                if gesture.resize.is_some() && gesture.text_box {
                    resize_text_box(&self.renderer, item, transform.anchor, transform.scale);
                } else if gesture.resize.is_some() {
                    item.resize(transform.anchor, transform.scale);
                } else {
                    item.translate(transform.shift);
                }
                self.page_mut().items_mut()[gesture.index] = moved;
                if self.tab.current.document.validate().is_err() {
                    self.tab.current = before;
                    self.refresh_ink(ui);
                    return;
                }
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
            Some(Gesture::Transform(TransformGesture { sprite: Some(_), .. })) => self.refresh_ink(ui),
            Some(Gesture::Erase { before, changed: true }) => {
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
            _ => {}
        }
    }

    fn abort(&mut self, ui: &TbiWan) {
        ui.set_marquee_visible(false);
        if let Some((_, _, point, _)) = self.instrument_drag {
            self.finish_instrument(point.x, point.y, true, ui);
        }
        let clear_curve = self.curve_chord.take().is_some();
        if clear_curve { ui.set_local_draft(Image::default()); }
        if clear_curve { notice(ui, "", false); }
        self.ink_guide = None;
        if let Some(gesture) = self.gesture.take() {
            if let Gesture::Erase { before, .. } = gesture {
                self.tab.current = before;
            }
            self.refresh_ink(ui);
        }
    }

    fn rename(&mut self, ui: &TbiWan) {
        self.dialog = Some(Dialog::Rename);
        ui.set_entry(self.tab.current.document.title.as_str().into());
        ui.set_dialog_title("Renommer le tableau".into());
        ui.set_dialog_action("Renommer".into());
        ui.set_dialog(2);
    }

    fn edit_selected_text(&mut self, ui: &TbiWan) {
        let Some(index) = self.selected else { return };
        if self.page().items.get(index).is_some_and(|item| item.activity().is_some() && !item.locked()) {
            self.edit_activity(index, ui);
            return;
        }
        if let Some(Item::Text { text, style, size, color, .. }) = self.page().items.get(index).map(Item::unrotated) {
            let spans = style.as_ref().map(|style| style.editable_spans(text, *size, *color)).unwrap_or_default();
            let draft = text_format::Draft::new(text, &spans);
            ui.set_entry(text.as_str().into());
            ui.set_editing_object(true);
            ui.set_formula_mode(style.as_ref().is_some_and(|style| style.equation));
            ui.set_entry_custom(ui.get_formula_mode() || !spans.is_empty());
            self.text_draft = draft;
            self.dialog = Some(Dialog::EditText(index));
            self.refresh_text_entry(ui);
            self.refresh_ink(ui);
            ui.set_dialog(1);
            ui.invoke_reset_entry_selection();
            self.edit_preview(ui);
            ui.invoke_focus_entry();
        }
    }

    fn start_ocr(&mut self, index: usize, ui: &TbiWan) {
        if self.ocr_job.is_some() {
            notice(ui, "Reconnaissance OCR en cours.", false);
            return;
        }
        let Some((image, placement)) = self.page().items.get(index).and_then(Item::raster_geometry) else { return };
        if placement.video_mp4.is_some() || self.page().items[index].locked() { return; }
        let image = image.clone();
        let (sender, result) = std::sync::mpsc::channel();
        if let Err(error) = std::thread::Builder::new().name("tbiwan-ocr".into()).spawn(move || {
            let _ = sender.send(ocr::recognize(&image));
        }) {
            notice(ui, &format!("OCR indisponible. {error}"), true);
            return;
        }
        self.ocr_job = Some(OcrJob { tab: self.active_tab, page: self.tab.current.page,
            revision: self.tab.current.revision, index, result });
        notice(ui, "Reconnaissance OCR en cours…", false);
    }

    fn poll_ocr(&mut self, ui: &TbiWan) {
        if self.gesture.is_some() || self.dialog.is_some() { return; }
        let Some(job) = &self.ocr_job else { return };
        use std::sync::mpsc::TryRecvError;
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err("La reconnaissance OCR a été interrompue.".into()),
            Err(TryRecvError::Empty) => return,
        };
        let Some(job) = self.ocr_job.take() else { return };
        if job.tab != self.active_tab || job.page != self.tab.current.page || job.revision != self.tab.current.revision {
            notice(ui, "La page a changé pendant l’OCR. Relancez la reconnaissance sur l’image.", true);
            return;
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => { notice(ui, &error, true); return; }
        };
        let Some(item) = self.page().items.get(job.index) else { return };
        let Some((_, placement)) = item.raster_geometry() else { return };
        let mut replacement = item.clone();
        let Item::Raster { image, .. } = replacement.unrotated_mut() else { return; };
        *image = result.cleaned;
        let angle = placement.across.y.atan2(placement.across.x);
        let width = placement.across.x.hypot(placement.across.y);
        let height = placement.down.x.hypot(placement.down.y);
        let count = result.text.len();
        let Some(mut text) = ocr_text_block(&self.renderer, result.text, width, height) else {
            notice(ui, "Le texte reconnu dépasse la capacité d’un bloc.", true);
            return;
        };
        text.translate(placement.origin);
        if angle.abs() > 0.0001 { text.rotate_by(placement.origin, angle); }
        let inserted = vec![replacement, text];
        let preview = Item::Collection { members: inserted.clone(), locked: false, grouped: true };
        let (image, _, _) = self.renderer.sprite(&preview, self.view.preview_density());
        ui.set_ocr_review_image(as_image(image));
        ui.set_ocr_review_summary(format!("{count} élément(s) de texte reconnu(s). Vérifiez le texte et son rendu avant de remplacer l’image.").into());
        self.ocr_review = Some((job, inserted));
        self.dialog = Some(Dialog::OcrReview);
        ui.set_ocr_review_open(true);
    }

    fn accept_ocr(&mut self, ui: &TbiWan) {
        let Some((job, inserted)) = self.ocr_review.take() else { return };
        if job.tab != self.active_tab || job.page != self.tab.current.page || job.revision != self.tab.current.revision { return; }
        let before = self.tab.current.clone();
        self.page_mut().items_mut().splice(job.index..=job.index, inserted);
        if self.tab.current.document.validate().is_err() {
            self.tab.current = before;
            notice(ui, "Le texte OCR dépasse les limites de la page.", true);
            return;
        }
        self.select_tool(0, ui);
        self.selected = Some(job.index + 1);
        self.multiple.clear();
        self.multi_frame = None;
        self.record(before, ui);
        self.refresh_page(ui, false);
        notice(ui, "Double-cliquez sur le texte reconnu pour le modifier.", false);
    }

    fn double_click(&mut self, x: f32, y: f32, ui: &TbiWan) {
        if self.dialog.is_some() || !self.multiple.is_empty() { return; }
        let point = self.pointer_position(x, y);
        let Some(index) = self.item_at(point) else { return };
        let item = &self.page().items[index];
        if item.locked() { return; }
        let previous_table = table::from_legacy(item);
        if let Some((cell, text, [a,b])) = table::cell_at(previous_table.as_ref().unwrap_or(item), point) {
            let at = a - self.view.origin;
            let size = b - a;
            ui.set_cell_x(at.x / self.view.extent.x);
            ui.set_cell_y(at.y / self.view.extent.y);
            ui.set_cell_width(size.x / self.view.extent.x);
            ui.set_cell_height(size.y / self.view.extent.y);
            ui.set_entry(text.into());
            self.dialog = Some(Dialog::TableCell(index, cell));
            ui.set_dialog(6);
        } else if item.raster_geometry().is_some_and(|(_, placement)| placement.video_mp4.is_none()) {
            self.start_ocr(index, ui);
        } else {
            self.selected = Some(index);
            self.edit_selected_text(ui);
        }
    }

    fn selection_action(&mut self, action: i32, ui: &TbiWan) {
        if let Some(Dialog::EditText(index)) = self.dialog {
            let removed = ui.get_entry().trim().is_empty();
            self.accept_inline_text(ui);
            if removed || index >= self.page().items.len() { return; }
            self.selected = Some(index);
            self.refresh_selection(ui);
            if action == 0 { return; }
        }
        self.abort(ui);
        let Some(index) = self.selected else { return };
        if index >= self.page().items.len() { return; }
        if action == 11 {
            if self.multiple.is_empty() && !self.page().items[index].locked() { self.edit_activity(index, ui); }
            return;
        }
        if (12..=19).contains(&action) {
            self.align_selection(action, ui);
            return;
        }
        if action >= 8 || !self.multiple.is_empty() {
            self.selection_set_action(action, ui);
            return;
        }
        if self.page().items[index].locked() && action != 5 { return; }
        if action == 7 {
            if let Some(Activity::Media { ext, name, data }) = self.page().items[index].activity().cloned() {
                self.open_media(index, ext, &name, &data, ui);
                return;
            }
            if let Some((_, placement)) = self.page().items[index].raster_geometry()
                && let Some(mp4) = placement.video_mp4 {
                self.open_media(index, media::Format::Mp4, "Vidéo Flipchart", &mp4, ui);
            }
            return;
        }
        if action == 5 || action == 6 {
            self.clipboard = Some(vec![self.page().items[index].clone()]);
            #[cfg(all(windows, not(test)))]
            if let Item::Raster { image, .. } = self.page().items[index].unrotated() {
                use base64::Engine;
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(image.as_bytes())
                    && let Err(error) = files::copy_image(ui.window(), &bytes) {
                    notice(ui, &error, true);
                }
            }
            self.copied_at = files::clipboard_revision();
            if action == 5 { return; }
        }
        if action == 0 {
            self.edit_selected_text(ui);
            return;
        }
        let count = self.page().items.len();
        let before = self.tab.current.clone();
        match action {
            1 => {
                let mut copy = self.page().items[index].clone();
                copy.translate(Point { x: 24.0, y: 24.0 });
                self.page_mut().items_mut().insert(index + 1, copy);
                self.selected = Some(index + 1);
            }
            2 if index + 1 < count => {
                let item = self.page_mut().items_mut().remove(index);
                self.page_mut().items_mut().push(item);
                self.selected = Some(count - 1);
            }
            3 if index > 0 => {
                let item = self.page_mut().items_mut().remove(index);
                self.page_mut().items_mut().insert(0, item);
                self.selected = Some(0);
            }
            4 | 6 => {
                self.page_mut().items_mut().remove(index);
                self.selected = None;
                self.multiple.clear();
                self.multi_frame = None;
            }
            _ => return,
        }
        self.record(before, ui);
        self.refresh_page(ui, false);
    }

    fn align_selection(&mut self, action: i32, ui: &TbiWan) {
        let horizontal = matches!(action, 12..=14 | 18);
        let distribute = action >= 18;
        let mut objects = self.multiple.iter().filter_map(|&index| {
            let item = self.page().items.get(index)?;
            if item.locked() { return None; }
            let [a,b] = self.bounds(item);
            let coord = |point: Point| if horizontal { point.x } else { point.y };
            Some((index, coord(a), coord(b)))
        }).collect::<Vec<_>>();
        if objects.len() < if distribute { 3 } else { 2 } { return; }
        if distribute { objects.sort_by(|a,b| a.1.total_cmp(&b.1)); }
        let min = objects.iter().map(|(_,a,_)| *a).fold(f32::INFINITY, f32::min);
        let max = objects.iter().map(|(_,_,b)| *b).fold(f32::NEG_INFINITY, f32::max);
        let size: f32 = objects.iter().map(|(_,a,b)| b-a).sum();
        let gap = (max - min - size) / (objects.len() - 1) as f32;
        let before = self.tab.current.clone();
        let mut next = min;
        let mut moved = false;
        for (index,a,b) in objects {
            let shift = match action {
                12 | 15 => min - a,
                13 | 16 => (min + max - a - b) / 2.0,
                14 | 17 => max - b,
                _ => next - a,
            };
            next += b - a + gap;
            if shift.abs() > 0.001 {
                let delta = if horizontal { p(shift, 0.0) } else { p(0.0, shift) };
                self.page_mut().items_mut()[index].translate(delta);
                moved = true;
            }
        }
        if moved && self.tab.current.document.validate().is_ok() {
            self.multi_frame = None;
            self.record(before, ui);
            self.refresh_page(ui, false);
        } else { self.tab.current = before; }
    }

    fn selection_set_action(&mut self, action: i32, ui: &TbiWan) {
        let indices = if self.multiple.is_empty() { self.selected.into_iter().collect::<Vec<_>>() } else { self.multiple.clone() };
        let Some(&first) = indices.first() else { return };
        if indices.len() > 1 && matches!(action, 5 | 6) {
            let items = &self.page().items;
            if action == 6 && indices.iter().any(|&index| items[index].locked()) { return; }
            let members = indices.iter().map(|&index| items[index].clone()).collect();
            self.clipboard = Some(members);
            self.copied_at = files::clipboard_revision();
            if action == 5 { return; }
        }
        let before = self.tab.current.clone();
        let items = self.page_mut().items_mut();
        match action {
            4 | 6 if indices.len() > 1 => {
                for &index in indices.iter().rev() { items.remove(index); }
                self.selected = None;
                self.multiple.clear();
                self.multi_frame = None;
            }
            8 if indices.len() > 1 => {
                let mut members = indices.iter().rev().map(|&index| items.remove(index)).collect::<Vec<_>>();
                members.reverse();
                items.insert(first, Item::Collection { members, locked: false, grouped: true });
                self.selected = Some(first);
                self.multiple.clear();
                self.multi_frame = None;
            }
            9 if indices.len() == 1 && items[first].is_group() && !items[first].locked() => {
                let children = items.remove(first).into_members();
                let end = first + children.len();
                items.splice(first..first, children);
                self.multi_frame = None;
                self.multiple = (first..end).collect();
                self.selected = Some(first);
            }
            10 => {
                let locked = indices.iter().any(|&i| !items[i].locked());
                for index in indices { items[index].set_locked(locked); }
                self.multiple.clear();
                self.multi_frame = None;
            }
            _ => return,
        };
        self.record(before, ui);
        self.refresh_page(ui, false);
    }

    fn paste_item(&mut self, ui: &TbiWan) {
        self.insert_media(0, -1.0, -1.0, ui);
    }

    fn insert_media(&mut self, action: i32, x: f32, y: f32, ui: &TbiWan) {
        ui.set_palette_menu(0);
        if ui.get_dialog() == 1 { self.accept_inline_text(ui); }
        if ui.get_dialog() != 0 { return; }
        let at = (x >= 0.0 && y >= 0.0).then(|| self.view.point(x,y));
        let items = if action == 0 && let Some(items) = &self.clipboard && self.copied_at == files::clipboard_revision() {
            let mut items = items.clone();
            let delta = at.and_then(|point| {
                items.iter().map(|item| self.bounds(item)[0])
                    .reduce(|a, b| p(a.x.min(b.x), a.y.min(b.y))).map(|origin| point - origin)
            }).unwrap_or(p(24.0, 24.0));
            for item in &mut items { item.translate(delta); }
            items
        } else {
            let bytes = if action == 1 {
                files::pick(ui.window(), Picker::InsertImage, "").and_then(|path| path.map(|p| files::image_bytes(&p)).transpose())
            } else { files::clipboard_image() };
            match bytes {
                Ok(Some(bytes)) => match self.image_item(bytes, at) { Ok(item) => vec![item], Err(error) => return notice(ui,&error,true) },
                Ok(None) if action == 0 => return notice(ui,"Aucune image à coller dans le presse-papiers.",false),
                Ok(None) => return,
                Err(error) => return notice(ui,&error,true),
            }
        };
        self.select_tool(0, ui);
        let before = self.tab.current.clone();
        self.selected = Some(self.page().items.len());
        self.page_mut().items_mut().extend(items);
        self.record(before, ui);
        self.refresh_page(ui, false);
    }

    fn image_item(&self, bytes: Vec<u8>, at: Option<Point>) -> Result<Item,String> {
        use base64::Engine;
        let picture = render::decode_image(&bytes).map_err(|e| format!("Image illisible. {e}"))?;
        let (w,h) = (picture.width() as f32,picture.height() as f32);
        let extent = self.view.extent;
        let scale = (extent.x * 0.8 / w).min(extent.y * 0.8 / h).min(1.0);
        let size = p(w * scale,h * scale);
        let min = self.view.origin;
        let start = at.unwrap_or_else(|| min.offset(p((extent.x-size.x)*0.5,(extent.y-size.y)*0.5)));
        let start = p(start.x.clamp(min.x,min.x+extent.x-size.x), start.y.clamp(min.y,min.y+extent.y-size.y));
        let bytes = if bytes.starts_with(b"BM") { picture.encode_png().map_err(|e| e.to_string())? } else { bytes };
        Ok(Item::Raster { start, end: start.offset(size), image: base64::engine::general_purpose::STANDARD.encode(bytes).into(), placement: None })
    }

    fn import_report(&mut self, ui: &TbiWan) {
        if let Some(report) = &self.tab.current.document.import_note {
            self.dialog = None;
            ui.set_dialog_title("Ouverture du Flipchart".into());
            ui.set_dialog_body(report.as_str().into());
            ui.set_dialog_action("Continuer".into());
            ui.set_dialog(5);
        }
    }

    fn entry_format(ui: &TbiWan) -> text_format::Format {
        let color = ui.get_entry_color();
        text_format::Format {
            family: ui.get_entry_font().as_str().into(),
            size: ui.get_entry_size().clamp(8.0, 200.0),
            color: [color.red(), color.green(), color.blue()],
            bold: ui.get_entry_bold(), italic: ui.get_entry_italic(), underline: ui.get_entry_underline(),
        }
    }

    fn set_entry_format(ui: &TbiWan, format: &text_format::Format) {
        ui.set_entry_font(format.family.as_ref().into());
        ui.set_entry_size(format.size);
        let [r, g, b] = format.color;
        ui.set_entry_color(slint::Color::from_rgb_u8(r, g, b));
        ui.set_entry_bold(format.bold);
        ui.set_entry_italic(format.italic);
        ui.set_entry_underline(format.underline);
    }

    fn format_text(&mut self, kind: i32, value: f32, family: &str, ui: &TbiWan) {
        use text_format::Change;
        if ui.get_dialog() != 1 { return; }
        let mut base = Self::entry_format(ui);
        let a = ui.get_entry_anchor().max(0) as usize;
        let b = ui.get_entry_cursor().max(0) as usize;
        self.text_draft.sync(ui.get_entry().as_str());
        let shown = if a != b { self.text_draft.format_at(a, b, &base) } else { base.clone() };
        let change = match kind {
            0 => Change::Bold(!shown.bold),
            1 => Change::Italic(!shown.italic),
            2 => Change::Underline(!shown.underline),
            3 => {
                let Some(&color) = self.settings.colors.get(value as usize) else { return };
                Change::Color(color)
            }
            4 => Change::Family(family.into()),
            5 => Change::Size(value.clamp(8.0, 200.0)),
            _ => return,
        };
        self.text_draft.apply(a, b, &mut base, change);
        Self::set_entry_format(ui, &base);
        self.edit_preview(ui);
    }

    fn entry_style(&self, ui: &TbiWan, text: &str, base: &text_format::Format) -> document::ImportedTextStyle {
        let formula = ui.get_formula_mode();
        let width = ui.get_entry_width_fraction() * self.view.extent.x;
        let mut style = document::ImportedTextStyle {
            width: if width > 0.0 { width } else { 10_000.0 },
            height: 0.0,
            family: base.family.to_string(), bold: base.bold, italic: base.italic, underline: base.underline, equation: formula,
            alignment: match ui.get_entry_alignment() { 1 => document::TextAlignment::Center, 2 => document::TextAlignment::Right, _ => document::TextAlignment::Left },
            spans: if formula { Vec::new() } else { self.text_draft.spans(text.len()) }, native_layout: None,
        };
        if formula {
            let layout = self.renderer.equation_layout(text, base.size);
            style.width = layout.width.max(base.size);
            style.height = layout.height.max(base.size);
        } else {
            if width <= 0.0 {
                style.alignment = document::TextAlignment::Left;
            }
            let measured = self.renderer.edit_layout(text, base.size, base.color, &style, self.view)
                .map_or(p(0.0, base.size * 1.2), |layout| layout.dimensions());
            if width <= 0.0 {
                style.width = (measured.x + base.size * 0.25).max(base.size * 1.8);
                style.alignment = match ui.get_entry_alignment() {
                    1 => document::TextAlignment::Center, 2 => document::TextAlignment::Right, _ => document::TextAlignment::Left,
                };
            }
            style.height = measured.y.max(ui.get_entry_height_fraction() * self.view.extent.y);
        }
        style.width = style.width.clamp(1.0, 10_000.0);
        style.height = style.height.clamp(1.0, 10_000.0);
        style
    }

    fn positioned_entry_style(&self, text: &str, base: &text_format::Format, style: &document::ImportedTextStyle)
        -> Option<document::ImportedTextStyle> {
        let Some(Dialog::EditText(index)) = self.dialog else { return None };
        let Item::Text { text: previous, size, color, style: Some(original), .. } = self.page().items.get(index)?.unrotated()
            else { return None };
        let native = original.native_for(previous, *color)?;
        // Native Flipchart layouts can contain typography that the text editor doesn't represent.
        if !native.encoded_runs.is_empty() || *color != base.color || (*size).clamp(8.0, 200.0) != base.size
            || original.family != base.family.as_ref() || original.bold != base.bold || original.italic != base.italic
            || original.underline != base.underline || original.alignment != style.alignment { return None; }
        let spans = original.editable_spans(previous, *size, *color);
        if previous == text {
            return (spans.as_ref() == style.spans).then(|| original.clone());
        }
        // OCR positions each word independently. Keep those anchors when correcting words
        // or numbers in place, including in OCR blocks saved with earlier versions.
        if !native.html.is_empty() { return None; }
        let mut expected = text_format::Draft::new(previous, &spans);
        expected.sync(text);
        if expected.spans(text.len()) != style.spans { return None; }
        let mut native = native.clone();
        let mut old_words = previous.split_whitespace();
        let mut new_words = text.split_whitespace();
        // Keep the original reading order and line breaks. Structural edits use flowing text.
        if !previous.lines().map(|line| line.split_whitespace().count())
            .eq(text.lines().map(|line| line.split_whitespace().count())) { return None; }
        for run in &mut native.runs {
            if old_words.next() != Some(run.text.as_str()) { return None; }
            run.text = new_words.next()?.into();
        }
        if old_words.next().is_some() || new_words.next().is_some() { return None; }
        native.source_text = text.to_owned();
        let mut result = original.clone();
        result.spans = style.spans.clone();
        result.native_layout = Some(native.into());
        Some(result)
    }

    fn edit_hit(&mut self, x: f32, y: f32, down: bool, ui: &TbiWan) -> i32 {
        if ui.get_dialog() != 1 || ui.get_formula_mode() { return -1; }
        let text = ui.get_entry();
        self.text_draft.sync(text.as_str());
        let format = Self::entry_format(ui);
        let style = self.entry_style(ui, text.as_str(), &format);
        let style = self.positioned_entry_style(&text, &format, &style).unwrap_or(style);
        let position = self.view.point(ui.get_entry_x(), ui.get_entry_y());
        let local = self.view.point(x, y).rotate(position, -ui.get_entry_angle().to_radians()) - position;
        if down && (local.x < -5.0 || local.y < -5.0 || local.x > style.width + 5.0 || local.y > style.height + 5.0) {
            self.accept_inline_text(ui);
            return -1;
        }
        if let Some(layout) = self.renderer.positioned_edit(&text, format.size, format.color, &style, self.view) {
            return layout.hit(local) as i32;
        }
        self.renderer.edit_layout(text.as_str(), format.size, format.color, &style, self.view)
            .map_or(0, |layout| layout.hit(local) as i32)
    }

    fn edit_preview(&mut self, ui: &TbiWan) {
        if ui.get_dialog() != 1 { return; }
        let text = ui.get_entry().to_string();
        self.text_draft.sync(&text);
        let base = Self::entry_format(ui);
        let angle = ui.get_entry_angle().to_radians();
        let formula = ui.get_formula_mode();
        let a = ui.get_entry_anchor().max(0) as usize;
        let b = ui.get_entry_cursor().max(0) as usize;
        let shown = if a != b && !formula { self.text_draft.format_at(a, b, &base) } else { base.clone() };
        ui.set_format_display(TextFormatDisplay {
            family: shown.family.as_ref().into(), size: shown.size, bold: shown.bold, italic: shown.italic, underline: shown.underline,
            ink: slint::Color::from_rgb_u8(shown.color[0], shown.color[1], shown.color[2]),
        });
        let style = self.entry_style(ui, &text, &base);
        let style = self.positioned_entry_style(&text, &base, &style).unwrap_or(style);
        let positioned = self.renderer.positioned_edit(&text, base.size, base.color, &style, self.view);
        let custom = positioned.is_some() || formula || angle.abs() >= 0.0001 || base.underline || !style.spans.is_empty();
        ui.set_entry_custom(custom);
        let position = self.view.point(ui.get_entry_x(), ui.get_entry_y());
        let (width, height) = if formula {
            (
                style.width.max(base.size * 1.8).max(ui.get_entry_width_fraction() * self.view.extent.x),
                style.height.max(ui.get_entry_height_fraction() * self.view.extent.y),
            )
        } else {
            (style.width, style.height)
        };
        let pad = 3.0;
        let bounds = [p(-pad, -pad), p(width + pad, -pad), p(width + pad, height + pad), p(-pad, height + pad)]
            .map(|local| position.offset(local).rotate(position, angle));
        let min = bounds.into_iter().reduce(|a, b| p(a.x.min(b.x), a.y.min(b.y))).unwrap();
        let max = bounds.into_iter().reduce(|a, b| p(a.x.max(b.x), a.y.max(b.y))).unwrap();
        self.set_selection_bounds([min, max], ui);
        if custom || ui.get_editing_object() {
            self.show_selection_corners(bounds, ui);
        }
        if !custom || (formula && text.is_empty()) {
            ui.set_entry_preview(Image::default());
            ui.set_formula_preview(Image::default());
            return;
        }

        let layout = (!formula).then(|| self.renderer.edit_layout(&text, base.size, base.color, &style, self.view)).flatten();
        let mut item = Item::Text { position, text, color: base.color, size: base.size, style: Some(style) };
        ui.set_formula_preview(if formula { as_image(self.renderer.text_sample(&item)) } else { Image::default() });
        if positioned.is_some() || layout.is_some() {
            let mut members = Vec::new();
            if a != b {
                let highlights = if let Some(layout) = &positioned { layout.highlights(a.min(b), a.max(b)) }
                    else { layout.as_ref().unwrap().highlights(a.min(b), a.max(b)) };
                members.extend(highlights.into_iter().map(|[start,end]| Item::Panel {
                    start: position.offset(start), end: position.offset(end), color: [202, 225, 251], activity: None, appearance: None,
                }));
            }
            members.push(item);
            if a == b && ui.get_caret_visible() && ui.get_caret_phase() {
                let points = if let Some(layout) = &positioned { layout.caret(b) } else { layout.as_ref().unwrap().caret(b) };
                let points = points.map(|point| position.offset(point));
                members.push(Item::Stroke {
                    points: points.into(), color: base.color, width: (base.size * 0.044).max(1.0), marker: false,
                });
            }
            item = Item::Collection { members, locked: false, grouped: false };
        }
        if angle.abs() > 0.0001 { item.rotate_by(position, angle); }
        let (image, origin, extent) = self.renderer.sprite(&item, self.view);
        ui.set_entry_preview_x(origin.x / self.view.extent.x);
        ui.set_entry_preview_y(origin.y / self.view.extent.y);
        ui.set_entry_preview_w(extent.x / self.view.extent.x);
        ui.set_entry_preview_h(extent.y / self.view.extent.y);
        ui.set_entry_preview(as_image(image));
    }

    fn persist_preferences(&mut self, _ui: &TbiWan) {
        self.settings.pen_color = self.color;
        self.settings.pen_width = self.width;
        self.settings.shape_fill = self.shape_fill;
        #[cfg(not(test))]
        if let Err(message) = self.settings.save() {
            notice(_ui, &message, true);
        }
    }

    fn remember_text_preferences(&mut self, ui: &TbiWan) {
        if ui.get_formula_mode() {
            self.settings.formula_size = Some(ui.get_entry_size().clamp(8.0, 200.0));
            self.persist_preferences(ui);
            return;
        }
        self.settings.text = settings::TextPreferences {
            family: ui.get_entry_font().to_string(), size: ui.get_entry_size().clamp(8.0, 200.0),
            color: [ui.get_entry_color().red(), ui.get_entry_color().green(), ui.get_entry_color().blue()],
            bold: ui.get_entry_bold(), italic: ui.get_entry_italic(), underline: ui.get_entry_underline(),
            alignment: ui.get_entry_alignment(),
        };
        self.persist_preferences(ui);
    }

    fn search_pdf(&mut self, ui: &TbiWan) {
        if !self.tab.current.document.pages.iter().any(|page| page.pdf_page.is_some()) { return; }
        self.dialog = Some(Dialog::PdfSearch);
        ui.set_dialog_title("Rechercher dans le PDF".into());
        ui.set_dialog_action("Rechercher".into());
        ui.set_pdf_feedback("".into());
        ui.set_entry(self.pdf_query.as_str().into());
        ui.set_dialog(7);
    }

    fn find_pdf(&mut self, text: &str, ui: &TbiWan) {
        let normalize = |text: &str| text.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" ");
        let query = normalize(text);
        if query.is_empty() { return; }
        let current = self.tab.current.page;
        let pages = &self.tab.current.document.pages;
        let start = usize::from(self.pdf_query == query);
        let matching = (start..start + pages.len()).map(|offset| (current + offset) % pages.len())
            .find(|&index| pages[index].pdf_text.as_deref().is_some_and(|text| normalize(text).contains(&query)));
        if let Some(index) = matching {
            self.pdf_query = query;
            self.dialog = None;
            ui.set_dialog(0);
            self.select_page(index as i32, ui);
        } else {
            ui.set_pdf_feedback(if pages.iter().any(|page| page.pdf_text.is_some()) { "Aucun résultat." }
                else { "Ce PDF ne contient pas de texte recherchable." }.into());
        }
    }

    fn confirm(&mut self, text: &str, ui: &TbiWan) {
        if matches!(self.dialog, Some(Dialog::PdfSearch)) {
            self.find_pdf(text, ui);
            return;
        }
        let text: String = text.chars().take(8000).collect();
        let dialog = self.dialog;
        let base = Self::entry_format(ui);
        let size = base.size;
        let color = base.color;
        let mut next_style = None;
        let nonblank = !text.trim().is_empty();
        if nonblank && matches!(dialog, Some(Dialog::Text(..) | Dialog::EditText(_))) {
            self.text_draft.sync(&text);
            let style = self.entry_style(ui, &text, &base);
            next_style = Some(self.positioned_entry_style(&text, &base, &style).unwrap_or(style));
            self.remember_text_preferences(ui);
        }
        self.dialog = None;
        ui.set_dialog(0);
        ui.set_editing_object(false);
        match dialog {
            Some(Dialog::Text(position, _)) if nonblank => {
                let before = self.tab.current.clone();
                let mut item = Item::Text { position, text, color, size, style: next_style };
                let angle = ui.get_entry_angle().to_radians();
                if angle.abs() > 0.0001 { item.rotate_by(position, angle); }
                self.page_mut().items_mut().push(item);
                self.record(before, ui);
                self.refresh_page(ui, false);
            }
            Some(Dialog::EditText(index)) => {
                let before = self.tab.current.clone();
                if !nonblank && index < self.page().items.len() {
                    self.page_mut().items_mut().remove(index);
                    self.record(before, ui);
                } else if let Some(original) = self.page().items.get(index).cloned() {
                    let mut replacement = original.clone();
                    let previous_angle = match &original {
                        Item::Rotated { radians, .. } => *radians, _ => 0.0,
                    };
                    let at = match original.unrotated() {
                        Item::Text { position, .. } => match original {
                            Item::Rotated { center, radians, .. } => position.rotate(center, radians),
                            _ => *position,
                        },
                        _ => return,
                    };
                    let Item::Text { text: content, color: old_color, size: old_size, style, .. } = replacement.unrotated_mut() else { return };
                    let Some(next) = next_style else { return };
                    let changes_style = match style.as_ref() {
                        Some(previous) => previous.family != next.family || previous.bold != next.bold
                            || previous.italic != next.italic || previous.underline != next.underline
                            || previous.alignment != next.alignment || previous.equation != next.equation
                            || previous.editable_spans(content, *old_size, *old_color).as_ref() != next.spans,
                        None => next.bold || next.italic || next.underline || next.family != "Segoe UI"
                            || next.alignment != document::TextAlignment::Left || !next.spans.is_empty(),
                    };
                    if *content != text || *old_color != color || *old_size != size || changes_style {
                        *content = text;
                        *old_color = color;
                        *old_size = size;
                        *style = Some(next);
                    }
                    let delta = ui.get_entry_angle().to_radians() - previous_angle;
                    if delta.sin().abs() > 0.0001 || delta.cos() < 0.99999 { replacement.rotate_by(at, delta); }
                    if replacement != original {
                        self.page_mut().items_mut()[index] = replacement;
                        self.record(before, ui);
                    }
                }
                self.selected = None;
                self.multiple.clear();
                self.multi_frame = None;
                self.refresh_page(ui, false);
            }
            Some(Dialog::OcrReview) => {
                ui.set_ocr_review_open(false);
                self.accept_ocr(ui);
                ui.set_ocr_review_image(Image::default());
            }
            Some(Dialog::TableCell(index, cell)) => {
                let before = self.tab.current.clone();
                let replacement: String = text.trim().chars().take(240).collect();
                let Some(item) = self.page_mut().items_mut().get_mut(index) else { return };
                if !replacement.is_empty() && let Some(table) = table::from_legacy(item) { *item = table; }
                let Item::Table { cells, .. } = item.unrotated_mut() else { return };
                if cells.get(&cell).map_or("", String::as_str) != replacement {
                    if replacement.is_empty() { cells.remove(&cell); }
                    else { cells.insert(cell, replacement); }
                    self.record(before, ui);
                    self.refresh_page(ui, false);
                }
            }
            Some(Dialog::Rename) if !text.is_empty() && text != self.tab.current.document.title => {
                let before = self.tab.current.clone();
                self.tab.current.document.title = text.chars().take(90).collect();
                self.record(before, ui);
                self.refresh_info(ui);
            }
            Some(Dialog::CloseTab(index)) => self.close_tab(index, ui),
            Some(Dialog::CloseNext(index)) => {
                self.close_tab(index, ui);
                self.prompt_next_close(ui);
            }
            _ => {}
        }
    }

    fn cancel(&mut self, ui: &TbiWan) {
        if self.ocr_review.take().is_some() {
            ui.set_ocr_review_open(false);
            ui.set_ocr_review_image(Image::default());
        }
        let editing = matches!(self.dialog.take(), Some(Dialog::EditText(_)));
        ui.set_dialog(0);
        ui.set_editing_object(false);
        if editing {
            self.refresh_ink(ui);
        }
    }

    fn accept_inline_text(&mut self, ui: &TbiWan) {
        if matches!(self.dialog, Some(Dialog::Text(..) | Dialog::EditText(_))) {
            self.confirm(&ui.get_entry(), ui);
        }
    }

    fn confirm_discard(&mut self, dialog: Dialog, ui: &TbiWan) {
        self.dialog = Some(dialog);
        ui.set_dialog_title("Enregistrer les modifications ?".into());
        let body = match dialog {
            Dialog::CloseTab(index) | Dialog::CloseNext(index) =>
                self.tab_at(index).current.document.title.clone(),
            _ => return,
        };
        ui.set_dialog_body(body.into());
        ui.set_dialog_action("Sans enregistrer".into());
        ui.set_dialog(4);
    }

    fn request_window_close(&mut self, ui: &TbiWan) -> CloseRequestResponse {
        self.persist_preferences(ui);
        self.close_media(ui);
        self.accept_inline_text(ui);
        self.abort(ui);
        if self.workspace_dirty() {
            self.prompt_next_close(ui);
            CloseRequestResponse::KeepWindowShown
        } else {
            CloseRequestResponse::HideWindow
        }
    }

    fn prompt_next_close(&mut self, ui: &TbiWan) {
        if let Some(index) = (0..self.tabs.len()).find(|&index| self.tab_at(index).dirty()) {
            self.select_tab(index, ui);
            self.confirm_discard(Dialog::CloseNext(index), ui);
        } else {
            let _ = slint::quit_event_loop();
        }
    }

    fn save_before_close(&mut self, ui: &TbiWan) {
        let Some(dialog @ (Dialog::CloseTab(index) | Dialog::CloseNext(index))) = self.dialog else { return };
        self.select_tab(index, ui);
        let use_flipchart = self.tab.filename.is_none() && self.tab.original_flipchart.is_some();
        self.save(use_flipchart, ui);
        if self.tab_at(index).dirty() { return; }
        self.dialog = None;
        ui.set_dialog(0);
        self.close_tab(index, ui);
        if matches!(dialog, Dialog::CloseNext(_)) { self.prompt_next_close(ui); }
    }

    fn window_action(&mut self, action: i32, ui: &TbiWan) {
        match action {
            0 => { ui.window().with_winit_window(|native| native.drag_window()); }
            1 => ui.window().set_minimized(true),
            2 => {
                ui.window().with_winit_window(|native| {
                    let maximize = !native.is_maximized();
                    native.set_maximized(maximize);
                    ui.set_window_maximized(maximize);
                });
            }
            3 if self.request_window_close(ui) == CloseRequestResponse::HideWindow => {
                let _ = slint::quit_event_loop();
            }
            _ => {}
        }
    }

    fn request_open(&mut self, ui: &TbiWan) {
        self.abort(ui);
        match files::pick(ui.window(), Picker::Open, "") {
            Ok(Some(path)) => self.load(&path, ui),
            Ok(None) => {}
            Err(error) => notice(ui, &error, true),
        }
    }

    fn request_new(&mut self, ui: &TbiWan) {
        self.abort(ui);
        let mut document = Document::empty();
        let number = self.untitled_counter + 1;
        document.title.push_str(&format!(" {number}"));
        if self.add_tab(document, None, true, ui) {
            self.untitled_counter = number;
        }
    }

    fn add_tab(&mut self, document: Document, filename: Option<PathBuf>, saved: bool, ui: &TbiWan) -> bool {
        if self.tabs.len() >= TAB_LIMIT {
            notice(ui, "Dix tableaux sont déjà ouverts.", true);
            return false;
        }
        let tab = Tab::new(document, filename, self.next_revision, saved);
        self.next_revision += 1;
        self.tabs[self.active_tab] = Some(std::mem::replace(&mut self.tab, tab));
        self.active_tab = self.tabs.len();
        self.tabs.push(None);
        self.show_tab(ui);
        true
    }

    fn select_tab(&mut self, index: usize, ui: &TbiWan) {
        if index < self.tabs.len() && index != self.active_tab {
            self.abort(ui);
            let next = self.tabs[index].take().expect("onglet inactif");
            self.tabs[self.active_tab] = Some(std::mem::replace(&mut self.tab, next));
            self.active_tab = index;
            self.show_tab(ui);
        }
    }

    fn request_close_tab(&mut self, index: usize, ui: &TbiWan) {
        if index >= self.tabs.len() {
            return;
        }
        self.abort(ui);
        if self.tab_at(index).dirty() {
            self.select_tab(index, ui);
            self.confirm_discard(Dialog::CloseTab(index), ui);
        } else {
            self.close_tab(index, ui);
        }
    }

    fn close_tab(&mut self, index: usize, ui: &TbiWan) {
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.tab = Tab::new(Document::empty(), None, self.next_revision, true);
            self.next_revision += 1;
            self.tabs.push(None);
        } else if index == self.active_tab {
            self.active_tab = index.min(self.tabs.len() - 1);
            self.tab = self.tabs[self.active_tab].take().expect("onglet inactif");
        } else if index < self.active_tab {
            self.active_tab -= 1;
        }
        self.show_tab(ui);
    }

    fn show_tab(&mut self, ui: &TbiWan) {
        if ui.get_projecting() { self.project(false, ui); }
        self.close_media(ui);
        self.pending_activity = None;
        self.pending_link_target = None;
        ui.set_placing_activity(false);
        ui.set_presentation_mode(0);
        self.selected = None;
        self.multiple.clear();
        self.multi_frame = None;
        self.gesture = None;
        notice(ui, "", false);
        self.refresh_document(ui);
    }

    fn load(&mut self, path: &Path, ui: &TbiWan) {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        if let Some(index) = (0..self.tabs.len())
            .find(|&index| self.tab_at(index).filename.as_deref() == Some(path.as_path()))
        {
            self.select_tab(index, ui);
            return;
        }
        match files::open_document(&path) {
            Ok((document, native, original)) => {
                let filename = native.then_some(path);
                if self.tabs.len() == 1
                    && self.tab.filename.is_none()
                    && self.tab.undo.is_empty()
                    && self.tab.redo.is_empty()
                    && self.tab.current.document == Document::empty()
                {
                    self.tab = Tab::new(document, filename, self.next_revision, native);
                    self.next_revision += 1;
                    self.show_tab(ui);
                } else if !self.add_tab(document, filename, native, ui) {
                    return;
                }
                ui.set_has_flipchart_source(original.is_some());
                self.tab.original_flipchart = original.map(|bytes| (self.tab.current.revision, bytes.into()));
                if !native && self.tab.current.document.import_note.is_some() {
                    if self.tab.current.document.import_warning {
                        self.import_report(ui);
                    }
                    notice(ui, "Flipchart ouvert localement", false);
                } else {
                    notice(ui, if native { "Tableau ouvert" } else { "Image ouverte comme fond de page" }, false);
                }
            }
            Err(error) => notice(ui, &error, true),
        }
    }

    fn extract_original(&self, ui: &TbiWan) {
        let Some((_, source)) = &self.tab.original_flipchart else { return };
        let suggested = format!("{} - original.flipchart", files::filename(&self.tab.current.document.title));
        match files::pick(ui.window(), Picker::SaveFlipchart, &suggested) {
            Ok(Some(path)) if has_extension(&path, "flipchart") => {
                let target = path.canonicalize().unwrap_or_else(|_| path.clone());
                if (0..self.tabs.len()).any(|i| self.tab_at(i).filename.as_deref() == Some(&target)) {
                    return notice(ui, "Choisissez un nom distinct du tableau ouvert.", true);
                }
                match files::write(&path, flipchart::original_bytes(source)) {
                    Ok(()) => notice(ui, "Original ActivInspire extrait", false),
                    Err(error) => notice(ui, &error.to_string(), true),
                }
            }
            Ok(Some(_)) => notice(ui, "Choisissez l’extension .flipchart.", true),
            Err(error) => notice(ui, &error, true),
            Ok(None) => {}
        }
    }

    fn save(&mut self, as_flipchart: bool, ui: &TbiWan) {
        self.abort(ui);
        let path = match (&self.tab.filename, as_flipchart) {
            (Some(path), false) => path.clone(),
            _ => {
                let (picker, extension) = if as_flipchart && self.tab.original_flipchart.is_some() { (Picker::SaveFlipchartWithSource, "flipchart") }
                    else if as_flipchart { (Picker::SaveFlipchart, "flipchart") }
                    else { (Picker::Save, "tbiwan") };
                let suggested = format!("{}.{extension}", files::filename(&self.tab.current.document.title));
                match files::pick(ui.window(), picker, &suggested) {
                    Ok(Some(path)) if path.extension().is_none() => path.with_extension(extension),
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(error) => return notice(ui, &error, true),
                }
            }
        };
        let flipchart = has_extension(&path, "flipchart");
        if (as_flipchart && !flipchart) || (!flipchart && !has_extension(&path, "tbiwan")) {
            notice(ui, if as_flipchart { "Choisissez un nom qui se termine par .flipchart." }
                else { "Choisissez un nom qui se termine par .tbiwan ou .flipchart." }, true);
            return;
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
        if self.tabs.iter().flatten().any(|tab| tab.filename.as_ref() == Some(&canonical)) {
            notice(ui, "Ce fichier est déjà ouvert dans un autre onglet.", true);
            return;
        }
        let document = &self.tab.current.document;
        let saved = if flipchart { self.tab.save_flipchart(&path, &self.renderer) }
            else { files::save(&path, document) };
        match saved {
            Ok(()) => {
                self.tab.filename = Some(path.canonicalize().unwrap_or(path));
                self.tab.saved_revision = Some(self.tab.current.revision);
                self.refresh_info(ui);
                notice(ui, "Tableau enregistré", false);
            }
            Err(error) => notice(ui, &error, true),
        }
    }

    fn export_pdf(&mut self, ui: &TbiWan) {
        self.abort(ui);
        let document = &self.tab.current.document;
        let suggested = format!("{}.pdf", files::filename(&document.title));
        match files::pick(ui.window(), Picker::ExportPdf, &suggested) {
            Ok(Some(path)) => {
                let path = if path.extension().is_none() { path.with_extension("pdf") } else { path };
                if !has_extension(&path, "pdf") {
                    return notice(ui, "Choisissez un nom qui se termine par .pdf.", true);
                }
                match files::export_pdf(&path, document, &self.renderer) {
                    Ok(()) => notice(ui, "Tableau exporté en PDF", false),
                    Err(error) => notice(ui, &format!("Export PDF impossible. {error}"), true),
                }
            }
            Err(error) => notice(ui, &error, true),
            Ok(None) => {}
        }
    }

    fn export(&mut self, ui: &TbiWan) {
        self.abort(ui);
        let suggested = format!("{} - Page {}.png", files::filename(&self.tab.current.document.title), self.tab.current.page + 1);
        let path = match files::pick(ui.window(), Picker::Export, &suggested) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => return notice(ui, &error, true),
        };
        if !has_extension(&path, "png") {
            notice(ui, "Choisissez un nom de fichier qui se termine par .png.", true);
            return;
        }
        let result = self.renderer.composite(self.page(), WIDTH).encode_png().map_err(|error| error.to_string())
            .and_then(|bytes| files::write(&path, &bytes).map_err(|error| error.to_string()));
        match result {
            Ok(()) => notice(ui, "Page exportée en PNG", false),
            Err(error) => notice(ui, &format!("Export impossible. {error}"), true),
        }
    }

    fn command(&mut self, key: &str, control: bool, shift: bool, ui: &TbiWan) -> bool {
        use slint::platform::Key;
        let escape = key.chars().eq([char::from(Key::Escape)]);
        if matches!(self.dialog, Some(Dialog::OcrReview)) {
            if escape { self.cancel(ui); }
            return true;
        }
        if ui.get_media_open() && escape {
            self.close_media(ui);
            return true;
        }
        if escape && self.pending_activity.take().is_some() {
            self.pending_link_target = None;
            ui.set_placing_activity(false);
            notice(ui, "", false);
            return true;
        }
        if escape && ui.get_layers_open() {
            ui.set_layers_open(false);
            return true;
        }
        if ui.get_projecting() {
            if escape {
                self.classroom_action(2, ui);
            } else if key.chars().eq([char::from(Key::LeftArrow)]) {
                self.classroom_action(8, ui);
            } else if key.chars().eq([char::from(Key::RightArrow)]) {
                self.classroom_action(9, ui);
            } else if key == " " {
                self.classroom_action(1, ui);
            }
            return true;
        }
        if key.chars().eq([char::from(Key::Escape)]) {
            if ui.get_dialog() > 0 {
                self.cancel(ui);
            } else if self.selected.is_some() || self.gesture.is_some() || self.curve_chord.is_some() {
                self.abort(ui);
                self.selected = None;
                self.multiple.clear();
                self.multi_frame = None;
                self.refresh_ink(ui);
            }
            return true;
        }
        if ui.get_dialog() != 0 {
            return false;
        }
        if key.chars().eq([char::from(Key::F11)]) {
            self.classroom_action(3, ui);
            return true;
        }
        if key.chars().eq([char::from(Key::F2)]) {
            self.edit_selected_text(ui);
            return true;
        }
        if key.chars().eq([char::from(Key::Delete)]) {
            self.selection_action(4, ui);
            return true;
        }
        let key = key.to_ascii_lowercase();
        if control {
            match key.as_str() {
                "f" if ui.get_has_pdf_source() => self.search_pdf(ui),
                "c" => self.selection_action(5, ui),
                "x" => self.selection_action(6, ui),
                "v" => self.paste_item(ui),
                "i" => self.insert_media(1,-1.0,-1.0,ui),
                "n" => self.request_new(ui),
                "w" => self.request_close_tab(self.active_tab, ui),
                "o" => self.request_open(ui),
                "s" => self.save(shift, ui),
                "z" if shift => self.redo(ui),
                "z" => self.undo(ui),
                "y" => self.redo(ui),
                _ => return false,
            }
        } else {
            if key.chars().eq([char::from(Key::PageUp)]) {
                self.select_page(self.tab.current.page as i32 - 1, ui);
                return true;
            }
            if key.chars().eq([char::from(Key::PageDown)]) {
                self.next_page(ui);
                return true;
            }
            let tool = match key.as_str() {
                "v" => Tool::Select, "p" => Tool::Pen, "h" => Tool::Marker, "e" => Tool::Eraser,
                "t" => Tool::Text, "l" => Tool::Line, "a" => Tool::Arrow, "r" => Tool::Rectangle,
                "o" => Tool::Ellipse, "c" => Tool::Compass, _ => return false,
            };
            self.select_tool(Tool::ALL.iter().position(|&candidate| candidate == tool).unwrap() as i32, ui);
        }
        true
    }
}

fn ocr_text_block(renderer: &Renderer, words: Vec<ocr::Text>, width: f32, height: f32) -> Option<Item> {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(words.len());
    let mut previous_line = None;
    let mut start = p(f32::INFINITY, f32::INFINITY);
    let mut end = p(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for word in words {
        let [l,t,r,b] = word.bounds;
        let line = word.line;
        let added = word.text.chars().count() + usize::from(previous_line.is_some());
        // A text object stores at most 8,000 characters, including line breaks.
        if text.len() + added > 8_000 && text.chars().count() + added > 8_000 { return None; }
        let Item::Text { position, text: word, color, size, style: Some(style) } =
            ocr_text_item(renderer, word, p(l*width,t*height), ((r-l)*width).max(1.0), ((b-t)*height).max(1.0))
            else { return None };
        if let Some(previous) = previous_line { text.push(if previous == line { ' ' } else { '\n' }); }
        text.push_str(&word);
        previous_line = Some(line);
        start.x = start.x.min(position.x);
        start.y = start.y.min(position.y);
        end.x = end.x.max(r*width);
        end.y = end.y.max(position.y + style.height).max(b*height);
        runs.push(document::NativeTextRun {
            text: word, baseline: position.offset(p(0.0, renderer.text_ascent(size, &style))),
            advance: (r-l)*width, points: size * 0.75, family: style.family,
            bold: style.bold, italic: style.italic, underline: style.underline, color,
        });
    }
    let size = runs.first()?.points / 0.75;
    let color = runs.first()?.color;
    let width = (end.x - start.x).clamp(1.0, 10_000.0);
    let height = (end.y - start.y).clamp(1.0, 10_000.0);
    let native_layout = document::NativeTextLayout {
        source_text: text.clone(), source_color: color, rect: [start.x, start.y, width, height],
        x_units_per_width: 1.0 / width, y_units_per_size: 1.0 / size,
        runs, encoded_runs: "".into(), html: "".into(),
    };
    let mut style = document::ImportedTextStyle { width, height, bold: native_layout.runs[0].bold, family: "Arial".into(),
        italic: false, underline: false, alignment: document::TextAlignment::Left, equation: false,
        spans: Vec::new(), native_layout: Some(native_layout.into()) };
    style.spans = style.editable_spans(&text, size, color).into_owned();
    Some(Item::Text { position: start, text, color, size, style: Some(style) })
}

fn ocr_text_item(renderer: &Renderer, word: ocr::Text, origin: Point, width: f32, height: f32) -> Item {
    let high = *word.color.iter().max().unwrap_or(&0);
    let low = *word.color.iter().min().unwrap_or(&0);
    let mut style = document::ImportedTextStyle { width: 10_000.0, height, family: "Arial".into(),
        bold: high.saturating_sub(low) > 40, italic: false, underline: false,
        alignment: document::TextAlignment::Left, equation: false, spans: Vec::new(), native_layout: None };
    let measure = |size| renderer.text_ink_bounds(&word.text, size, &style);
    let size = measure(100.0).map_or(height, |[l,t,r,b]| {
        100.0 * (width / (r-l).max(1.0)).min(height / (b-t).max(1.0))
    }).clamp(1.0, 200.0);
    let [l,t,r,b] = measure(size).unwrap_or([0.0,0.0,width,height]);
    let position = origin.offset(p(-l, (height - (b-t)) * 0.5 - t));
    // Fontdue rounds individual advances, so the editable box needs slack above the visible ink width.
    style.width = (width.max(r) + size * 0.5 + word.text.chars().count() as f32).clamp(1.0, 10_000.0);
    style.height = (height + t.max(0.0)).clamp(1.0, 10_000.0);
    Item::Text { position, text: word.text, color: word.color, size, style: Some(style) }
}

fn resize_text_box(renderer: &Renderer, item: &mut Item, anchor: Point, scale: Point) {
    if let Item::Rotated { item, center, radians } = item {
        return resize_text_box(renderer, item, anchor.rotate(*center, -*radians), scale);
    }
    let Item::Text { position, text, size, style, color } = item else { return };
    let delta = *position - anchor;
    *position = anchor.offset(p(delta.x * scale.x, delta.y * scale.y));
    let style = style.get_or_insert_with(|| document::ImportedTextStyle {
        width: renderer.text_width(text, *size).max(1.0), height: *size * 1.16 * text.lines().count().max(1) as f32,
        family: "Segoe UI".into(), bold: false, italic: false, underline: false,
        alignment: document::TextAlignment::Left, equation: false, spans: Vec::new(), native_layout: None,
    });
    let old_width = style.width;
    let imported_spans = style.native_layout.as_ref().map(|_| style.editable_spans(text, *size, *color).into_owned());
    style.width = (old_width * scale.x).clamp(1.0, 10_000.0);
    style.height = (style.height * scale.y).clamp(1.0, 10_000.0);
    if let Some(spans) = imported_spans && style.width != old_width {
        style.spans = spans;
        style.native_layout = None;
    }
}

fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

fn as_image(pixmap: tiny_skia::Pixmap) -> Image {
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        pixmap.data(), pixmap.width(), pixmap.height(),
    ))
}

fn constrained_point(tool: Tool, item: &Item, mut point: Point) -> Point {
    if let Item::Shape { start, .. } = item {
        if tool == Tool::Horizontal { point.y = start.y; }
        if tool == Tool::Vertical { point.x = start.x; }
    }
    point
}

fn rectangle(a: Point, b: Point) -> [Point; 2] {
    [p(a.x.min(b.x), a.y.min(b.y)), p(a.x.max(b.x), a.y.max(b.y))]
}

fn edit_math_field(mut text: String, value: &str, cursor: i32, anchor: i32, caret: i32, erase: bool) -> MathFieldEdit {
    let boundary = |index: i32| {
        let mut index = (index.max(0) as usize).min(text.len());
        while !text.is_char_boundary(index) { index -= 1; }
        index
    };
    let (mut first, last) = (boundary(cursor.min(anchor)), boundary(cursor.max(anchor)));
    if erase && first == last {
        first = text[..first].char_indices().next_back().map_or(first, |(at, _)| at);
    }
    let replacement = if erase { "" } else { value };
    text.replace_range(first..last, replacement);
    let cursor = first + if caret < 0 { replacement.len() } else { (caret as usize).min(replacement.len()) };
    MathFieldEdit { text: text.into(), cursor: cursor as i32 }
}

fn edit_calculator_field(text: String, token: &str, cursor: i32, anchor: i32, erase: bool) -> CalculatorEdit {
    let boundary = |offset: i32| {
        let mut offset = (offset.max(0) as usize).min(text.len());
        while !text.is_char_boundary(offset) { offset -= 1; }
        offset
    };
    let first = boundary(cursor.min(anchor));
    let last = boundary(cursor.max(anchor));
    if matches!(token, "@left" | "@right") {
        let position = match (token, first == last) {
            ("@left", true) => text[..first].char_indices().next_back().map_or(first, |(i, _)| i),
            ("@left", false) => first,
            (_, true) => last + text[last..].chars().next().map_or(0, char::len_utf8),
            (_, false) => last,
        };
        return CalculatorEdit { text: text.into(), cursor: position as i32 };
    }
    let selected = &text[first..last];
    let (replacement, caret) = match token {
        "@fraction" => (format!("({selected})/()"), if selected.is_empty() { 1 } else { selected.len() as i32 + 4 }),
        "@root" => (format!("sqrt({selected})"), if selected.is_empty() { 5 } else { selected.len() as i32 + 6 }),
        "@power" if selected.is_empty() => ("^()".into(), 2),
        "@power" => (format!("({selected})^()"), selected.len() as i32 + 4),
        _ => (token.to_owned(), -1),
    };
    let edit = edit_math_field(text, &replacement, cursor, anchor, caret, erase);
    CalculatorEdit { text: edit.text, cursor: edit.cursor }
}

fn calculator_output(mode: i32, display: i32, text: String, plot: Option<tiny_skia::Pixmap>) -> CalculatorOutput {
    let (numerator, denominator) = if matches!(mode, 0 | 11) && display == 0 {
        text.split_once('/')
            .filter(|(top, bottom)| !top.is_empty() && bottom.parse::<u128>().is_ok())
            .unwrap_or_default()
    } else { ("", "") };
    CalculatorOutput { numerator: numerator.into(), denominator: denominator.into(),
        text: text.into(), plot: plot.map(as_image).unwrap_or_default() }
}

fn insert_equation_token(ui: &TbiWan, value: &str, cursor: i32, anchor: i32, caret: i32) -> i32 {
    let edit = edit_math_field(ui.get_entry().to_string(), value, cursor, anchor, caret, false);
    ui.set_entry(edit.text);
    edit.cursor
}

fn notice(ui: &TbiWan, text: &str, error: bool) {
    ui.set_notice(text.into());
    ui.set_notice_error(error);
}

fn on_selection_edge(ui: &TbiWan, x: f32, y: f32, width: f32, height: f32) -> bool {
    if !ui.get_selection_visible() || ui.get_selection_locked() || ui.get_crop_mode() {
        return false;
    }
    let corners = ui.get_selection_corners();
    if corners.row_count() != 4 { return false; }
    let cursor = p(x * width, y * height);
    let corner = |index| corners.row_data(index).map(|c| p(c.x * width, c.y * height));
    (0..4).any(|i| corner(i).zip(corner((i + 1) % 4))
        .is_some_and(|(a, b)| document::near_segment(cursor, a, b, 7.0)))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = settings::Settings::path().and_then(|path| path.parent().map(Path::to_owned))
            && std::fs::create_dir_all(&path).is_ok() {
            let location = info.location().map(ToString::to_string).unwrap_or_default();
            let message = info.payload().downcast_ref::<&str>().copied()
                .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
                .unwrap_or("Erreur interne");
            let trace = std::backtrace::Backtrace::force_capture();
            let _ = std::fs::write(path.join("dernier-plantage.log"), format!("TBI-Wan {}\n{location}\n{message}\n{trace}", env!("CARGO_PKG_VERSION")));
        }
        previous_hook(info);
    }));
    let mut args = std::env::args_os().skip(1);
    let renderer = Renderer::new();
    let first = args.next();
    if first.as_deref() == Some(std::ffi::OsStr::new("--export-fonds")) {
        let directory = args.next().ok_or("Indiquer le dossier de destination pour les fonds.")?;
        return renderer.export_backgrounds(Path::new(&directory));
    }

    slint::BackendSelector::new()
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|attributes| attributes.with_maximized(true))
        .select()?;
    let ui = TbiWan::new()?;
    artwork::install(&ui);
    ui.set_native_color_picker(cfg!(windows));
    let mut app = App::new(renderer);
    let (settings, settings_notice) = settings::Settings::load();
    app.settings = settings;
    let (store, recovery_notice) = match recovery::Store::path() {
        Some(path) => match recovery::Store::open(path) {
            Ok((store, Ok(Some(session)))) => {
                let count = session.courses.len();
                app.recover(session);
                (Some(store), Some((format!("Session restaurée · {count} tableau(x)"), false)))
            }
            Ok((store, Ok(None))) => (Some(store), None),
            Ok((store, Err(error))) => (Some(store), Some((format!("Session précédente illisible. {error}"), true))),
            Err(error) => (None, Some((format!("Sauvegarde automatique indisponible. {error}"), true))),
        },
        None => (None, None),
    };
    let store = Rc::new(RefCell::new(store));
    let state = Rc::new(RefCell::new(app));
    state.borrow_mut().start(&ui);
    if let Some(path) = first {
        state.borrow_mut().load(Path::new(&path), &ui);
    }
    if let Some(message) = settings_notice {
        notice(&ui, &message, true);
    }
    if let Some((message, error)) = recovery_notice {
        notice(&ui, &message, error);
    }

    let recovery_timer = slint::Timer::default();
    {
        let state = state.clone();
        let store = store.clone();
        let weak = ui.as_weak();
        recovery_timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
            let (Some(ui), Ok(mut app)) = (weak.upgrade(), state.try_borrow_mut()) else { return };
            let mut store = store.borrow_mut();
            let Some(store) = store.as_mut() else { return };
            if let Some(error) = store.poll() {
                notice(&ui, &format!("Sauvegarde automatique impossible. {error}"), true);
            }
            if app.gesture.is_some() { return; }
            let draft = app.recovery_draft(&ui);
            let stamp = app.recovery_stamp(draft);
            if store.pending(&stamp) {
                store.checkpoint(app.recovery_session(stamp.draft.as_ref()), stamp);
            }
        });
    }

    macro_rules! bind {
        ($callback:ident, |$app:ident, $ui:ident $(, $arg:ident)*| $body:expr $(, $accept:expr)?) => {{
            let state = state.clone();
            let weak = ui.as_weak();
            ui.$callback(move |$($arg),*| {
                let $ui = weak.unwrap();
                // Windows common dialogs and window drags can dispatch nested events.
                let Ok(mut $app) = state.try_borrow_mut() else { return Default::default() };
                $(if $accept { $app.accept_inline_text(&$ui); })?
                $body
            });
        }};
    }

    bind!(on_remember_format_palette, |app, root, x, y| {
        app.settings.text_palette_position = Some([x,y]);
        app.persist_preferences(&root);
    });
    bind!(on_pick_tool, |app, root, index| app.select_tool(index, &root));
    bind!(on_settings_action, |app, root, action, value| app.edit_settings(action, value, &root));
    bind!(on_timer_action, |app, root, action| app.mark_time(action, &root));
    bind!(on_load_drawing_list, |app, root, index| app.load_drawing_list(index, &root));
    bind!(on_classroom_action, |app, root, action| app.classroom_action(action, &root));
    bind!(on_make_pdf_editable, |app, root| app.make_pdf_editable(&root));
    bind!(on_pick_layer, |app, root, index| app.pick_layer(index, &root));
    bind!(on_move_layer, |app, root, from, to| app.move_layer(from, to, &root));
    bind!(on_activate_activity, |app, root, x, y| {
        let point = app.view.point(x, y);
        app.activate_activity(point, &root)
    });
    {
        let state = state.clone();
        let weak = ui.as_weak();
        ui.on_book_action(move |action, index, name| {
            let state = state.clone();
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let (Some(ui), Ok(mut model)) = (weak.upgrade(), state.try_borrow_mut()) {
                    model.book_action(action, index, name.as_str(), &ui);
                }
            });
        });
    }
    bind!(on_camera_action, |app, root, action, index| app.camera_action(action, index, &root));
    bind!(on_camera_capture, |app, root, insert, l, t, r, b| {
        app.camera_capture(insert, visualizer::region(l,t,r,b), &root);
    });
    #[cfg(windows)]
    let classwiz_timer = slint::Timer::default();
    #[cfg(windows)]
    if classwiz::available() {
        let weak = ui.as_weak();
        let panel = RefCell::new(classwiz::Panel::default());
        ui.set_classwiz_embedded(true);
        classwiz_timer.start(slint::TimerMode::Repeated, Duration::from_millis(32), move || {
            if let Some(root) = weak.upgrade()
                && let Ok(mut panel) = panel.try_borrow_mut()
                && let Err(error) = panel.sync(&root)
            {
                root.set_calculator_open(false);
                notice(&root, &format!("Impossible d’afficher la ClassWiz : {error}"), true);
            }
        });
    }
    {
        let calculator = RefCell::new(calculator::Calculator::default());
        ui.on_calculate(move |mode, input, auxiliary, angle, display| {
            let (text, plot) = calculator.borrow_mut().run(mode, input.as_str(), auxiliary.as_str(), angle, display);
            calculator_output(mode, display, text, plot)
        });
        ui.on_edit_calculation(|input, token, cursor, anchor, erase| {
            edit_calculator_field(input.to_string(), token.as_str(), cursor, anchor, erase)
        });
    }
    let camera_timer = slint::Timer::default();
    {
        let state = state.clone();
        let weak = ui.as_weak();
        camera_timer.start(slint::TimerMode::Repeated, Duration::from_millis(15), move || {
            if let Some(ui) = weak.upgrade() && let Ok(mut app) = state.try_borrow_mut() { app.poll_camera(&ui); }
        });
    }
    bind!(on_media_action, |app, root, action| app.media_action(action, &root));
    bind!(on_instrument_start, |app, root, index, action, x, y| { let _ = root; app.start_instrument(index, action, x, y); });
    bind!(on_instrument_move, |app, root, x, y| app.queue_instrument_move(x, y, &root));
    let compass_timer = slint::Timer::default();
    {
        let state = state.clone();
        let weak = ui.as_weak();
        compass_timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            if let Some(ui) = weak.upgrade() && let Ok(mut app) = state.try_borrow_mut() {
                app.flush_instrument_move(&ui);
                app.flush_drawing(&ui);
            }
        });
    }
    bind!(on_instrument_end, |app, root, x, y, canceled| app.finish_instrument(x, y, canceled, &root));
    bind!(on_instrument_action, |app, root, index, action| app.instrument_action(index, action, &root), true);
    let wheel_timer = slint::Timer::default();
    {
        let state = state.clone();
        let weak = ui.as_weak();
        wheel_timer.start(slint::TimerMode::Repeated, Duration::from_millis(32), move || {
            if let Some(ui) = weak.upgrade() && let Ok(mut app) = state.try_borrow_mut() && app.wheel_spin.is_some() {
                app.wheel_tick(&ui);
            }
        });
    }
    let countdown_timer = {
        let timer = slint::Timer::default();
        let state = state.clone();
        let weak = ui.as_weak();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
            if let Some(ui) = weak.upgrade() && let Ok(mut app) = state.try_borrow_mut() {
                if app.countdown.running() { app.mark_time(2, &ui); }
                app.classroom_tick(&ui);
                app.poll_ocr(&ui);
            }
        });
        timer
    };
    let edge_ui = ui.as_weak();
    ui.on_frame_edge(move |x, y, w, h| {
        edge_ui.upgrade().is_some_and(|ui| on_selection_edge(&ui, x, y, w, h))
    });
    ui.on_math_key_edit(|text, value, cursor, anchor, erase| edit_math_field(text.to_string(), &value, cursor, anchor, -1, erase));
    bind!(on_insert_equation_token, |_app, root, value, cursor, anchor, caret|
        insert_equation_token(&root, &value, cursor, anchor, caret));
    bind!(on_refresh_entry_preview, |app, root| app.edit_preview(&root));
    bind!(on_format_text, |app, root, kind, value, family| app.format_text(kind, value, &family, &root));
    bind!(on_edit_hit, |app, root, x, y, down| app.edit_hit(x, y, down, &root));
    bind!(on_pick_grid_color, |app, root| {
        if let Some(color) = files::choose_color(root.window(), app.settings.grid_color) {
            app.settings.grid_color = color;
            app.refresh_settings(&root);
            app.refresh_document(&root);
            root.set_settings_error(app.settings.save().err().unwrap_or_default().into());
        }
    });
    bind!(on_pick_color, |app, root, index| app.select_color(index, &root));
    {
        let state = state.clone();
        let weak = ui.as_weak();
        ui.on_choose_color(move |value| {
            let initial = App::parse_color(&value).unwrap_or_else(|| state.try_borrow().map(|app| app.ink_color()).unwrap_or(COLORS[0]));
            match files::choose_color(weak.unwrap().window(), initial) {
                Some([r, g, b]) => format!("#{r:02X}{g:02X}{b:02X}").into(),
                None => value,
            }
        });
    }
    bind!(on_edit_color, |app, root, action, index, value| {
        root.set_settings_error("".into());
        app.edit_color(action, index, &value, &root);
        if root.get_settings_error().is_empty() {
            root.set_settings_error(app.settings.save().err().unwrap_or_default().into());
        }
    });
    bind!(on_context_select, |app, root, x, y| app.context_select(x,y,&root));
    bind!(on_insert_media, |app, root, action, x, y| app.insert_media(action,x,y,&root), true);
    bind!(on_paste_item, |app, root| app.paste_item(&root), true);
    bind!(on_pick_width, |app, root, width| app.select_width(width, &root));
    bind!(on_pick_fill, |app, root, index| app.select_fill(index, &root));
    bind!(on_pick_hatch, |app, root, index| app.select_hatch(index, &root));
    bind!(on_pick_background, |app, root, index| app.select_background(index, &root), true);
    bind!(on_pick_page, |app, root, index| app.select_page(index, &root), true);
    bind!(on_move_page, |app, root, from, to| app.move_page(from, to, &root), true);
    bind!(on_pick_tab, |app, root, index| app.select_tab(index as usize, &root), true);
    bind!(on_save_before_close, |app, root| app.save_before_close(&root), true);
    bind!(on_close_tab, |app, root, index| app.request_close_tab(index as usize, &root), true);
    bind!(on_insert_page_before, |app, root| app.insert_page(InsertPage::Before, &root), true);
    bind!(on_insert_page_after, |app, root| app.insert_page(InsertPage::After, &root), true);
    bind!(on_next_page, |app, root| app.next_page(&root), true);
    bind!(on_duplicate_page, |app, root| app.insert_page(InsertPage::Duplicate, &root), true);
    bind!(on_delete_page, |app, root| app.delete_page(&root), true);
    bind!(on_undo, |app, root| app.undo(&root), true);
    bind!(on_redo, |app, root| app.redo(&root), true);
    bind!(on_new_file, |app, root| app.request_new(&root), true);
    bind!(on_open_pdf, |app, root| {
        match files::pick(root.window(), Picker::ImportPdf, "") {
            Ok(Some(path)) => app.load(&path, &root),
            Ok(None) => {}
            Err(error) => notice(&root, &error, true),
        }
    }, true);
    bind!(on_open_file, |app, root| app.request_open(&root), true);
    bind!(on_save_file, |app, root| app.save(false, &root), true);
    bind!(on_extract_original, |app, root| app.extract_original(&root));
    bind!(on_save_flipchart, |app, root| app.save(true, &root), true);
    bind!(on_export_pdf, |app, root| app.export_pdf(&root), true);
    bind!(on_export_file, |app, root| app.export(&root), true);
    bind!(on_command, |app, root, key, control, shift| app.command(&key, control, shift, &root));
    {
        let resize_timer = slint::Timer::default();
        let state = state.clone();
        let weak = ui.as_weak();
        ui.on_resize_board(move |width, height| {
            let weak = weak.clone();
            let state = state.clone();
            resize_timer.start(slint::TimerMode::SingleShot, std::time::Duration::ZERO, move || {
                if let Some(ui) = weak.upgrade() && let Ok(mut app) = state.try_borrow_mut() {
                    app.resize_board(width, height, &ui);
                }
            });
        });
    }
    bind!(on_begin, |app, root, x, y| app.begin(x, y, &root));
    bind!(on_begin_marquee, |app, root, x, y| app.begin_marquee(x, y, &root));
    bind!(on_begin_resize, |app, root, x, y, horizontal, vertical| app.begin_resize(x, y, horizontal, vertical, &root));
    bind!(on_begin_rotation, |app, root, x, y| app.begin_rotation(x, y, &root));
    bind!(on_selection_action, |app, root, action| app.selection_action(action, &root));
    bind!(on_window_action, |app, root, action| app.window_action(action, &root));
    {
        let weak = ui.as_weak();
        ui.on_window_resize(move |index| {
            let directions = [
                ResizeDirection::NorthWest, ResizeDirection::North, ResizeDirection::NorthEast,
                ResizeDirection::West, ResizeDirection::East,
                ResizeDirection::SouthWest, ResizeDirection::South, ResizeDirection::SouthEast,
            ];
            if let Some(direction) = directions.get(index as usize) {
                weak.unwrap().window().with_winit_window(|native| native.drag_resize_window(*direction));
            }
        });
    }
    bind!(on_bend_curve, |app, root, x, y| app.bend_curve(x, y, &root));
    bind!(on_drag, |app, root, x, y| app.drag(x, y, &root));
    bind!(on_end, |app, root, x, y, cancelled| app.finish(x, y, cancelled, &root));
    bind!(on_rename, |app, root| app.rename(&root), true);
    bind!(on_edit_selected_text, |app, root| app.edit_selected_text(&root));
    bind!(on_board_double_click, |app, root, x, y| app.double_click(x, y, &root));
    bind!(on_search_pdf, |app, root| app.search_pdf(&root));
    bind!(on_show_import_report, |app, root| app.import_report(&root), true);
    bind!(on_confirm, |app, root, text| app.confirm(&text, &root));
    bind!(on_cancel, |app, root| app.cancel(&root));

    {
        let state = state.clone();
        let weak = ui.as_weak();
        ui.window().on_winit_window_event(move |_, event| {
            let WindowEvent::DroppedFile(path) = event else { return EventResult::Propagate };
            let (path, weak, state) = (path.clone(), weak.clone(), state.clone());
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(ui) = weak.upgrade() && let Ok(mut app) = state.try_borrow_mut() {
                    app.accept_inline_text(&ui);
                    if ui.get_dialog() == 0 {
                        app.abort(&ui);
                        app.load(&path, &ui);
                    }
                }
            });
            EventResult::PreventDefault
        });
    }

    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.window().on_close_requested(move || {
            state.try_borrow_mut().map_or(CloseRequestResponse::KeepWindowShown, |mut app| app.request_window_close(&weak.unwrap()))
        });
    }

    ui.window().set_maximized(true);
    ui.show()?;
    #[cfg(windows)]
    files::remove_frame_trim(ui.window());
    ui.invoke_sync_board_size();
    slint::run_event_loop()?;
    drop(countdown_timer);
    compass_timer.stop();
    recovery_timer.stop();
    ui.hide()?;
    if let Some(mut store) = store.borrow_mut().take() {
        store.poll();
        let app = state.borrow();
        store.finish(app.recovery_session(None), &app.recovery_stamp(None))?;
    }
    Ok(())
}
