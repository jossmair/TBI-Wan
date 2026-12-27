use crate::{App, InsertPage, Renderer, TbiWan, document::{Background, Item, Point, Shape}};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, Rgb8Pixel};
use slint::platform::{self, Key, Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use std::{cell::RefCell, rc::Rc};

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn whiteboard_has_visible_tabs_and_a_dockable_palette() {
    const WIDTH: usize = 1280;
    const HEIGHT: usize = 720;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = TbiWan::new().unwrap();
    crate::artwork::install(&ui);
    ui.window().set_size(PhysicalSize::new(WIDTH as u32, HEIGHT as u32));
    let app = Rc::new(RefCell::new(App::new(Renderer::new())));
    app.borrow_mut().start(&ui);
    for id in [36, 37, 38] {
        assert!((0..ui.get_toolbar().row_count()).any(|index| ui.get_toolbar().row_data(index) == Some(id)));
    }
    {
        let app = app.clone();
        let weak = ui.as_weak();
        ui.on_resize_board(move |w, h| app.borrow_mut().resize_board(w, h, &weak.unwrap()));
    }
    {
        let app = app.clone();
        let weak = ui.as_weak();
        ui.on_new_file(move || app.borrow_mut().request_new(&weak.unwrap()));
    }
    {
        let app = app.clone();
        let weak = ui.as_weak();
        ui.on_pick_tab(move |tab| app.borrow_mut().select_tab(tab as usize, &weak.unwrap()));
    }
    macro_rules! bind {
        ($callback:ident, |$model:ident, $root:ident $(, $arg:ident)*| $body:expr) => {
            let state = app.clone();
            let weak = ui.as_weak();
            ui.$callback(move |$($arg),*| {
                let mut $model = state.borrow_mut();
                let $root = weak.unwrap();
                $body
            });
        };
    }
    bind!(on_begin, |model, root, x, y| model.begin(x, y, &root));
    bind!(on_bend_curve, |model, root, x, y| model.bend_curve(x, y, &root));
    bind!(on_drag, |model, root, x, y| model.drag(x, y, &root));
    bind!(on_end, |model, root, x, y, cancelled| model.finish(x, y, cancelled, &root));
    bind!(on_begin_resize, |model, root, x, y, horizontal, vertical| model.begin_resize(x, y, horizontal, vertical, &root));
    bind!(on_begin_rotation, |model, root, x, y| model.begin_rotation(x, y, &root));
    bind!(on_context_select, |model, root, x, y| model.context_select(x, y, &root));
    bind!(on_insert_media, |model, root, action, x, y| model.insert_media(action, x, y, &root));
    bind!(on_insert_equation_token, |_model, root, value, cursor, anchor, caret|
        crate::insert_equation_token(&root, &value, cursor, anchor, caret));
    ui.on_math_key_edit(|text, key, cursor, anchor, erase|
        crate::edit_math_field(text.to_string(), &key, cursor, anchor, -1, erase));
    bind!(on_refresh_entry_preview, |model, root| model.edit_preview(&root));
    bind!(on_format_text, |model, root, kind, value, family| model.format_text(kind, value, &family, &root));
    bind!(on_edit_hit, |model, root, x, y, down| model.edit_hit(x, y, down, &root));
    bind!(on_pick_color, |model, root, index| model.select_color(index, &root));
    bind!(on_pick_hatch, |model, root, index| model.select_hatch(index, &root));
    bind!(on_pick_tool, |model, root, index| model.select_tool(index, &root));
    bind!(on_book_action, |model, root, action, index, name| model.book_action(action, index, name.as_str(), &root));
    bind!(on_camera_action, |model, root, action, index| model.camera_action(action, index, &root));
    bind!(on_camera_capture, |model, root, insert, l, t, r, b| {
        model.camera_capture(insert, crate::visualizer::region(l, t, r, b), &root);
    });
    bind!(on_settings_action, |model, root, action, value| {
        if action == 4 { root.set_dock_right(value != 0); }
        else { model.settings.edit(action, value as usize); model.refresh_settings(&root); }
    });
    bind!(on_timer_action, |model, root, action| model.mark_time(action, &root));
    bind!(on_load_drawing_list, |model, root, index| model.load_drawing_list(index, &root));
    bind!(on_classroom_action, |model, root, action| model.classroom_action(action, &root));
    bind!(on_activate_activity, |model, root, x, y| {
        let point = model.view.point(x, y);
        model.activate_activity(point, &root)
    });
    bind!(on_edit_color, |model, root, action, index, value| model.edit_color(action, index, &value, &root));
    bind!(on_instrument_start, |model, _root, index, action, x, y| model.start_instrument(index, action, x, y));
    bind!(on_instrument_move, |model, root, x, y| model.move_instrument(x, y, &root));
    bind!(on_instrument_end, |model, root, x, y, cancelled| model.finish_instrument(x, y, cancelled, &root));
    bind!(on_confirm, |model, root, text| model.confirm(&text, &root));
    bind!(on_cancel, |model, root| model.cancel(&root));
    bind!(on_save_before_close, |model, root| model.save_before_close(&root));
    bind!(on_command, |model, root, key, ctrl, shift| model.command(&key, ctrl, shift, &root));
    bind!(on_selection_action, |model, root, action| model.selection_action(action, &root));
    bind!(on_pick_page, |model, root, page| model.select_page(page, &root));
    bind!(on_move_page, |model, root, from, to| model.move_page(from, to, &root));
    bind!(on_next_page, |model, root| model.next_page(&root));
    bind!(on_insert_page_before, |model, root| model.insert_page(InsertPage::Before, &root));
    bind!(on_insert_page_after, |model, root| model.insert_page(InsertPage::After, &root));
    ui.show().unwrap();
    ui.invoke_sync_board_size();

    let frame_pixels = RefCell::new(vec![Rgb8Pixel::default(); WIDTH * HEIGHT]);
    let capture = || {
        let mut pixels = frame_pixels.borrow_mut();
        WindowAdapter::request_redraw(window.as_ref());
        assert!(window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, WIDTH);
        }));
        pixels.clone()
    };
    let white = |pixel: &Rgb8Pixel| [pixel.r, pixel.g, pixel.b] == [255; 3];
    ui.set_window_maximized(false);
    let restored = capture();
    let rim = restored[WIDTH / 2];
    assert!(rim.b > rim.r && rim.b > rim.g);
    assert_ne!(restored[0], rim);
    ui.set_window_maximized(true);
    let empty = capture();
    assert_eq!(app.borrow().board_size.x, WIDTH as f32, "la page s'étend sous la palette");
    assert!(empty[..WIDTH * 46].chunks_exact(WIDTH).any(|row| row[10..150].iter().any(|pixel| !white(pixel))), "le logo est visible");
    assert!(empty[45 * WIDTH..46 * WIDTH].iter().all(white), "la barre et le tableau se rejoignent sans trait");
    assert!(empty[(HEIGHT - 1) * WIDTH..].iter().all(white), "le tableau et la palette laissent le bas de la fenêtre blanc");
    assert!(empty.chunks_exact(WIDTH).skip(46).all(|row| row[100..].iter().all(white)));

    let click = |x, y| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let toolbar_click = |id| {
        let toolbar = ui.get_toolbar();
        let count = toolbar.row_count();
        let index = (0..count).find(|&index| toolbar.row_data(index) == Some(id)).unwrap();
        let color_slot = ui.get_color_slot() as usize;
        let slots = count + if color_slot < count { color_slot % 2 } else { 0 };
        let row = (index + if index >= color_slot { color_slot % 2 } else { 0 }) / 2;
        let col = (index + if index >= color_slot { color_slot % 2 } else { 0 }) % 2;
        let factor = ui.get_palette_factor();
        let extra = ui.get_colors().row_count().div_ceil(4).saturating_sub(2) as f32 * 19.0;
        let top = 56.0;
        let row_height = 34.0 * ((HEIGHT as f32 - top - extra - 155.0) / (slots.div_ceil(2).max(1) as f32 * 34.0)).clamp(0.55, factor);
        let x = if ui.get_dock_right() { WIDTH as f32 - 12.0 - 77.0 * factor } else { 12.0 };
        let y = top + 33.0 + if index >= color_slot { 85.0 + extra } else { 0.0 };
        click(x + (21.0 + col as f32 * 34.0) * factor,
            y + row as f32 * row_height + row_height / 2.0
                + if row >= 3 { 16.0 } else { 0.0 }
                + if row >= 4 { 5.0 } else { 0.0 }
                + if row >= 5 { 7.0 } else { 0.0 });
    };

    ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(32.0, 104.0) });
    slint::platform::update_timers_and_animations();
    std::thread::sleep(std::time::Duration::from_millis(480));
    slint::platform::update_timers_and_animations();
    assert_eq!(ui.get_hover_caption().as_str(), "Ouvrir");
    let tooltip = capture();
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(340.0, 200.0) });
    slint::platform::update_timers_and_animations();
    assert!(ui.get_hover_caption().is_empty());
    click(323.0, 23.0);
    assert_eq!(ui.get_active_tab(), 1, "le bouton + est accessible dans la barre");
    click(202.0, 23.0);
    assert_eq!(ui.get_active_tab(), 0, "le premier onglet reste accessible");
    let tabs = capture();

    {
        let mut model = app.borrow_mut();
        let before = model.page().items.len();
        model.select_tool(1, &ui);
        model.begin(0.35, 0.35, &ui);
        model.drag(0.36, 0.36, &ui);
        let preview = ui.get_local_draft().size();
        assert!(preview.width > 0 && preview.width < WIDTH as u32 / 2);
        assert!(preview.height > 0 && preview.height < HEIGHT as u32 / 2);
        for i in 1..=240 {
            model.drag(0.36 + i as f32 * 0.001, 0.36, &ui);
        }
        model.flush_drawing(&ui);
        assert!(ui.get_local_draft().size().width > preview.width + 200);
        assert!(matches!(&model.gesture, Some(crate::Gesture::Draw(Item::Stroke {points,..})) if points.len() >= 240));
        model.finish(0.37, 0.37, true, &ui);
        assert_eq!(model.page().items.len(), before);
        assert_eq!(ui.get_local_draft().size().width, 0);
        model.select_tool(0, &ui);
    }

    click(68.0, 138.0);
    let menu = capture();
    assert!(menu.chunks_exact(WIDTH).any(|row| row[100..390].iter().any(|p| !white(p))));

    let button = PointerEventButton::Left;
    let drag_pointer = |from: LogicalPosition, to: LogicalPosition| {
        ui.window().dispatch_event(WindowEvent::PointerPressed { position: from, button });
        ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(
            (from.x + to.x) / 2.0, (from.y + to.y) / 2.0,
        ) });
        ui.window().dispatch_event(WindowEvent::PointerMoved { position: to });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position: to, button });
    };
    let before_dock = app.borrow().view;
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(51.0, 70.0), button });
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(940.0, 70.0) });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(940.0, 70.0), button });
    assert!(ui.get_dock_right(), "la poignée change le bord d’ancrage");
    click(1246.0, 138.0);
    let right = capture();
    assert_eq!(app.borrow().view.origin, before_dock.origin);
    assert_eq!(app.borrow().view.extent, before_dock.extent, "changer de côté ne redimensionne pas la page");
    assert!(right.chunks_exact(WIDTH).skip(46).all(|row| row[..100].iter().all(white)));
    click(1193.0, 87.0);
    assert!(app.borrow().page().items.is_empty(), "les clics sur le fond de la palette n'atteignent pas la page");

    {
        let mut app = app.borrow_mut();
        app.page_mut().items_mut().push(Item::Panel {
            start: Point { x: 260.0, y: 210.0 }, end: Point { x: 520.0, y: 370.0 }, color: [10, 81, 200], activity: None, appearance: None,
        });
        app.select_tool(0, &ui);
        let from = (370.0 / app.view.extent.x, 260.0 / app.view.extent.y);
        app.begin(from.0, from.1, &ui);
        app.drag(from.0 + 0.12, from.1, &ui);
        assert!(ui.get_sprite_visible());
        let preview = ui.get_moving_ink();
        let before = ui.get_sprite_x();
        app.drag(from.0 + 0.25, from.1, &ui);
        assert!(ui.get_sprite_x() > before);
        assert_eq!(ui.get_moving_ink(), preview, "les déplacements réutilisent la même image");
        app.finish(from.0 + 0.25, from.1, false, &ui);
        assert!(!ui.get_sprite_visible());
        assert_eq!(app.tab.undo.len(), 1);
        app.undo(&ui);
    }
    let coordinates = |x: f32, y: f32| {
        let view = app.borrow().view;
        LogicalPosition::new(
            (x - view.origin.x) * WIDTH as f32 / view.extent.x,
            46.0 + (y - view.origin.y) * (HEIGHT as f32 - 46.0) / view.extent.y,
        )
    };
    let center = coordinates(390.0, 290.0);
    click(center.x, center.y);
    assert!(ui.get_selection_visible(), "la sélection est visible");
    let selection = capture();
    let edge_hit = |x, y| {
        let pos = coordinates(x, y);
        let (w, h) = (WIDTH as f32, HEIGHT as f32 - 46.0);
        crate::on_selection_edge(&ui, pos.x / w, (pos.y - 46.0) / h, w, h)
    };
    assert!(edge_hit(520.0, 250.0));
    assert!(!edge_hit(390.0, 290.0));
    let edge = coordinates(520.0, 290.0);
    let larger = coordinates(660.0, 290.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: edge, button });
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: larger });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: larger, button });
    assert!(matches!(app.borrow().page().items[0], Item::Panel { start, end, .. }
        if (start.x - 260.0).abs() < 1.0 && (end.x - 660.0).abs() < 2.0 && (end.y - 370.0).abs() < 1.0));
    let corner = coordinates(660.0, 370.0);
    let smaller = coordinates(460.0, 290.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: corner, button });
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: smaller });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: smaller, button });
    assert!(matches!(app.borrow().page().items[0], Item::Panel { end, .. } if end.x < 520.0 && end.y < 330.0));
    let pivot = coordinates(260.0, 210.0);
    let board_width = WIDTH as f32;
    let board_height = HEIGHT as f32 - 46.0;
    let rotation_control = || {
        let x = ui.get_rotation_handle_x() * board_width;
        let y = ui.get_rotation_handle_y() * board_height;
        let x = if x + 42.0 <= board_width - 4.0 { x + 12.0 } else { x - 42.0 };
        LogicalPosition::new(x.clamp(4.0, board_width - 34.0), 46.0 + (y - 14.0).clamp(4.0, board_height - 32.0))
    };
    let control = rotation_control();
    let handle = LogicalPosition::new(control.x + 15.0, control.y + 14.0);
    let turned = LogicalPosition::new(pivot.x - (handle.y - pivot.y), pivot.y + (handle.x - pivot.x));
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: handle, button });
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: turned });
    assert!(matches!(app.borrow().gesture, Some(crate::Gesture::Transform(ref event)) if event.rotation.is_some()));
    assert!(ui.get_sprite_height() * HEIGHT as f32 > ui.get_sprite_width() * WIDTH as f32);
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: turned, button });
    assert!(matches!(app.borrow().page().items[0], Item::Rotated { radians, center, .. }
        if (radians - std::f32::consts::FRAC_PI_2).abs() < 0.1 && (center.x - 260.0).abs() < 1.0 && (center.y - 210.0).abs() < 1.0));
    let control = rotation_control();
    let handle = LogicalPosition::new(control.x + 15.0, control.y + 14.0);
    let turn = Point { x: handle.x, y: handle.y }.rotate(Point { x: pivot.x, y: pivot.y }, 30.0_f32.to_radians());
    drag_pointer(handle, LogicalPosition::new(turn.x, turn.y));
    let type_key = |text: slint::SharedString| {
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text });
    };
    let corners = ui.get_selection_corners();
    assert_eq!(corners.row_count(), 4);
    let pivot_corner = corners.row_data(0).unwrap();
    let top_corner = corners.row_data(1).unwrap();
    assert!((top_corner.y - pivot_corner.y).abs() > 0.04, "le bord supérieur pivote avec l’objet");
    assert!((pivot_corner.x * board_width - pivot.x).abs() < 0.02);
    assert!((46.0 + pivot_corner.y * board_height - pivot.y).abs() < 0.02);
    let rotated = capture();
    app.borrow_mut().undo(&ui);
    app.borrow_mut().undo(&ui);
    click(center.x, center.y);
    ui.invoke_selection_action(1);
    assert_eq!(app.borrow().page().items.len(), 2);
    app.borrow_mut().undo(&ui);
    assert_eq!(app.borrow().page().items.len(), 1);

    app.borrow_mut().select_tool(4, &ui);
    let font_position = coordinates(685.0, 155.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: font_position, button });
    assert_eq!(ui.get_dialog(), 0, "la saisie attend que le pointeur soit relâché");
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: font_position, button });
    assert_eq!(ui.get_dialog(), 1, "l’éditeur s’ouvre au relâchement");
    let _ = capture();
    for character in "Énergie bleue".chars() {
        type_key(character.to_string().into());
    }
    assert_eq!(ui.get_entry().as_str(), "Énergie bleue");
    click(1038.0, 248.0);
    assert!(ui.get_entry_bold(), "le bouton Gras agit sur le texte en cours");
    let writing = capture();
    let writing_start = font_position.y.round() as usize;
    let writing_left = font_position.x.round() as usize;
    for row in writing.chunks_exact(WIDTH).skip(writing_start + 42).take(7) {
        assert!(row[writing_left - 3..writing_left + 300].iter().all(white), "le cadre reste près du texte");
    }
    type_key(char::from(Key::Return).to_string().into());
    assert_eq!(ui.get_dialog(), 0);
    assert!(!ui.get_selection_visible(), "valider le texte ne conserve aucun cadre de sélection");
    assert!(matches!(app.borrow().page().items[1], Item::Text { ref text, style: Some(ref style), .. } if text == "Énergie bleue" && style.bold));
    click(font_position.x, font_position.y);
    assert!(ui.get_entry_bold(), "le format validé est repris dans le bloc suivant");
    let prefs: crate::settings::Settings = serde_json::from_slice(&serde_json::to_vec(&app.borrow().settings).unwrap()).unwrap();
    assert!(prefs.text.bold);
    type_key(char::from(Key::Escape).to_string().into());
    assert_eq!(ui.get_dialog(), 0);
    assert_eq!(app.borrow().page().items.len(), 2);
    let editor_position = coordinates(700.0, 318.0);
    click(editor_position.x, editor_position.y);
    type_key("X".into());
    click(editor_position.x, editor_position.y + 75.0);
    assert_eq!(ui.get_dialog(), 0);
    assert!(matches!(app.borrow().page().items[2], Item::Text { ref text, .. } if text == "X"));
    app.borrow_mut().select_tool(0, &ui);
    click(editor_position.x + 3.0, editor_position.y + 9.0);
    assert_eq!(app.borrow().selected, Some(2));
    type_key(char::from(Key::F2).to_string().into());
    assert_eq!(ui.get_dialog(), 1, "F2 ouvre l’éditeur intégré");
    assert!(ui.get_entry_multiline());
    assert_eq!(ui.get_entry().as_str(), "X");
    type_key(char::from(Key::End).to_string().into());
    type_key(char::from(Key::Return).to_string().into());
    type_key("Y".into());
    assert_eq!(ui.get_entry().as_str(), "X\nY");
    assert!(ui.get_editing_object() && ui.get_selection_visible(), "l’objet conserve son cadre pendant l’édition");
    let shift: slint::SharedString = char::from(Key::Shift).to_string().into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: shift.clone() });
    type_key(char::from(Key::LeftArrow).to_string().into());
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: shift });
    slint::platform::update_timers_and_animations();
    click(1068.0, 349.0);
    assert_ne!(ui.get_entry_anchor(), ui.get_entry_cursor());
    assert!(ui.get_entry_custom(), "le segment coloré déclenche le rendu enrichi");
    let editing = capture();
    assert!(editing.chunks_exact(WIDTH).skip(46).take(100).any(|row| !white(&row[1100])), "la palette de texte est visible à droite");
    click(editor_position.x + 20.0, editor_position.y + 130.0);
    assert_eq!(ui.get_dialog(), 0);
    assert!(matches!(app.borrow().page().items[2], Item::Text { ref text, style: Some(ref style), color, .. }
        if text == "X\nY" && style.spans.len() == 1
        && (style.spans[0].start, style.spans[0].end) == (2, 3) && style.spans[0].format.color != color));

    {
        let mut app = app.borrow_mut();
        app.select_tool(16, &ui);
        app.select_fill(1, &ui);
        app.select_width(13.0, &ui);
        app.begin(0.35, 0.55, &ui);
        app.finish(0.65, 0.8, false, &ui);
        assert!(matches!(app.page().items[3], Item::Shape { shape: Shape::Diamond, fill: Some([195, 53, 45]), width, .. } if width == 13.0));
        app.select_hatch(2, &ui);
        assert_eq!(ui.get_active_hatch(), 2);
        app.begin(0.28, 0.6, &ui);
        app.finish(0.34, 0.75, false, &ui);
        assert!(matches!(app.page().items[4], Item::Shape { hatch: crate::document::Hatch::Crossed, fill: Some(_), .. }));
        app.select_fill(9, &ui);
        app.begin(0.1, 0.7, &ui);
        app.finish(0.25, 0.9, false, &ui);
        assert!(matches!(app.page().items[5], Item::Shape { fill: None, .. }));
        let grid = Background::PAPERS.iter().position(|&paper| paper == Background::Grid).unwrap();
        app.select_background(grid as i32, &ui);
        assert_eq!(app.page().background, Background::Grid);
    }

    let before_pages = app.borrow().view;
    click(1212.0, 138.0);
    assert!(ui.get_pages_open(), "la palette déplie les miniatures");
    let _ = capture();
    assert_eq!(app.borrow().view.origin, before_pages.origin);
    assert_eq!(app.borrow().view.extent, before_pages.extent, "les miniatures se superposent à la page");
    ui.invoke_insert_page_before();
    assert_eq!(ui.get_active_page(), 0);
    assert_eq!(app.borrow().page().background, Background::White);
    assert_eq!(app.borrow().tab.current.document.pages[1].background, Background::Grid);
    ui.invoke_next_page();
    assert_eq!(ui.get_active_page(), 1);
    assert_eq!(app.borrow().tab.current.document.pages.len(), 2);
    ui.invoke_next_page();
    assert_eq!(ui.get_active_page(), 2);
    assert_eq!(app.borrow().page().background, Background::White);
    ui.invoke_insert_page_after();
    assert_eq!(ui.get_active_page(), 3);
    assert_eq!(app.borrow().tab.current.document.pages.len(), 4);
    drag_pointer(LogicalPosition::new(73.0, 262.0), LogicalPosition::new(73.0, 166.0));
    assert_eq!(ui.get_active_page(), 0, "la page déplacée reste active");
    assert_eq!(app.borrow().page().background, Background::Grid);
    let thumbnails = capture();
    app.borrow_mut().undo(&ui);
    assert_eq!(ui.get_active_page(), 3);
    click(1212.0, 138.0);
    assert!(!ui.get_pages_open(), "un deuxième clic replie les miniatures");
    // The flyout must contain its fill swatches and shape icons.
    toolbar_click(15);
    let shapes = capture();
    assert!(shapes.chunks_exact(WIDTH).skip(285).take(100).any(|row| row[1028..1180].iter().any(|pixel| !white(pixel))));

    toolbar_click(20);
    assert!(ui.get_timer_open());
    ui.set_timer_input("0:02".into());
    ui.invoke_timer_action(0);
    assert!(ui.get_timer_running());
    assert_eq!(ui.get_timer_display(), "00:02");
    let timer = capture();
    ui.invoke_timer_action(1);
    assert!(!ui.get_timer_running());
    ui.set_timer_open(false);

    click(1125.0, 23.0);
    assert!(ui.get_settings_open());
    let general_settings = capture();
    click(448.0, 238.0);
    let before_toggle = ui.get_toolbar().row_count();
    ui.invoke_settings_action(0, 20);
    assert_eq!(ui.get_toolbar().row_count(), before_toggle - 1);
    ui.invoke_settings_action(1, 1);
    assert_eq!(ui.get_toolbar().row_data(0), Some(1));
    drag_pointer(LogicalPosition::new(749.0, 276.0), LogicalPosition::new(749.0, 352.0));
    assert_eq!(ui.get_toolbar().row_data(2), Some(1));
    let settings = capture();
    ui.invoke_settings_action(3, 0);
    click(551.0, 238.0);
    ui.invoke_edit_color(0, 0, "#552489".into());
    assert_eq!(ui.get_colors().row_data(0).unwrap().name.as_str(), "#552489");
    ui.invoke_edit_color(1, -1, "#167FB2".into());
    assert_eq!(ui.get_active_color(), 8);
    assert_eq!(ui.get_colors().row_count(), 9);
    assert_eq!(ui.get_active_fill(), 10);
    let colors = capture();
    ui.invoke_edit_color(3, -1, "".into());
    ui.set_settings_open(false);

    app.borrow_mut().toggle_instrument(crate::InstrumentKind::Ruler, &ui);
    let card = ui.get_instruments().row_data(0).unwrap();
    let coords = |x, y| LogicalPosition::new(x, 46.0 + y);
    drag_pointer(coords(card.drag_x, card.drag_y), coords(card.drag_x - 73.0, card.drag_y + 20.0));
    let moved = ui.get_instruments().row_data(0).unwrap();
    assert!((moved.drag_x - card.drag_x + 73.0).abs() < 1.0, "la poignée déplace la règle");
    drag_pointer(coords(moved.resize_x, moved.resize_y), coords(moved.resize_x + 60.0, moved.resize_y + 8.0));
    let resized = ui.get_instruments().row_data(0).unwrap();
    assert!(resized.width > moved.width + 70.0, "la poignée agrandit la règle");
    drag_pointer(coords(resized.rotate_x, resized.rotate_y), coords(resized.rotate_x - 35.0, resized.rotate_y + 90.0));
    assert!(app.borrow().instruments[0].tool.angle > 0.3, "la poignée fait pivoter la règle");
    app.borrow_mut().toggle_instrument(crate::InstrumentKind::Ruler, &ui);

    app.borrow_mut().toggle_instrument(crate::InstrumentKind::Compass, &ui);
    let compass = ui.get_instruments().row_data(0).unwrap();
    assert!(compass.image.size().height >= 1080);
    let pivot = app.borrow().instruments[0].tool.position;
    // Slightly above the visible tip, within the lead's widened hit area.
    drag_pointer(coords(compass.trace_x - 17.0, compass.trace_y - 10.0), coords(pivot.x, pivot.y + 105.0));
    assert!(matches!(&app.borrow().page().items[0], Item::Vector { points, .. } if points.len() >= 70));
    app.borrow_mut().undo(&ui);
    app.borrow_mut().toggle_instrument(crate::InstrumentKind::Compass, &ui);

    {
        let mut app = app.borrow_mut();
        let board = app.board_size;
        app.toggle_instrument(crate::InstrumentKind::Ruler, &ui);
        app.toggle_instrument(crate::InstrumentKind::Square, &ui);
        app.toggle_instrument(crate::InstrumentKind::Compass, &ui);
        app.toggle_instrument(crate::InstrumentKind::Protractor, &ui);
        let positions = [Point { x: 290.0, y: 150.0 }, Point { x: 785.0, y: 174.0 },
            Point { x: 255.0, y: 478.0 }, Point { x: 763.0, y: 521.0 }];
        for (index, position) in positions.into_iter().enumerate() {
            let original = app.instruments[index].tool.position;
            app.start_instrument(index as i32, 0, original.x, original.y);
            app.finish_instrument(position.x, position.y, false, &ui);
        }
        app.start_instrument(0, 1, 479.0, 150.0);
        app.finish_instrument(470.0, 205.0, false, &ui);
        assert!(app.instruments[0].tool.angle > 0.2);
        assert!(app.instruments[0].size.y > app.instruments[0].tool.size().y + 60.0);
        assert_eq!(ui.get_instruments().row_count(), 4);
        app.instrument_action(2, 1, &ui);
        assert!(matches!(app.page().items[0], Item::Shape { shape: Shape::Ellipse, .. }));
        let guide = app.instruments[0].tool.guides()[0];
        let start = guide.0;
        let end = guide.1;
        app.select_tool(1, &ui);
        app.begin(start.x / board.x, start.y / board.y, &ui);
        app.drag((end.x + 14.0) / board.x, (end.y + 20.0) / board.y, &ui);
        app.finish((end.x + 14.0) / board.x, (end.y + 20.0) / board.y, false, &ui);
        assert!(matches!(&app.page().items[1], Item::Stroke { points, .. }
            if points.last().unwrap().distance(app.view.point(end.x / board.x, end.y / board.y)) < 0.2));
    }
    let instruments = capture();
    {
        let mut model = app.borrow_mut();
        let before = model.tab.current.clone();
        assert!(std::sync::Arc::ptr_eq(&before.document.pages[0].items, &model.tab.current.document.pages[0].items));
        model.selected = Some(0);
        let count = model.page().items.len();
        model.selection_action(6, &ui);
        assert_eq!(model.page().items.len(), count - 1);
        model.paste_item(&ui);
        assert_eq!(model.page().items.len(), count);
        model.undo(&ui);
        model.undo(&ui);
        assert_eq!(model.page().items.as_ref(), before.document.pages[before.page].items.as_ref());
    }

    let pointer = LogicalPosition::new(740.0, 360.0);
    for event in [
        WindowEvent::PointerPressed { position: pointer, button: PointerEventButton::Right },
        WindowEvent::PointerReleased { position: pointer, button: PointerEventButton::Right },
    ] { ui.window().dispatch_event(event); }
    assert_eq!(ui.get_palette_menu(), 4);
    assert_eq!(ui.get_active_tool(), 0);
    let context = capture();
    click(590.0, 360.0);
    assert_eq!(ui.get_palette_menu(), 0);

    ui.set_dock_right(false);
    ui.set_pages_open(false);
    let extent = app.borrow().view.extent;
    ui.set_inspector_open(true);
    let backgrounds = capture();
    assert_eq!(app.borrow().view.extent, extent, "Fonds se superpose au tableau");
    ui.set_inspector_open(false);

    ui.set_presentation_mode(2);
    let curtain_before = capture();
    let at = 360 * WIDTH + 500;
    assert!(!white(&curtain_before[at]));
    drag_pointer(LogicalPosition::new(280.0, 382.0), LogicalPosition::new(650.0, 382.0));
    ui.set_dock_right(true);
    let curtain = capture();
    assert_eq!(curtain[at], backgrounds[at], "faire glisser la poignée révèle le tableau");
    assert!(!white(&curtain[(HEIGHT - 18) * WIDTH + WIDTH - 6]), "le masque couvre le tableau jusqu'au bord");
    click(1160.0, 68.0);
    assert_eq!(ui.get_presentation_mode(), 0, "la fermeture du masque reste accessible à côté de la palette");
    ui.set_dock_right(false);

    let formula_capture;
    let blank_formula_capture;
    let fraction_capture;
    let tilted_capture;
    let table_capture;
    {
        let mut model = app.borrow_mut();
        model.instruments.clear();
        model.refresh_instruments();
        model.request_new(&ui);
        model.select_tool(4, &ui);
        model.begin(0.25, 0.25, &ui);
        model.drag(0.55, 0.42, &ui);
        assert!(ui.get_marquee_visible());
        model.finish(0.55, 0.42, false, &ui);
        assert!(ui.get_entry_width_fraction() > 0.28);
        assert!(ui.get_entry_height_fraction() > 0.15);
        model.confirm("Zone de texte", &ui);
        let mut copy = model.page().items[0].clone();
        copy.translate(Point { x: 295.0, y: 175.0 });
        model.page_mut().items_mut().push(copy);
        model.select_tool(0, &ui);
        model.begin(0.12, 0.15, &ui);
        model.drag(0.94, 0.90, &ui);
        assert!(ui.get_marquee_visible());
        model.finish(0.94, 0.90, false, &ui);
        assert_eq!(model.multiple.len(), 2);
        let selected = model.multiple.clone();
        let pointer = LogicalPosition::new(0.35 * WIDTH as f32, 46.0 + 0.32 * board_height);
        drop(model);
        ui.window().dispatch_event(WindowEvent::PointerPressed { position: pointer, button: PointerEventButton::Right });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position: pointer, button: PointerEventButton::Right });
        assert_eq!(ui.get_palette_menu(), 4);
        assert_eq!(app.borrow().multiple, selected);
        let _ = capture();
        click(pointer.x + 45.0, pointer.y + 89.0);
        assert_eq!(ui.get_palette_menu(), 0);
        let mut model = app.borrow_mut();
        assert_eq!(model.clipboard.as_ref().map(Vec::len), Some(2));
        model.paste_item(&ui);
        assert_eq!(model.page().items.len(), 4);
        assert!(model.page().items[2..].iter().all(|item| !item.is_group()));
        assert!(model.multiple.is_empty());
        model.undo(&ui);
        model.multiple = selected;
        model.selected = model.multiple.first().copied();
        let frame = model.multi_geometry();
        let pivot = frame.pivot();
        let start = frame.corners[2].offset(Point { x: 20.0, y: 10.0 });
        let finish = start.rotate(pivot, 30.0_f32.to_radians());
        let normalized = |point: Point, view: crate::View| {
            let offset = point - view.origin;
            (offset.x / view.extent.x, offset.y / view.extent.y)
        };
        let (x,y) = normalized(start,model.view);
        let (fx,fy) = normalized(finish,model.view);
        model.begin_rotation(x,y,&ui);
        model.drag(fx,fy,&ui);
        model.finish(fx,fy,false,&ui);
        assert!(model.page().items.iter().all(|item| matches!(item, Item::Rotated { radians, .. }
            if (radians.to_degrees() - 30.0).abs() < 0.1)));
        assert!(model.multi_geometry().pivot().distance(pivot) < 0.01);
        model.selection_action(8, &ui);
        assert!(model.page().items[0].is_group());
        model.selection_action(10, &ui);
        assert!(model.page().items[0].locked());
        model.selection_action(10, &ui);
        assert!(!model.page().items[0].locked());
        model.selection_action(9, &ui);
        assert_eq!(model.page().items.len(), 2);
        assert_eq!(model.multiple.len(), 2);
        model.selection_action(15, &ui);
        assert!((model.bounds(&model.page().items[0])[0].y - model.bounds(&model.page().items[1])[0].y).abs() < 0.02);
        let order = model.page().items.clone();
        ui.set_layers_open(true);
        model.move_layer(0, 1, &ui);
        assert_eq!(model.page().items[1], order[0]);
        assert_eq!(ui.get_layers().row_data(0).unwrap().index, 1);
        assert_eq!(model.selected, Some(1));
        model.undo(&ui);
        assert_eq!(model.page().items, order);
        ui.set_layers_open(false);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("onglet.tbiwan");
        model.tab.filename = Some(path.clone());
        let index = model.active_tab;
        let count = model.tabs.len();
        model.request_close_tab(index, &ui);
        assert!(matches!(model.dialog, Some(crate::Dialog::CloseTab(i)) if i == index));
        drop(model);
        let dialog_pixels = capture();
        let glow = dialog_pixels[251 * WIDTH + WIDTH / 2];
        assert!(glow.b > glow.g && glow.g > glow.r, "halo bleu de confirmation");
        let fade = dialog_pixels[245 * WIDTH + WIDTH / 2];
        assert!(fade.b > fade.r && fade.r > glow.r, "dégradé extérieur du halo");
        if let Some(path) = std::env::var_os("TBIWAN_CLOSE_PREVIEW") {
            image::RgbImage::from_fn(540, 260, |x,y| {
                let c = dialog_pixels[(230+y as usize)*WIDTH+370+x as usize];
                image::Rgb([c.r,c.g,c.b])
            }).save(path).unwrap();
        }
        click(665.0,429.0);
        assert_eq!(ui.get_dialog(), 0);
        assert_eq!(app.borrow().tabs.len(), count);
        assert!(!path.exists());
        app.borrow_mut().request_close_tab(index, &ui);
        click(797.0,429.0);
        let mut model = app.borrow_mut();
        assert_eq!(model.tabs.len(), count - 1);
        assert_eq!(crate::files::read(&path).unwrap().0.pages[0].items.len(), 2);
        model.request_new(&ui);
        let temporary = model.active_tab;
        model.tab.current.revision += 1;
        model.request_close_tab(temporary, &ui);
        assert_eq!(ui.get_dialog(), 4);
        drop(model);
        click(491.0,429.0);
        let mut model = app.borrow_mut();
        assert_eq!(model.tabs.len(), count - 1);
        model.request_new(&ui);
        ui.set_table_rows(4);
        ui.set_table_columns(5);
        ui.set_table_options(true);
        drop(model);
        table_capture = capture();
        ui.set_table_options(false);
        let mut model = app.borrow_mut();
        model.select_tool(26, &ui);
        model.begin(0.20,0.24,&ui);
        model.finish(0.63,0.56,false,&ui);
        assert!(matches!(&model.page().items[0], Item::Table { rows: 4, columns: 5, .. }));
        model.select_tool(0, &ui);
        model.double_click(0.24, 0.275, &ui);
        assert!(matches!(model.dialog, Some(crate::Dialog::TableCell(0, 0))));
        model.confirm("Cellule éditable", &ui);
        assert!(matches!(&model.page().items[0], Item::Table { cells, .. } if cells.get(&0).is_some_and(|text| text == "Cellule éditable")));
        model.undo(&ui);
        assert!(matches!(&model.page().items[0], Item::Table { cells, .. } if cells.is_empty()));
        model.redo(&ui);
        model.select_tool(4, &ui);
        model.settings.text.color = model.settings.colors[1];
        model.select_color(2, &ui);
        ui.set_formula_mode(true);
        model.begin(0.47, 0.68, &ui);
        model.drag(0.63, 0.77, &ui);
        model.finish(0.63, 0.77, false, &ui);
        assert_eq!(ui.get_entry_angle(), 0.0);
        assert!(ui.get_entry().is_empty());
        assert_eq!(ui.get_entry_color(), ui.get_colors().row_data(2).unwrap().ink);
        assert!(ui.get_selection_width() >= 0.16 && ui.get_selection_height() >= 0.09);
        drop(model);
        let frame_x = ((ui.get_selection_x() + ui.get_selection_width() * 0.5) * WIDTH as f32).round() as usize;
        let frame_y = (46.0 + ui.get_selection_y() * board_height).round() as usize;
        let frame_pixels = |pixels: &[Rgb8Pixel]| (frame_y - 2..frame_y + 3).any(|y| !white(&pixels[y * WIDTH + frame_x]));
        blank_formula_capture = capture();
        assert!(frame_pixels(&blank_formula_capture), "le cadre est dessiné avant le premier caractère");
        click(frame_x as f32, frame_y as f32 + 20.0);
        assert_eq!(ui.get_dialog(), 1, "un clic dans le cadre garde la formule en cours de saisie");
        click(1010.0, 274.0);
        click(1188.0, 570.0);
        click(1010.0, 397.0);
        click(1048.0, 570.0);
        fraction_capture = capture();
        type_key(char::from(Key::Return).to_string().into());
        let mut model = app.borrow_mut();
        assert_eq!(ui.get_entry().as_str(), r"\frac{x}{3}");
        model.edit_preview(&ui);
        assert!(ui.get_formula_preview().size().width > 0);
        drop(model);
        click(1106.0, 496.0);
        assert_eq!(ui.get_entry_color(), ui.get_colors().row_data(3).unwrap().ink);
        formula_capture = capture();
        assert!(frame_pixels(&formula_capture), "le cadre accompagne la saisie");
        let mut model = app.borrow_mut();
        model.select_tool(4, &ui);
        assert!(matches!(&model.page().items[1], Item::Text { color, style: Some(style), .. }
            if style.equation && *color == model.settings.colors[3]));
        assert_eq!(model.settings.text.color, model.settings.colors[1]);
        drop(model);
        assert!(!frame_pixels(&capture()), "le cadre disparaît après validation");
        let mut model = app.borrow_mut();
        model.begin(0.47, 0.79, &ui);
        model.finish(0.47, 0.79, false, &ui);
        ui.set_entry_angle(-32.0);
        drop(model);
        for character in "Écriture inclinée".chars() { type_key(character.to_string().into()); }
        assert_eq!(ui.get_entry().as_str(), "Écriture inclinée");
        app.borrow_mut().edit_preview(&ui);
        assert!(ui.get_caret_visible());
        assert!(ui.get_caret_x() > 0.0);
        slint::platform::update_timers_and_animations();
        let phase = ui.get_caret_phase();
        std::thread::sleep(std::time::Duration::from_millis(560));
        slint::platform::update_timers_and_animations();
        assert_ne!(ui.get_caret_phase(), phase, "le curseur incliné clignote");
        tilted_capture = capture();
        let mut model = app.borrow_mut();
        model.confirm("Écriture inclinée", &ui);
        assert!(matches!(&model.page().items[2], Item::Rotated { radians, .. } if (radians.to_degrees() - 328.0).abs() < 0.01));
        model.begin(0.50, 0.85, &ui);
        model.finish(0.50, 0.85, false, &ui);
        assert_eq!(ui.get_entry_angle(), 0.0);
        model.cancel(&ui);
        ui.set_formula_mode(true);
        model.begin(0.50, 0.85, &ui);
        model.finish(0.50, 0.85, false, &ui);
        assert_eq!(ui.get_entry_angle(), 0.0);
        model.cancel(&ui);
    }

    {
        let mut model = app.borrow_mut();
        model.request_new(&ui);
        model.select_tool(4, &ui);
        model.begin(0.25, 0.25, &ui);
        model.finish(0.25, 0.25, false, &ui);
        ui.set_entry("Texte à reprendre".into());
        let draft = model.recovery_draft(&ui);
        let mut reopened = App::new(Renderer::new());
        reopened.recover(model.recovery_session(draft.as_ref()));
        assert!(reopened.tab.dirty());
        assert_eq!(reopened.active_tab, model.active_tab);
        assert!(matches!(&reopened.page().items[0], Item::Text { text, .. } if text == "Texte à reprendre"));
        model.cancel(&ui);
        model.insert_page(InsertPage::After, &ui);
        model.select_page(0, &ui);
    }
    toolbar_click(28);
    assert!(ui.get_classroom_open() && ui.get_classroom_section() == 0);
    ui.set_slide_first(1);
    ui.set_slide_last(2);
    ui.set_slide_seconds(3);
    let slideshow = capture();
    ui.invoke_classroom_action(0);
    assert!(ui.get_projecting() && ui.get_slide_running());
    ui.invoke_classroom_action(1);
    assert!(ui.get_slide_active() && !ui.get_slide_running());
    ui.invoke_classroom_action(9);
    assert_eq!(ui.get_active_page(), 1);
    ui.invoke_classroom_action(9);
    assert_eq!(ui.get_active_page(), 1, "la projection ne crée aucune page");
    ui.invoke_classroom_action(11);
    assert_eq!(ui.get_projection_scale(), 125);
    let projection = capture();
    {
        let mut model = app.borrow_mut();
        let now = std::time::Instant::now();
        model.classroom.slideshow.toggle(now);
        assert!(model.classroom.slideshow.advance(1, now + std::time::Duration::from_secs(60)).is_none());
        model.refresh_classroom(&ui, now);
    }
    assert!(ui.get_slide_finished());
    ui.invoke_classroom_action(21);
    assert!(ui.get_slide_running() && !ui.get_slide_finished());
    assert_eq!(ui.get_active_page(), 0);
    ui.invoke_classroom_action(2);
    assert!(!ui.get_projecting());
    toolbar_click(29);
    assert!(ui.get_classroom_open() && ui.get_classroom_section() == 1);
    ui.set_drawing_names(" Alice  \nMélissa\nYanis\nMathis\nLou\nSofia".into());
    ui.set_drawing_title("6e A".into());
    ui.invoke_classroom_action(18);
    assert_eq!(app.borrow().settings.drawing_names, "Alice\nMélissa\nYanis\nMathis\nLou\nSofia");
    ui.invoke_classroom_action(26);
    ui.set_drawing_names("Tess\nHugo".into());
    ui.set_drawing_title("6e B".into());
    ui.invoke_classroom_action(18);
    assert_eq!(ui.get_drawing_lists().row_count(), 2);
    click(1075.0, 237.0);
    for _ in 0..4 {
        for _ in 0..4 { type_key(char::from(Key::Backspace).to_string().into()); let _ = capture(); }
        assert!(ui.get_drawing_title().is_empty(), "le nom reste modifiable lorsque le champ devient vide");
        for ch in "5e B".chars() { type_key(ch.to_string().into()); let _ = capture(); }
    }
    assert_eq!(ui.get_drawing_title(), "5e B");
    ui.invoke_classroom_action(18);
    assert_eq!(ui.get_drawing_lists().row_count(), 2);
    assert_eq!(ui.get_drawing_lists().row_data(1).unwrap(), "5e B");
    ui.invoke_load_drawing_list(0);
    assert!(ui.get_drawing_names().starts_with("Alice"));
    ui.invoke_classroom_action(19);
    assert_eq!(ui.get_wheel_image().size().width, 720);
    ui.set_drawing_names("Alexandre-Maximilien\nMélissa\nYanis\nMathis\nLou\nSofia\nJean-Christophe\nMaya\nJean-Baptiste\nInès\nMaël\nJules\nAlexandrine".into());
    ui.invoke_classroom_action(19);
    let wheel = capture();
    ui.invoke_classroom_action(6);
    assert!(ui.get_wheel_running());
    ui.invoke_classroom_action(7);
    assert!(!ui.get_wheel_running());
    ui.set_classroom_open(false);
    let interactive;
    {
        let mut model = app.borrow_mut();
        model.select_page(0, &ui);
        model.classroom_action(24, &ui);
        ui.set_activity_label("Afficher la solution".into());
        ui.set_activity_size(27.0);
    }
    interactive = capture();
    {
        let mut model = app.borrow_mut();
        model.classroom_action(13, &ui);
        model.begin(0.18, 0.35, &ui);
        model.drag(0.30, 0.42, &ui);
        model.finish(0.30, 0.42, false, &ui);
        assert!(matches!(model.page().items[0].activity(), Some(crate::Activity::Reveal)));
        assert!(matches!(model.page().items[0].unrotated(), Item::Panel { appearance: Some(style), .. }
            if style.label == "Afficher la solution" && style.size == 27.0));
        model.selected = Some(0);
        model.selection_action(11, &ui);
        ui.set_activity_label("Voir la réponse".into());
        model.classroom_action(25, &ui);
        assert!(matches!(model.page().items[0].unrotated(), Item::Panel { appearance: Some(style), .. }
            if style.label == "Voir la réponse"));
        ui.set_activity_label("Carte".into());
        model.classroom_action(16, &ui);
        model.begin(0.33, 0.35, &ui);
        model.finish(0.43, 0.43, false, &ui);
        ui.set_activity_label("Destination".into());
        model.classroom_action(17, &ui);
        model.begin(0.58, 0.35, &ui);
        model.finish(0.73, 0.46, false, &ui);
        ui.set_activity_target(2);
        model.classroom_action(14, &ui);
        model.begin(0.39, 0.55, &ui);
        model.finish(0.53, 0.62, false, &ui);
        assert_eq!(model.page().items.len(), 4);
        model.move_page(1, 0, &ui);
        model.select_page(1, &ui);
        model.project(true, &ui);
        let center = |model: &App, index: usize| {
            let [a, b] = model.bounds(&model.page().items[index]);
            a.offset(crate::p((b.x - a.x) * 0.5, (b.y - a.y) * 0.5))
        };
        let cover = center(&model, 0);
        model.activate_activity(cover, &ui);
        assert!(model.revealed.contains(&0));
        model.activate_activity(cover, &ui);
        assert!(!model.revealed.contains(&0));
        let card = center(&model, 1);
        let container = center(&model, 2);
        model.activate_activity(card, &ui);
        model.activate_activity(container, &ui);
        assert!(model.associations.contains_key(&1));
        let link = center(&model, 3);
        model.activate_activity(link, &ui);
        assert_eq!(ui.get_active_page(), 0, "le lien suit la page réordonnée");
        model.project(false, &ui);
    }

    {
        let mut model = app.borrow_mut();
        model.select_tool(14, &ui);
        let before = model.page().items.len();
        model.begin(0.31, 0.30, &ui);
        model.drag(0.69, 0.30, &ui);
        model.finish(0.69, 0.30, false, &ui);
        assert_eq!(model.page().items.len(), before, "le premier geste fixe les deux extrémités");
        let target = model.view.point(0.50, 0.15);
        model.bend_curve(0.50, 0.15, &ui);
        model.begin(0.50, 0.15, &ui);
        model.finish(0.50, 0.15, false, &ui);
        assert!(matches!(model.page().items.last(), Some(Item::Vector { points, .. })
            if points.len() == 49 && points[24].distance(target) < 0.01));
    }
    let curve = capture();
    {
        let mut model = app.borrow_mut();
        model.select_tool(5, &ui);
        model.begin(0.28, 0.52, &ui);
        model.finish(0.46, 0.68, false, &ui);
        model.select_tool(0, &ui);
        model.selected = Some(model.page().items.len() - 1);
        model.refresh_selection(&ui);
        assert!(ui.get_selection_segment());
        let index = model.selected.unwrap();
        let ([start, end], width) = model.page().items[index].straight_segment().unwrap();
        let corners = model.rotation_geometry(&model.page().items[index]).corners;
        assert!(((corners[1] - corners[0]) - (end - start)).distance(Point::default()) < 0.01);
        let point = |p: Point| {
            let at = p - model.view.origin;
            (at.x / model.view.extent.x, at.y / model.view.extent.y)
        };
        let (x, y) = point(end);
        let direction = end - start;
        let (fx, fy) = point(end.offset(direction).offset(crate::p(-direction.y * 0.3, direction.x * 0.3)));
        model.begin_resize(x, y, 1, 0, &ui);
        model.drag(fx, fy, &ui);
        model.finish(fx, fy, false, &ui);
        let ([fixed, extended], new_width) = model.page().items[index].straight_segment().unwrap();
        assert_eq!(width, new_width);
        assert_eq!(start, fixed);
        assert!(extended.distance(end.offset(direction)) < 0.02);
    }
    let segment = capture();
    {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let mut model = app.borrow_mut();
        model.request_new(&ui);
        let image = STANDARD.encode(tiny_skia::Pixmap::new(100, 100).unwrap().encode_png().unwrap());
        let start = crate::p(200.0, 100.0);
        let end = crate::p(500.0, 400.0);
        let page = model.page_mut();
        page.image = Some(image.into());
        page.pdf_page = Some(1);
        page.source_extent = Some([start,end]);
        model.make_pdf_editable(&ui);
        assert!(model.page().image.is_none());
        assert!(model.page().pdf_page.is_none());
        assert!(ui.get_selection_image());
        let (x,y) = ((start.x-model.view.origin.x)/model.view.extent.x, (start.y-model.view.origin.y)/model.view.extent.y);
        ui.set_crop_mode(true);
        model.begin_resize(x,y,-1,-1,&ui);
        let (to_x,to_y) = (x + 60.0/model.view.extent.x, y + 90.0/model.view.extent.y);
        model.drag(to_x,to_y,&ui);
        model.finish(to_x,to_y,false,&ui);
        let (image, placement) = model.page().items[0].raster_geometry().unwrap();
        let cropped = crate::render::decode_image(&STANDARD.decode(image.as_bytes()).unwrap()).unwrap();
        assert!((79..=81).contains(&cropped.width()) && (69..=71).contains(&cropped.height()));
        assert!(placement.origin.distance(crate::p(260.0,190.0)) < 5.0);
        model.undo(&ui);
        assert_eq!(model.page().items[0].raster_geometry().unwrap().1.origin, start);
        let mut text = Item::Text { position: start, text: "Taille fixe".into(), color: [20,30,40], size: 31.0, style: None };
        crate::resize_text_box(&model.renderer, &mut text, start, crate::p(2.0, 1.4));
        assert!(matches!(text, Item::Text { size, style: Some(style), .. }
            if size == 31.0 && style.width > 100.0 && style.height > 40.0));

    }

    for accept in [false, true] {
        let mut model = app.borrow_mut();
        model.pick_layer(0, &ui);
        let image = model.page().items[0].raster_geometry().unwrap().0.clone();
        let (send, result) = std::sync::mpsc::channel();
        send.send(Ok(crate::ocr::ResultImage { cleaned: image, text: vec![crate::ocr::Text {
            line: 0, text: "10".into(), bounds: [0.1, 0.1, 0.2, 0.2], color: [20,30,40],
        }, crate::ocr::Text {
            line: 0, text: "20".into(), bounds: [0.6, 0.1, 0.7, 0.2], color: [20,30,40],
        }] })).unwrap();
        model.ocr_job = Some(crate::OcrJob { tab: model.active_tab, page: model.tab.current.page,
            revision: model.tab.current.revision, index: 0, result });
        model.poll_ocr(&ui);
        assert!(ui.get_ocr_review_open());
        assert_eq!(model.page().items.len(), 1);
        drop(model);
        let _ = capture();
        if accept { ui.invoke_confirm("".into()); } else { ui.invoke_cancel(); }
        let _ = capture();
        assert!(!ui.get_ocr_review_open());
        assert_eq!(app.borrow().page().items.len(), if accept { 2 } else { 1 });
        if accept {
            let mut model = app.borrow_mut();
            model.pick_layer(1, &ui);
            let original = model.page().items[1].clone();
            model.edit_selected_text(&ui);
            let text = ui.get_entry();
            let base = App::entry_format(&ui);
            let draft = model.entry_style(&ui, &text, &base);
            assert!(model.positioned_entry_style(&text, &base, &draft).is_some());
            assert!(ui.get_entry_custom());
            drop(model);
            let _ = capture();
            ui.invoke_confirm(text);
            assert_eq!(app.borrow().page().items[1], original);
            let mut model = app.borrow_mut();
            let Item::Text { position, style: Some(style), .. } = original.unrotated() else { panic!("bloc OCR manquant"); };
            let at = *position - model.view.origin;
            let x = (at.x + 1.0) / model.view.extent.x;
            let y = (at.y + 1.0) / model.view.extent.y;
            model.double_click(x, y, &ui);
            assert_eq!(ui.get_dialog(), 1);
            drop(model);
            assert!(ui.get_caret_visible(), "le bloc OCR prend le focus clavier");
            type_key("9".into());
            assert_eq!(ui.get_entry().as_str(), "910 20");
            ui.invoke_confirm(ui.get_entry());
            let model = app.borrow();
            let Item::Text { text, style: Some(updated), .. } = model.page().items[1].unrotated() else { panic!("bloc édité manquant"); };
            assert_eq!(text, "910 20");
            let native = updated.native_layout.as_deref().expect("positions OCR conservées");
            assert_eq!(native.runs[1], style.native_layout.as_deref().unwrap().runs[1]);

        }

    }

    {
        ui.set_dock_right(false);
        ui.set_palette_factor(1.0);
        let count = app.borrow().page().items.len();
        app.borrow_mut().camera_frame = Some(image::RgbImage::from_pixel(120, 80, image::Rgb([17, 137, 199])));
        ui.set_camera_open(true);
        ui.set_camera_mask(true);
        ui.set_camera_left(0.25);
        ui.set_camera_top(0.25);
        ui.set_camera_right(0.75);
        ui.set_camera_bottom(0.75);
        app.borrow().present_camera(&ui);
        let preview = ui.get_camera_image().to_rgba8().unwrap();
        let pixels = preview.as_slice();
        assert_eq!(pixels[0], slint::Rgba8Pixel::new(255,255,255,255));
        assert_eq!(pixels[45 * 120 + 60], slint::Rgba8Pixel::new(17,137,199,255));

        let colored_bounds = || {
            let frame = capture();
            let x = frame.iter().enumerate().filter(|(_, p)| [p.r, p.g, p.b] == [17,137,199])
                .map(|(i, _)| i % WIDTH).collect::<Vec<_>>();
            (*x.iter().min().unwrap(), *x.iter().max().unwrap())
        };
        let initial = colored_bounds();
        drag_pointer(LogicalPosition::new(122.0, 81.0), LogicalPosition::new(164.0, 116.0));
        let moved = colored_bounds();
        assert_eq!(moved, (initial.0 + 42, initial.1 + 42));
        drag_pointer(LogicalPosition::new(888.0, 608.0), LogicalPosition::new(947.0, 681.0));
        let resized = colored_bounds();
        assert!(resized.1 - resized.0 > moved.1 - moved.0);
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(560.0, 320.0), delta_x: 0.0, delta_y: 120.0,
        });
        let zoomed = colored_bounds();
        assert!(zoomed.1 - zoomed.0 > resized.1 - resized.0);

        ui.set_camera_mask(false);
        ui.set_camera_draw_mask(true);
        app.borrow().present_camera(&ui);
        assert_eq!(ui.get_camera_image().to_rgba8().unwrap().as_slice()[0], slint::Rgba8Pixel::new(17,137,199,255));
        assert!(!ui.get_camera_mask());
        drag_pointer(LogicalPosition::new(380.0, 250.0), LogicalPosition::new(570.0, 370.0));
        assert!(ui.get_camera_mask());
        assert!(!ui.get_camera_draw_mask());
        let mut model = app.borrow_mut();
        model.camera_capture(true, [0.25, 0.25, 0.75, 0.75], &ui);
        assert!(!ui.get_camera_open());
        assert_eq!(model.page().items.len(), count + 1);
        let (image, _) = model.page().items.last().unwrap().raster_geometry().unwrap();
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let pixels = crate::render::decode_image(&STANDARD.decode(image.as_bytes()).unwrap()).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (60, 40));
    }

    toolbar_click(37);
    assert!(ui.get_camera_book());
    assert_eq!(ui.get_book_index(), -1);
    let _ = capture();
    let _ = capture();
    ui.invoke_book_action(0, 0, "".into());
    assert!(!ui.get_camera_book());
    let _ = capture();

    if let Some(path) = std::env::var_os("TBIWAN_UI_TEST_BOOK") {
        app.borrow_mut().settings.books.push(crate::settings::Book {
            name: "Livre de contrôle".into(), path: path.into(), page: 1,
        });
        let finish_page = |expected| {
            let start = std::time::Instant::now();
            while ui.get_book_busy() && start.elapsed() < std::time::Duration::from_secs(20) {
                app.borrow_mut().poll_camera(&ui);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(!ui.get_book_busy());
            assert_eq!(ui.get_book_page(), expected);
            assert!(ui.get_camera_image().size().height >= 3100);
        };
        toolbar_click(37);
        finish_page(1);
        assert!(app.borrow().book_prefetch.as_ref().is_some_and(|(page, _)| *page == 2));
        let page_fit = capture();
        click(203.0, 149.0);
        let width_fit = capture();
        assert!(width_fit != page_fit, "le mode pleine largeur modifie le rendu");
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(575.0, 386.0), delta_x: 0.0, delta_y: -120.0,
        });
        assert!(capture() != width_fit, "la molette fait défiler la page agrandie");
        let scrolled = capture();
        click(365.0, 149.0);
        let page_region = |frame: &[Rgb8Pixel]| {
            frame.chunks_exact(WIDTH).skip(240).take(200)
                .flat_map(|row| row[280..730].iter().copied())
                .collect::<Vec<_>>()
        };
        let zoomed = page_region(&capture());
        assert!(zoomed != page_region(&scrolled), "le curseur agrandit la page du PDF");
        drag_pointer(LogicalPosition::new(575.0, 386.0), LogicalPosition::new(640.0, 386.0));
        let panned_x = page_region(&capture());
        assert!(panned_x != zoomed, "la page agrandie se déplace horizontalement au clic maintenu");
        drag_pointer(LogicalPosition::new(575.0, 386.0), LogicalPosition::new(575.0, 312.0));
        assert!(page_region(&capture()) != panned_x, "la page agrandie se déplace verticalement au clic maintenu");
        click(168.0, 149.0);
        assert!(capture() != scrolled, "l’icône de page entière rétablit l’ajustement");
        ui.invoke_book_action(5, 0, "2".into());
        assert!(app.borrow().book_prefetch.is_none());
        finish_page(2);
        ui.invoke_book_action(5, 0, "3".into());
        finish_page(3);
        let before = app.borrow().page().items.len();
        ui.set_camera_trace(true);
        ui.set_camera_insert_region(true);
        drag_pointer(LogicalPosition::new(390.0, 280.0), LogicalPosition::new(550.0, 360.0));
        assert!(!ui.get_camera_open());
        assert!(!ui.get_camera_book());
        assert_eq!(app.borrow().page().items.len(), before + 1);
    }

    ui.set_media_video(true);
    ui.set_media_open(true);
    ui.set_media_left(0.25);
    ui.set_media_top(0.20);
    ui.set_media_right(0.75);
    ui.set_media_bottom(0.60);
    assert!((ui.get_media_x() - 320.0).abs() < 1.0);
    assert!((ui.get_media_w() - 640.0).abs() < 1.0);
    assert!(ui.get_media_y() > 46.0);
    assert!(!ui.get_media_hidden());
    ui.set_settings_open(true);
    assert!(ui.get_media_hidden());
    ui.set_settings_open(false);
    ui.set_media_open(false);

    let calculator = RefCell::new(crate::calculator::Calculator::default());
    let last_calculation = Rc::new(RefCell::new(String::new()));
    {
        let last = last_calculation.clone();
        ui.on_calculate(move |mode, input, auxiliary, angle, display| {
            let (text, plot) = calculator.borrow_mut().run(mode, input.as_str(), auxiliary.as_str(), angle, display);
            *last.borrow_mut() = text.clone();
            crate::calculator_output(mode, display, text, plot)
        });
        ui.on_edit_calculation(|input, token, cursor, anchor, erase| {
            crate::edit_calculator_field(input.to_string(), token.as_str(), cursor, anchor, erase)
        });
    }
    toolbar_click(38);
    assert!(ui.get_calculator_open());
    let _ = capture();
    let seven = LogicalPosition::new(420.0, 435.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: seven });
    let raised = capture();
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: seven, button });
    let depressed = capture();
    assert_ne!(raised[424 * WIDTH + 430], depressed[424 * WIDTH + 430], "la touche s’enfonce avant le relâchement");
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: seven, button });
    click(845.0, 545.0);
    click(526.0, 435.0);
    click(845.0, 600.0);
    assert_eq!(last_calculation.borrow().as_str(), "15");
    click(845.0, 330.0);
    click(630.0, 435.0);
    click(845.0, 600.0);
    assert_eq!(last_calculation.borrow().as_str(), "16", "DEL efface le 8 avant la saisie du 9");
    let erased = ui.invoke_edit_calculation("7+π²".into(), "#".into(), 6, 2, true);
    assert_eq!(erased.text.as_str(), "7+");
    assert_eq!(erased.cursor, 2);
    let fraction = ui.invoke_edit_calculation("π".into(), "@fraction".into(), 2, 0, false);
    assert_eq!(fraction.text.as_str(), "(π)/()");
    assert_eq!(fraction.cursor, 6);
    let exact = ui.invoke_calculate(0, "1/3+1/6".into(), "".into(), 0, 0);
    assert_eq!(exact.numerator.as_str(), "1");
    assert_eq!(exact.denominator.as_str(), "2");
    let calculator_capture = capture();
    click(861.0, 70.0);
    assert!(!ui.get_calculator_open());

    if let Some(directory) = std::env::var_os("TBIWAN_UI_TEST_OUTPUT") {
        let directory = std::path::PathBuf::from(directory);
        for (name, pixels) in [("calculatrice.png", calculator_capture), ("tableau-blanc.png", empty), ("onglets.png", tabs), ("commandes-palette.png", menu), ("palette-droite.png", right),
            ("clic-droit.png", context), ("selection.png", selection), ("rotation.png", rotated), ("saisie-directe.png", writing), ("edition-directe.png", editing),
            ("miniatures.png", thumbnails), ("formes.png", shapes), ("minuteur.png", timer), ("reglages.png", settings),
            ("survol.png", tooltip), ("couleurs.png", colors), ("instruments.png", instruments),
            ("reglages-general.png", general_settings), ("formules.png", formula_capture), ("tableau.png", table_capture),
            ("diaporama.png", slideshow), ("roue-des-prenoms.png", wheel), ("bouton-interactif.png", interactive), ("segment-courbe.png", curve), ("trait-selection.png", segment), ("projection.png", projection), ("fonds-superposes.png", backgrounds), ("rideau.png", curtain), ("cadre-formule-vide.png", blank_formula_capture), ("fraction.png", fraction_capture), ("ecriture-inclinee.png", tilted_capture)] {
            let bytes: Vec<_> = pixels.into_iter().flat_map(|pixel| [pixel.r, pixel.g, pixel.b]).collect();
            image::save_buffer(directory.join(name), &bytes, WIDTH as u32, HEIGHT as u32, image::ColorType::Rgb8).unwrap();
        }

        let (width, height) = (WIDTH * 2, HEIGHT * 2);
        ui.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
        ui.window().set_size(PhysicalSize::new(width as u32, height as u32));
        WindowAdapter::request_redraw(window.as_ref());
        let mut pixels = vec![Rgb8Pixel::default(); width * height];
        assert!(window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width);
        }));
        assert!(pixels[..width * 86].chunks_exact(width).any(|row| row[30..290].iter().any(|pixel| !white(pixel))));
        let bytes: Vec<_> = pixels.into_iter().flat_map(|pixel| [pixel.r, pixel.g, pixel.b]).collect();
        image::save_buffer(directory.join("interface-200.png"), &bytes, width as u32, height as u32, image::ColorType::Rgb8).unwrap();
    }
}
