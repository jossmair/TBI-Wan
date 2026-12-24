use std::{borrow::Cow, error::Error, path::PathBuf};

use tao::{
    dpi::{LogicalSize, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::WindowExtWindows,
    window::{Window, WindowBuilder},
};
use windows_sys::Win32::{
    Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn},
    UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
};
use wry::{
    NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows,
    http::{Method, Response, StatusCode},
};

const TITLE: &str = "Calculatrice Collège";
const HOME: &str = "https://studio.localhost/";
const DOCUMENT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/studio.html"));

#[derive(Clone, Copy)]
enum Action {
    Drag,
    Minimize,
    Close,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoopBuilder::<Action>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(312, 632))
        .with_min_inner_size(LogicalSize::new(250, 420))
        .with_decorations(false)
        .with_transparent(true)
        .with_visible(false)
        .build(&event_loop)?;

    let profile = std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("Studio Calculatrices College")
        .join("WebView2");
    let mut context = WebContext::new(Some(profile));
    let actions = event_loop.create_proxy();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_transparent(true)
        .with_https_scheme(true)
        .with_url("studio://localhost/")
        .with_custom_protocol("studio".into(), |_, request| {
            let (status, body) = if request.method() == Method::GET && request.uri().path() == "/" {
                (StatusCode::OK, DOCUMENT)
            } else {
                (StatusCode::NOT_FOUND, &[][..])
            };
            let mut response = Response::new(Cow::Borrowed(body));
            *response.status_mut() = status;
            response.headers_mut().insert(
                "content-type",
                wry::http::HeaderValue::from_static("text/html; charset=utf-8"),
            );
            response
        })
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false)
        .with_hotkeys_zoom(false)
        .with_navigation_handler(|url| url == HOME)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |request| {
            if request.uri().to_string() != HOME {
                return;
            }
            let action = match request.body().as_str() {
                "drag" => Action::Drag,
                "minimize" => Action::Minimize,
                "close" => Action::Close,
                _ => return,
            };
            let _ = actions.send_event(action);
        })
        .build(&window)?;

    let mut classwiz_size = window.inner_size();
    set_classwiz_region(&window, classwiz_size);
    window.set_visible(true);
    event_loop.run(move |event, _, flow| {
        let _keep_alive = &webview;
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
            | Event::UserEvent(Action::Close) => *flow = ControlFlow::Exit,
            Event::UserEvent(Action::Drag) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(Action::Minimize) => window.set_minimized(true),
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } if classwiz_size != size => {
                classwiz_size = size;
                set_classwiz_region(&window, classwiz_size);
            }
            _ => {}
        }
    });
}

fn set_classwiz_region(window: &Window, size: PhysicalSize<u32>) {
    if size.width == 0 || size.height == 0 {
        return;
    }

    // Match the dimensions, insets and corner radii of the ClassWiz case in CSS.
    let ratio = 717.0 / 1500.0;
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    let case_height = height.min(width / ratio);
    let case_width = case_height * ratio;
    let left = (width - case_width) / 2.0 + case_width * 0.0042;
    let top = (height - case_height) / 2.0 + case_height * 0.0028;
    let (x, y) = window
        .inner_position()
        .ok()
        .zip(window.outer_position().ok())
        .map_or((0, 0), |(client, frame)| {
            (client.x - frame.x, client.y - frame.y)
        });

    // On success Windows owns the region. Only release it if the call fails.
    unsafe {
        let region = CreateRoundRectRgn(
            x + left.ceil() as i32,
            y + top.ceil() as i32,
            x + (width - left).floor() as i32,
            y + (height - top).floor() as i32,
            (case_width * 0.286).round() as i32,
            (case_height * 0.137).round() as i32,
        );
        if !region.is_null() && SetWindowRgn(window.hwnd() as _, region, 1) == 0 {
            DeleteObject(region);
        }
    }
}

pub fn show_startup_error(error: &str) {
    let title: Vec<u16> = TITLE.encode_utf16().chain([0]).collect();
    let message: Vec<u16> = format!(
        "Impossible d’ouvrir le Studio. Vérifiez que Microsoft Edge WebView2 Runtime est installé.\n\n{error}"
    )
    .encode_utf16()
    .chain([0])
    .collect();
    // Both strings remain valid and null-terminated for the duration of the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}
