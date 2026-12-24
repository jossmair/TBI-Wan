use std::{borrow::Cow, cell::Cell, rc::Rc};

use slint::{ComponentHandle, winit_030::WinitWindowAccessor};
use wry::{
    NewWindowResponse, Rect, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    dpi::{PhysicalPosition, PhysicalSize},
    http::{HeaderValue, Method, Response, StatusCode},
};

use crate::TbiWan;

const HTML: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/classwiz.html"));
const ORIGIN: &str = "https://classwiz.localhost/";

pub fn available() -> bool {
    !HTML.is_empty()
}

#[derive(Default)]
pub struct Panel {
    view: Option<WebView>,
    position: Option<(u32, u32, u32)>,
    moved: bool,
    drag_delta: Rc<Cell<(i32, i32)>>,
    visible: bool,
    close: Rc<Cell<bool>>,
}

impl Panel {
    pub fn sync(&mut self, root: &TbiWan) -> wry::Result<()> {
        if self.close.replace(false) {
            root.set_calculator_open(false);
        }
        if !root.get_calculator_open() {
            self.drag_delta.set((0, 0));
            if self.visible && let Some(view) = &self.view {
                view.set_visible(false)?;
                let _ = view.focus_parent();
                self.visible = false;
            }
            return Ok(());
        }

        root.window().with_winit_window(|native| {
            let size = native.inner_size();
            let dpi = native.scale_factor();
            let margin = ((72.0 * dpi).round() as u32).min(size.width / 4).min(size.height / 4);
            let height = ((632.0 * dpi).round() as u32)
                .min(size.height.saturating_sub(2 * margin))
                .min((f64::from(size.width.saturating_sub(2 * margin)) / 0.478) as u32);
            if height == 0 { return Ok(()); }
            let width = (f64::from(height) * 0.478).round() as u32;
            let (dx, dy) = self.drag_delta.replace((0, 0));
            self.moved |= dx != 0 || dy != 0;
            let mut x = size.width.saturating_sub(width + margin);
            let mut y = (size.height - height) / 2;
            if self.moved && let Some((previous_x, previous_y, _)) = self.position {
                x = previous_x.saturating_add_signed(dx).min(size.width - width);
                y = previous_y.saturating_add_signed(dy).min(size.height - height);
            }
            let bounds = Rect {
                position: PhysicalPosition::new(x as i32, y as i32).into(),
                size: PhysicalSize::new(width, height).into(),
            };
            let placement = (x, y, height);

            if let Some(view) = &self.view {
                if self.position != Some(placement) { view.set_bounds(bounds)?; }
                if !self.visible { view.set_visible(true)?; view.focus()?; }
            } else {
                let close = self.close.clone();
                let drag_delta = self.drag_delta.clone();
                let view = WebViewBuilder::new()
                    .with_https_scheme(true)
                    .with_url("classwiz://localhost/")
                    .with_bounds(bounds)
                    .with_background_color((255, 255, 255, 255))
                    .with_browser_accelerator_keys(false)
                    .with_default_context_menus(false)
                    .with_hotkeys_zoom(false)
                    .with_navigation_handler(|url| url == ORIGIN)
                    .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                    .with_initialization_script(r#"document.addEventListener('DOMContentLoaded', () => {
                        const bar = document.querySelector('.window-bar');
                        if (bar) {
                            bar.style.touchAction = 'none';
                            bar.style.boxSizing = 'border-box';
                            let drag;
                            bar.addEventListener('pointerdown', event => {
                                if (drag || !event.isPrimary || event.button !== 0 || event.target.closest('button')) return;
                                drag = { id: event.pointerId, x: event.screenX, y: event.screenY };
                                bar.setPointerCapture(event.pointerId);
                            });
                            const move = event => {
                                if (drag?.id !== event.pointerId) return;
                                const dx = Math.round((event.screenX - drag.x) * devicePixelRatio);
                                const dy = Math.round((event.screenY - drag.y) * devicePixelRatio);
                                if (dx || dy) window.ipc.postMessage(`move:${dx}:${dy}`);
                                drag.x = event.screenX;
                                drag.y = event.screenY;
                            };
                            bar.addEventListener('pointermove', move);
                            bar.addEventListener('pointerup', move);
                            bar.addEventListener('lostpointercapture', () => { drag = undefined; });
                        }
                        const minimize = document.querySelector('[data-window-action="minimize"]');
                        if (minimize) minimize.style.display = 'none';
                        document.addEventListener('keydown', event => {
                            if (event.key === 'Escape' && document.getElementById('menu-cw')?.classList.contains('hidden')) {
                                window.ipc.postMessage('close');
                            }
                        });
                    });"#)
                    .with_ipc_handler(move |request| {
                        if request.uri().to_string() != ORIGIN {
                            return;
                        }
                        if request.body() == "close" {
                            close.set(true);
                        } else if let Some(delta) = request.body().strip_prefix("move:")
                            && let Some((dx, dy)) = delta.split_once(':')
                            && let (Ok(dx), Ok(dy)) = (dx.parse::<i32>(), dy.parse::<i32>())
                        {
                            let (x, y) = drag_delta.get();
                            drag_delta.set((x.saturating_add(dx), y.saturating_add(dy)));
                        }
                    })
                    .with_custom_protocol("classwiz".into(), |_, request| {
                        let (status, data) = if request.method() == Method::GET && request.uri().path() == "/" {
                            (StatusCode::OK, HTML)
                        } else { (StatusCode::NOT_FOUND, &[][..]) };
                        let mut response = Response::new(Cow::Borrowed(data));
                        *response.status_mut() = status;
                        response.headers_mut().insert("content-type", HeaderValue::from_static("text/html; charset=utf-8"));
                        response
                    })
                    .build_as_child(native)?;
                view.focus()?;
                self.view = Some(view);
            }
            self.position = Some(placement);
            self.visible = true;
            Ok(())
        }).unwrap_or(Ok(()))
    }
}
