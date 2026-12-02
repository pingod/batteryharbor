//! The BatteryHarbor window and tray.
//!
//! The GUI is a readout, not a second engine: it renders what `batteryharbor-status` reports,
//! through the same sampler thread the window's 1 Hz tick reads. The only writes are the
//! user's own: the two reminder settings (shared with `batteryharbord`) and a monitor
//! brightness or volume the user moved a slider for.
//!
//! `--screenshot PATH` presents the window, waits for the first pass, writes a PNG and exits.
//! It exists so the layout can be checked without a human watching, and it never appears in
//! normal use.

mod format;
mod report;
mod style;
mod tray;
mod window;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk::gio;
use gtk::prelude::*;
use libadwaita as adw;

use crate::report::Store;
use crate::tray::{Action, Bridge};
use crate::window::Window;

const APP_ID: &str = "io.github.pingod.BatteryHarbor";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let screenshot = screenshot_target(&args);
    // A screenshot run must not attach to an already-running instance: it needs its own
    // window, drawn by this process.
    let flags = if screenshot.is_some() {
        gio::ApplicationFlags::NON_UNIQUE
    } else {
        gio::ApplicationFlags::default()
    };
    let app = adw::Application::new(Some(APP_ID), flags);

    let window: Rc<RefCell<Option<Rc<Window>>>> = Rc::new(RefCell::new(None));
    let quit_guard: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));

    app.connect_activate({
        let window = window.clone();
        let quit_guard = quit_guard.clone();
        let screenshot = screenshot.clone();
        move |app| {
            // A second launch (the tray's "打开窗口", or `batteryharbor-gui` again) just
            // raises the window that exists.
            if let Some(existing) = window.borrow().as_ref() {
                existing.present();
                return;
            }

            crate::style::install();

            let store = match Store::open() {
                Ok(store) => Rc::new(store),
                Err(error) => {
                    eprintln!("batteryharbor: 无法打开状态文件：{error}");
                    app.quit();
                    return;
                }
            };

            let (action_tx, action_rx) = mpsc::channel::<Action>();
            let bridge = if screenshot.is_some() {
                None
            } else {
                Bridge::start(action_tx)
            };

            let built = Window::new(app, store, bridge);
            built.present();
            *window.borrow_mut() = Some(built.clone());

            // Tray clicks arrive on the ksni thread; hand them to the GTK thread.
            let weak = Rc::downgrade(&built);
            let quit_app = app.clone();
            let quit_guard = quit_guard.clone();
            glib::timeout_add_local(Duration::from_millis(200), move || {
                while let Ok(action) = action_rx.try_recv() {
                    match action {
                        Action::Present => {
                            if let Some(window) = weak.upgrade() {
                                window.present();
                            }
                        }
                        Action::Quit => {
                            if !std::mem::replace(&mut *quit_guard.borrow_mut(), true) {
                                if let Some(window) = weak.upgrade() {
                                    window.shutdown();
                                }
                                quit_app.quit();
                            }
                            return glib::ControlFlow::Break;
                        }
                    }
                }
                glib::ControlFlow::Continue
            });

            if let Some(path) = screenshot.clone() {
                schedule_screenshot(built.clone(), app.clone(), path);
            }
        }
    });

    app.connect_shutdown({
        let window = window.clone();
        move |_| {
            if let Some(window) = window.borrow_mut().take() {
                window.shutdown();
            }
        }
    });

    app.run_with_args(&without_screenshot_args(&args))
}

/// GTK parses `argv` itself and rejects anything it does not know, so `--screenshot` and the
/// path after it are removed before the application sees the arguments. Everything else is
/// left alone, including GTK's own flags.
fn without_screenshot_args(args: &[String]) -> Vec<String> {
    let mut kept = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    if let Some(program) = iter.next() {
        kept.push(program.clone());
    }
    while let Some(arg) = iter.next() {
        if arg == "--screenshot" {
            iter.next();
        } else if !arg.starts_with("--screenshot=") {
            kept.push(arg.clone());
        }
    }
    kept
}

/// `--screenshot PATH` (or `--screenshot=PATH`), with no other arguments accepted.
fn screenshot_target(args: &[String]) -> Option<String> {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if let Some(path) = arg.strip_prefix("--screenshot=") {
            return Some(path.to_string());
        }
        if arg == "--screenshot" {
            return iter.next().cloned();
        }
    }
    None
}

/// Waits for the first sampler pass (which includes BlueZ and DDC), then writes the PNG.
fn schedule_screenshot(window: Rc<Window>, app: adw::Application, path: String) {
    glib::timeout_add_local_once(Duration::from_millis(2500), move || {
        match window.save_screenshot(&path) {
            Ok(()) => println!("已保存截图：{path}"),
            Err(error) => {
                eprintln!("batteryharbor: 截图失败：{error}");
                app.quit();
                std::process::exit(1);
            }
        }
        app.quit();
    });
}
