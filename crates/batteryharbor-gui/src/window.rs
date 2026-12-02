//! The main window: one row per device, built once and updated in place.
//!
//! Rebuilding the whole tree on every pass would drop focus, reset scroll position and make
//! a 1 Hz refresh visibly flicker. So the window keeps one row widget per device and only
//! changes labels and values. Rows are keyed by identity, which survives a receiver being
//! re-plugged into another port. A row whose shape changes (a monitor whose DDC bus appears)
//! is rebuilt rather than patched.
//!
//! The overview leads with a hero card: the lowest reading as a drawn gauge, the device that
//! reports it, and how many devices are reporting. Below it, each subsystem gets a section of
//! card rows. The hierarchy is deliberate — the one number worth glancing at is the biggest
//! thing on screen, and nothing else competes with it.
//!
//! The settings page writes the same state file the daemon reads, so toggling reminders here
//! takes effect in `batteryharbord` on its next pass — the two never hold separate copies.
//!
//! The window owns the sampler and the tray bridge, and drives both from one
//! `glib::timeout_add_seconds_local(1, …)` tick: the sampler thread gathers, the GTK thread
//! renders. No hardware call ever runs on the GTK thread except a DDC write the user asked
//! for by moving a slider.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use batteryharbor_core::ddc;
use batteryharbor_display::I2cChannel;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::format;
use crate::report::{Sampler, Settings, Snapshot, Store};
use crate::tray::Bridge;

/// Everything the window owns. Held in an `Rc` so the refresh tick can keep it alive.
pub struct Window {
    window: adw::ApplicationWindow,
    sampler: Rc<Sampler>,
    tray: RefCell<Option<Bridge>>,
    hero: HeroCard,
    wireless: Section<DeviceRow>,
    bluetooth: Section<DeviceRow>,
    displays: Section<DisplayRow>,
    access_banner: adw::Banner,
    notifications_switch: adw::SwitchRow,
    threshold_row: adw::SpinRow,
    toast_overlay: adw::ToastOverlay,
    /// Set while the settings widgets are being updated from the store, so their change
    /// signals do not write the value straight back.
    updating_settings: Rc<Cell<bool>>,
}

impl Window {
    pub fn new(app: &adw::Application, store: Rc<Store>, tray: Option<Bridge>) -> Rc<Self> {
        let window = adw::ApplicationWindow::new(app);
        window.set_title(Some("BatteryHarbor"));
        window.set_default_size(560, 760);
        // Closing the window hides it while a tray icon remains; without a tray host there is
        // nothing left to click, so closing quits.
        window.set_hide_on_close(tray.is_some());

        let header = adw::HeaderBar::new();
        let stack = adw::ViewStack::new();
        let switcher = adw::ViewSwitcher::new();
        switcher.set_policy(adw::ViewSwitcherPolicy::Wide);
        switcher.set_stack(Some(&stack));
        header.set_title_widget(Some(&switcher));

        let hero = HeroCard::new();

        // Created first so the banner's button can confirm through it.
        let toast_overlay = adw::ToastOverlay::new();

        let access_banner = adw::Banner::new("当前用户无权打开接收器");
        access_banner.set_revealed(false);
        access_banner.set_button_label(Some("复制修复命令"));
        {
            let overlay = toast_overlay.clone();
            access_banner.connect_button_clicked(move |_| {
                if let Some(display) = gtk::gdk::Display::default() {
                    display
                        .clipboard()
                        .set_text("sudo batteryharbor setup udev");
                    overlay.add_toast(toast("已复制：sudo batteryharbor setup udev"));
                }
            });
        }

        let wireless = Section::new(
            "2.4 GHz 接收器",
            "没有发现接收器。插好 2.4 GHz 接收器后会自动出现。",
        );
        let bluetooth = Section::new("蓝牙", "没有已知的蓝牙设备。先在系统设置里配对。");
        let displays = Section::new("外接显示器", "没有发现外接显示器。");

        let overview = gtk::Box::new(gtk::Orientation::Vertical, 22);
        overview.set_margin_top(18);
        overview.set_margin_bottom(28);
        overview.set_margin_start(18);
        overview.set_margin_end(18);
        overview.append(&hero.card);
        overview.append(&access_banner);
        overview.append(wireless.widget());
        overview.append(bluetooth.widget());
        overview.append(displays.widget());

        // Keeps the column readable when the compositor hands the window more width than it
        // needs, and centres it instead of stretching the cards across the screen.
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(640);
        clamp.set_tightening_threshold(560);
        clamp.set_child(Some(&overview));

        let overview_page = gtk::ScrolledWindow::new();
        overview_page.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        overview_page.set_child(Some(&clamp));
        overview_page.set_vexpand(true);

        let (settings_page, notifications_switch, threshold_row) = settings_page(store.as_ref());

        stack.add_titled_with_icon(
            &overview_page,
            Some("overview"),
            "设备",
            "computer-symbolic",
        );
        stack.add_titled_with_icon(
            &settings_page,
            Some("settings"),
            "设置",
            "preferences-system-symbolic",
        );

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));

        toast_overlay.set_child(Some(&toolbar));
        window.set_content(Some(&toast_overlay));

        let updating_settings = Rc::new(Cell::new(false));
        connect_settings(
            &store,
            &updating_settings,
            &notifications_switch,
            &threshold_row,
        );

        let this = Rc::new(Self {
            window,
            sampler: Rc::new(Sampler::start(&store)),
            tray: RefCell::new(tray),
            hero,
            wireless,
            bluetooth,
            displays,
            access_banner,
            notifications_switch,
            threshold_row,
            toast_overlay,
            updating_settings,
        });
        this.refresh();

        // One tick drives everything the GTK thread owns. The sampler may publish faster or
        // slower than this; the window only ever reads the latest snapshot.
        let weak = Rc::downgrade(&this);
        glib::timeout_add_seconds_local(1, move || match weak.upgrade() {
            Some(window) => {
                window.refresh();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });

        this
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// Stops the sampler and closes the tray. Called once when the application exits.
    pub fn shutdown(&self) {
        self.sampler.stop();
        if let Some(tray) = self.tray.borrow_mut().take() {
            tray.shutdown();
        }
    }

    /// One pass over the sampler's latest snapshot. Cheap: no widget is rebuilt unless a row's
    /// shape changed.
    pub fn refresh(&self) {
        let snapshot = self.sampler.snapshot();
        self.refresh_hero(&snapshot);
        self.refresh_wireless(&snapshot);
        self.refresh_bluetooth(&snapshot);
        self.refresh_displays(&snapshot);
        self.refresh_settings(snapshot.settings);
        self.access_banner
            .set_revealed(crate::report::permission_denied(&snapshot));
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.update(&snapshot);
        }
    }

    fn refresh_hero(&self, snapshot: &Snapshot) {
        let batteries = snapshot.batteries();
        match batteries.first() {
            None => {
                // The banner below carries the permission fix; the hero says only that there
                // is nothing to report yet.
                self.hero.gauge.set(None);
                self.hero.value.set_label("—");
                self.hero.device.set_label("尚无读数");
                self.hero.state.set_label("插好设备后自动读取");
                self.hero.count.set_visible(false);
            }
            Some(lowest) => {
                self.hero.gauge.set(Some(lowest.percent));
                self.hero
                    .value
                    .set_label(&format::percent(Some(lowest.percent), lowest.approximate));
                self.hero.device.set_label(&lowest.name);
                self.hero.state.set_label(if lowest.charging {
                    "充电中"
                } else {
                    "使用中"
                });
                self.hero
                    .count
                    .set_label(&format!("{} 台设备", batteries.len()));
                self.hero.count.set_visible(true);
            }
        }
    }

    fn refresh_wireless(&self, snapshot: &Snapshot) {
        let keys: Vec<&str> = snapshot
            .wireless
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        self.wireless.retain(&keys);
        for row in &snapshot.wireless {
            let sample = row.sample.as_ref();
            let percent = sample.and_then(|sample| sample.percent);
            let approximate = sample.is_some_and(|sample| sample.approximate);
            let charging = sample.is_some_and(|sample| sample.charging == Some(true));
            let state = format::with_charging(format::wireless_state(row), charging);
            let detail = if row.status.is_empty() {
                row.category.clone()
            } else {
                format!("{} · {}", row.category, row.status)
            };
            self.wireless
                .upsert(&row.id, "device", DeviceRow::new, |widgets| {
                    widgets.name.set_label(&row.name);
                    widgets.meta.set_label(&detail);
                    widgets
                        .value
                        .set_label(&format::percent(percent, approximate));
                    widgets.state.set_label(&state);
                    widgets
                        .icon
                        .set_icon_name(Some(format::category_icon(&row.category)));
                    widgets.set_level(percent);
                });
        }
        self.wireless
            .set_empty(if crate::report::permission_denied(snapshot) {
                "接收器存在，但当前用户无权打开；运行 `sudo batteryharbor setup udev` 后重新插拔。"
            } else {
                "没有发现接收器。插好 2.4 GHz 接收器后会自动出现。"
            });
        self.wireless.finish();
    }

    fn refresh_bluetooth(&self, snapshot: &Snapshot) {
        let keys: Vec<&str> = snapshot
            .bluetooth
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        self.bluetooth.retain(&keys);
        for row in &snapshot.bluetooth {
            let sample = row.sample.as_ref();
            let percent = sample.and_then(|sample| sample.percent);
            let approximate = sample.is_some_and(|sample| sample.approximate);
            let charging = sample.is_some_and(|sample| sample.charging == Some(true));
            let state = format::with_charging(format::bluetooth_state(row), charging);
            self.bluetooth
                .upsert(&row.id, "device", DeviceRow::new, |widgets| {
                    widgets.name.set_label(&row.name);
                    widgets.meta.set_label(&row.category);
                    widgets
                        .value
                        .set_label(&format::percent(percent, approximate));
                    widgets.state.set_label(&state);
                    widgets
                        .icon
                        .set_icon_name(Some(format::category_icon(&row.category)));
                    widgets.set_level(percent);
                });
        }
        self.bluetooth.set_empty(
            match (&snapshot.bluetooth_error, &snapshot.bluetooth_state) {
                (Some(_), _) => "BlueZ 不可用。确认 bluetooth 服务已启动。",
                (None, Some(state)) => state
                    .explanation()
                    .unwrap_or("没有已知的蓝牙设备。先在系统设置里配对。"),
                _ => "没有已知的蓝牙设备。先在系统设置里配对。",
            },
        );
        self.bluetooth.finish();
    }

    fn refresh_displays(&self, snapshot: &Snapshot) {
        let keys: Vec<&str> = snapshot
            .displays
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        self.displays.retain(&keys);
        for row in &snapshot.displays {
            let controls = format::display_controls(row);
            let bus = row.bus.clone();
            let shape = format!(
                "{}|{}|{}",
                bus.as_deref().unwrap_or("-"),
                row.brightness.is_some(),
                row.volume.is_some()
            );
            let subtitle = if row.status.is_empty() {
                format!("{} · {controls}", row.connector)
            } else {
                format!("{} · {} · {controls}", row.connector, row.status)
            };
            let brightness = row.brightness.map(|reply| reply.percent());
            let volume = row.volume.map(|reply| reply.percent());
            let overlay = self.toast_overlay.clone();
            let name = row.name.clone();
            let bus = bus.clone();
            let has_brightness = brightness.is_some();
            let has_volume = volume.is_some();
            self.displays.upsert(
                &row.id,
                &shape,
                move || DisplayRow::new(&name, bus.as_deref(), overlay, has_brightness, has_volume),
                |widgets| {
                    widgets.row.set_subtitle(&subtitle);
                    if let Some(slider) = &widgets.brightness {
                        slider.show(brightness);
                    }
                    if let Some(slider) = &widgets.volume {
                        slider.show(volume);
                    }
                },
            );
        }
        self.displays.finish();
    }

    fn refresh_settings(&self, settings: Option<Settings>) {
        let Some(settings) = settings else {
            return;
        };
        if self.notifications_switch.is_active() != settings.notifications {
            self.updating_settings.set(true);
            self.notifications_switch.set_active(settings.notifications);
            self.updating_settings.set(false);
        }
        if (self.threshold_row.value().round() as u8) != settings.threshold {
            self.updating_settings.set(true);
            self.threshold_row.set_value(f64::from(settings.threshold));
            self.updating_settings.set(false);
        }
    }

    /// Renders the window to a PNG. Used by `--screenshot`, which exists so the layout can be
    /// checked in CI and in a headless review, not as a feature.
    pub fn save_screenshot(&self, path: &str) -> Result<(), String> {
        let widget = self.window.upcast_ref::<gtk::Widget>();
        let width = widget.width();
        let height = widget.height();
        if width <= 0 || height <= 0 {
            return Err("窗口尚未显示".to_string());
        }
        let paintable = gtk::WidgetPaintable::new(Some(widget));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
        let node = snapshot.to_node().ok_or("无法生成渲染节点")?;
        // A Cairo renderer needs no surface, so this works for a window on any display server
        // and needs no GTK 4.14-only entry point.
        let renderer = gtk::gsk::CairoRenderer::new();
        renderer.realize(None).map_err(|error| error.to_string())?;
        let texture = renderer.render_texture(&node, None);
        // GSK asserts if a realized renderer is disposed, and dropping it would do exactly that.
        renderer.unrealize();
        texture.save_to_png(path).map_err(|error| error.to_string())
    }
}

fn toast(message: &str) -> adw::Toast {
    let toast = adw::Toast::new(message);
    toast.set_timeout(4);
    toast
}

/// The card at the top: a gauge with the lowest reading, the device that reported it and the
/// number of devices in the snapshot.
struct HeroCard {
    card: gtk::Box,
    gauge: Gauge,
    value: gtk::Label,
    device: gtk::Label,
    state: gtk::Label,
    count: gtk::Label,
}

impl HeroCard {
    fn new() -> Self {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 14);
        card.add_css_class("bh-hero");

        let caption = gtk::Label::new(Some("最低电量"));
        caption.add_css_class("bh-hero-caption");
        caption.set_xalign(0.0);
        caption.set_hexpand(true);

        let count = gtk::Label::new(None);
        count.add_css_class("bh-hero-count");
        count.set_valign(gtk::Align::Center);
        count.set_visible(false);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.append(&caption);
        top.append(&count);

        // The gauge is drawn, the readout is a label on top of it: Cairo would need a font
        // layout pass to draw text, and GTK already has one.
        let gauge = Gauge::new(92);
        let value = gtk::Label::new(None);
        value.add_css_class("bh-hero-value");
        value.set_halign(gtk::Align::Center);
        value.set_valign(gtk::Align::Center);

        let gauge_stack = gtk::Overlay::new();
        gauge_stack.set_child(Some(&gauge.area));
        gauge_stack.add_overlay(&value);
        gauge_stack.set_halign(gtk::Align::Start);
        gauge_stack.set_valign(gtk::Align::Center);

        let device = gtk::Label::new(None);
        device.add_css_class("bh-hero-device");
        device.set_xalign(0.0);
        device.set_hexpand(true);
        device.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let state = gtk::Label::new(None);
        state.add_css_class("bh-hero-state");
        state.set_xalign(0.0);

        let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        text.append(&device);
        text.append(&state);

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        body.append(&gauge_stack);
        body.append(&text);

        card.append(&top);
        card.append(&body);

        Self {
            card,
            gauge,
            value,
            device,
            state,
            count,
        }
    }
}

/// A 270° ring, drawn with Cairo. The ring's length is the level and its colour is the level's
/// severity; when there is no reading the ring is drawn as an empty track.
struct Gauge {
    area: gtk::DrawingArea,
    percent: Rc<Cell<Option<u8>>>,
}

impl Gauge {
    fn new(size: i32) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(size, size);
        area.set_halign(gtk::Align::Start);
        area.set_valign(gtk::Align::Center);

        let percent = Rc::new(Cell::new(None));
        {
            let percent = percent.clone();
            area.set_draw_func(move |area, context, width, height| {
                draw_gauge(area, context, width, height, percent.get());
            });
        }

        Self { area, percent }
    }

    fn set(&self, percent: Option<u8>) {
        if self.percent.replace(percent) != percent {
            self.area.queue_draw();
        }
    }
}

/// Draws the gauge in the hero card's own palette, which is fixed regardless of the desktop
/// theme, so the arc can use brand colours rather than the widget's foreground.
fn draw_gauge(
    _area: &gtk::DrawingArea,
    context: &gtk::cairo::Context,
    width: i32,
    height: i32,
    percent: Option<u8>,
) {
    let size = f64::from(width.min(height));
    let line = 7.0;
    let radius = (size - line) / 2.0 - 2.0;
    if radius <= 0.0 {
        return;
    }
    let center_x = f64::from(width) / 2.0;
    let center_y = f64::from(height) / 2.0;
    let start = std::f64::consts::PI * 0.75;
    let sweep = std::f64::consts::PI * 1.5;

    context.set_line_width(line);
    context.set_line_cap(gtk::cairo::LineCap::Round);

    // Ivory track at 16 %: the hero card's background is always deep blue.
    context.set_source_rgba(0.949, 0.909, 0.835, 0.16);
    context.arc(center_x, center_y, radius, start, start + sweep);
    let _ = context.stroke();

    let Some(percent) = percent else {
        return;
    };
    let fraction = f64::from(percent.min(100)) / 100.0;
    if fraction <= 0.0 {
        return;
    }
    let (red, green, blue) = match percent {
        0..=19 => (1.0, 0.478, 0.349),    // coral
        20..=49 => (0.949, 0.627, 0.239), // beacon amber
        _ => (0.122, 0.714, 0.651),       // sea teal
    };
    context.set_source_rgb(red, green, blue);
    context.arc(center_x, center_y, radius, start, start + sweep * fraction);
    let _ = context.stroke();
}

/// One device's widgets, kept so a pass can update them without rebuilding the row.
struct DeviceRow {
    row: gtk::ListBoxRow,
    icon: gtk::Image,
    name: gtk::Label,
    meta: gtk::Label,
    value: gtk::Label,
    state: gtk::Label,
    bar: gtk::ProgressBar,
}

impl DeviceRow {
    fn new() -> Self {
        // A plain `ListBoxRow`, not an `ActionRow`: the row needs a bar between two lines of
        // text, which an `ActionRow`'s two-label layout cannot hold.
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_selectable(false);

        let outer = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        outer.set_margin_top(12);
        outer.set_margin_bottom(12);
        outer.set_margin_start(14);
        outer.set_margin_end(14);

        let icon = gtk::Image::from_icon_name(format::category_icon(""));
        icon.set_pixel_size(20);
        let frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        frame.add_css_class("bh-icon-frame");
        frame.set_halign(gtk::Align::Start);
        frame.set_valign(gtk::Align::Center);
        frame.append(&icon);

        let name = gtk::Label::new(None);
        name.add_css_class("bh-device-name");
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let value = gtk::Label::new(None);
        value.add_css_class("bh-device-value");
        value.set_valign(gtk::Align::Center);

        let bar = gtk::ProgressBar::new();
        bar.add_css_class("bh-device-bar");
        bar.set_show_text(false);
        bar.set_fraction(0.0);

        let meta = gtk::Label::new(None);
        meta.add_css_class("bh-device-meta");
        meta.set_xalign(0.0);
        meta.set_hexpand(true);
        meta.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let state = gtk::Label::new(None);
        state.add_css_class("bh-device-state");
        state.set_xalign(1.0);

        let first = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        first.append(&name);
        first.append(&value);

        let second = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        second.append(&meta);
        second.append(&state);

        let text = gtk::Box::new(gtk::Orientation::Vertical, 5);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        text.append(&first);
        text.append(&bar);
        text.append(&second);

        outer.append(&frame);
        outer.append(&text);
        row.set_child(Some(&outer));

        Self {
            row,
            icon,
            name,
            meta,
            value,
            state,
            bar,
        }
    }

    /// Fills the bar and colours it by level. An unknown level shows an empty track, never a
    /// bar at zero.
    fn set_level(&self, percent: Option<u8>) {
        for class in ["bh-ok", "bh-low", "bh-critical", "bh-unknown"] {
            self.bar.remove_css_class(class);
        }
        match percent {
            Some(percent) => {
                self.bar.set_fraction(f64::from(percent.min(100)) / 100.0);
                self.bar.add_css_class(match percent {
                    0..=19 => "bh-critical",
                    20..=49 => "bh-low",
                    _ => "bh-ok",
                });
            }
            None => {
                self.bar.set_fraction(0.0);
                self.bar.add_css_class("bh-unknown");
            }
        }
    }
}

/// One monitor's widgets: the expander plus the controls it could offer.
struct DisplayRow {
    row: adw::ExpanderRow,
    brightness: Option<Slider>,
    volume: Option<Slider>,
}

impl DisplayRow {
    fn new(
        name: &str,
        bus: Option<&str>,
        overlay: adw::ToastOverlay,
        has_brightness: bool,
        has_volume: bool,
    ) -> Self {
        let row = adw::ExpanderRow::new();
        row.set_title(name);

        let icon = gtk::Image::from_icon_name("tv-symbolic");
        icon.set_pixel_size(20);
        let frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        frame.add_css_class("bh-icon-frame");
        frame.set_halign(gtk::Align::Start);
        frame.set_valign(gtk::Align::Center);
        frame.append(&icon);
        row.add_prefix(&frame);

        let control = |label: &'static str, code: u8| -> Option<Slider> {
            let bus = bus?;
            let overlay = overlay.clone();
            let bus = bus.to_string();
            let slider = Slider::new(move |percent| {
                let message = write_control(&bus, code, percent, label);
                overlay.add_toast(toast(&message));
            });
            let action = adw::ActionRow::new();
            action.set_title(label);
            action.set_subtitle("移动滑块后写入，并等待显示器回读确认");
            action.add_suffix(&slider.scale);
            action.set_activatable_widget(Some(&slider.scale));
            row.add_row(&action);
            Some(slider)
        };

        let brightness = if has_brightness {
            control("亮度", ddc::BRIGHTNESS)
        } else {
            None
        };
        let volume = if has_volume {
            control("音量", ddc::VOLUME)
        } else {
            None
        };

        Self {
            row,
            brightness,
            volume,
        }
    }
}

/// A DDC control with a short debounce: dragging a slider sends one write, not fifty.
struct Slider {
    scale: gtk::Scale,
    armed: Rc<Cell<bool>>,
    pending: Rc<Cell<Option<u8>>>,
    updating: Rc<Cell<bool>>,
}

impl Slider {
    fn new(write: impl Fn(u8) + 'static) -> Self {
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
        scale.set_draw_value(true);
        scale.set_value_pos(gtk::PositionType::Right);
        scale.set_digits(0);
        scale.set_hexpand(true);
        scale.set_size_request(180, -1);

        let armed = Rc::new(Cell::new(false));
        let pending = Rc::new(Cell::new(None));
        let updating = Rc::new(Cell::new(false));
        let write: Rc<dyn Fn(u8)> = Rc::new(write);

        {
            let armed = armed.clone();
            let pending = pending.clone();
            let updating = updating.clone();
            let write = write.clone();
            scale.connect_value_changed(move |scale| {
                if updating.get() {
                    return;
                }
                let percent = scale.value().round().clamp(0.0, 100.0) as u8;
                pending.set(Some(percent));
                if armed.replace(true) {
                    return;
                }
                let armed = armed.clone();
                let pending = pending.clone();
                let write = write.clone();
                glib::timeout_add_local_once(Duration::from_millis(400), move || {
                    armed.set(false);
                    if let Some(percent) = pending.take() {
                        write(percent);
                    }
                });
            });
        }

        Self {
            scale,
            armed,
            pending,
            updating,
        }
    }

    /// Shows the value the monitor reported. Skipped while a write is pending, so a refresh
    /// cannot snap the slider back under the user's finger.
    fn show(&self, percent: Option<f64>) {
        let Some(percent) = percent else {
            self.scale.set_sensitive(false);
            return;
        };
        self.scale.set_sensitive(true);
        if self.armed.get() || self.pending.get().is_some() {
            return;
        }
        if (self.scale.value() - percent).abs() < 0.5 {
            return;
        }
        self.updating.set(true);
        self.scale.set_value(percent);
        self.updating.set(false);
    }
}

/// Writes one VCP code and reports what the monitor said, not what was asked.
fn write_control(bus: &str, code: u8, percent: u8, label: &str) -> String {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut channel = I2cChannel::open(bus).map_err(|error| error.to_string())?;
        let before = channel
            .read_reply(code)
            .ok_or_else(|| "未能读取当前值".to_string())?;
        let target = before.raw_for(f64::from(percent));
        Ok::<bool, String>(channel.write(code, target, before))
    }));
    match result {
        Ok(Ok(true)) => format!("{label}已设为 {percent}%"),
        Ok(Ok(false)) => format!("{label}写入 {percent}%，显示器未确认"),
        Ok(Err(error)) => format!("{label}设置失败：{error}"),
        Err(_) => format!("{label}设置失败"),
    }
}

/// One page section: a header with a live count, a card list of rows, and the explanation
/// shown in its place when there is nothing to list.
struct Section<R> {
    root: gtk::Box,
    count: gtk::Label,
    list: gtk::ListBox,
    empty_box: gtk::Box,
    empty_label: gtk::Label,
    empty: RefCell<String>,
    rows: RefCell<BTreeMap<String, StoredRow<R>>>,
}

struct StoredRow<R> {
    shape: String,
    widget: gtk::Widget,
    state: R,
}

impl<R> Section<R> {
    fn new(title: &str, empty: &str) -> Self {
        let title_label = gtk::Label::new(Some(title));
        title_label.add_css_class("bh-section-title");
        title_label.set_xalign(0.0);
        title_label.set_hexpand(true);

        let count = gtk::Label::new(None);
        count.add_css_class("bh-section-count");
        count.set_valign(gtk::Align::Center);
        count.set_visible(false);

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.set_margin_start(6);
        header.set_margin_end(6);
        header.append(&title_label);
        header.append(&count);

        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_visible(false);

        let empty_label = gtk::Label::new(Some(empty));
        empty_label.add_css_class("bh-empty-text");
        empty_label.set_wrap(true);
        empty_label.set_xalign(0.0);
        empty_label.set_justify(gtk::Justification::Left);

        let empty_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        empty_box.add_css_class("bh-empty");
        empty_box.append(&empty_label);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.append(&header);
        root.append(&list);
        root.append(&empty_box);

        Self {
            root,
            count,
            list,
            empty_box,
            empty_label,
            empty: RefCell::new(empty.to_string()),
            rows: RefCell::new(BTreeMap::new()),
        }
    }

    fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Updates one row. When `shape` differs from what was built, the row is recreated, which
    /// is how a monitor that gains a DDC bus gains its sliders.
    fn upsert(&self, key: &str, shape: &str, create: impl FnOnce() -> R, fill: impl FnOnce(&mut R))
    where
        R: RowWidget,
    {
        let mut rows = self.rows.borrow_mut();
        let rebuild = match rows.get(key) {
            Some(stored) => stored.shape != shape,
            None => true,
        };
        if rebuild {
            if let Some(stored) = rows.remove(key) {
                self.list.remove(&stored.widget);
            }
            let state = create();
            let widget = state.row_widget();
            self.list.append(&widget);
            rows.insert(
                key.to_string(),
                StoredRow {
                    shape: shape.to_string(),
                    widget,
                    state,
                },
            );
        }
        if let Some(stored) = rows.get_mut(key) {
            fill(&mut stored.state);
        }
    }

    /// Removes rows that are no longer present, so an unplugged device leaves the list.
    fn retain(&self, keys: &[&str]) {
        let mut rows = self.rows.borrow_mut();
        let stale: Vec<String> = rows
            .keys()
            .filter(|key| !keys.contains(&key.as_str()))
            .cloned()
            .collect();
        for key in stale {
            if let Some(stored) = rows.remove(&key) {
                self.list.remove(&stored.widget);
            }
        }
    }

    fn set_empty(&self, text: &str) {
        *self.empty.borrow_mut() = text.to_string();
    }

    fn finish(&self) {
        let rows = self.rows.borrow();
        let empty = rows.is_empty();
        self.empty_label.set_label(self.empty.borrow().as_str());
        self.empty_box.set_visible(empty);
        self.list.set_visible(!empty);
        self.count.set_visible(!empty);
        self.count.set_label(&rows.len().to_string());
    }
}

/// The row widget a section can add and remove.
trait RowWidget {
    fn row_widget(&self) -> gtk::Widget;
}

impl RowWidget for DeviceRow {
    fn row_widget(&self) -> gtk::Widget {
        self.row.clone().upcast()
    }
}

impl RowWidget for DisplayRow {
    fn row_widget(&self) -> gtk::Widget {
        self.row.clone().upcast()
    }
}

/// The settings page, with the two values the daemon also reads.
fn settings_page(store: &Store) -> (gtk::Widget, adw::SwitchRow, adw::SpinRow) {
    let page = adw::PreferencesPage::new();

    let reminders = adw::PreferencesGroup::new();
    reminders.set_title("低电量提醒");
    reminders.set_description(Some(
        "提醒由 batteryharbord 送达；这里只保存设置，不发送通知。",
    ));

    let settings = store.settings();
    let notifications = adw::SwitchRow::new();
    notifications.set_title("低电量时提醒");
    notifications.set_subtitle("电量低于阈值时发一条桌面通知");
    notifications.set_active(settings.notifications);

    let threshold = adw::SpinRow::with_range(1.0, 100.0, 1.0);
    threshold.set_title("提醒阈值");
    threshold.set_subtitle("电量低于这个百分比时提醒");
    threshold.set_value(f64::from(settings.threshold));

    reminders.add(&notifications);
    reminders.add(&threshold);

    let about = adw::PreferencesGroup::new();
    about.set_title("关于");
    let version = adw::ActionRow::new();
    version.set_title("BatteryHarbor");
    version.set_subtitle(&format!("版本 {}", env!("CARGO_PKG_VERSION")));
    let license = adw::ActionRow::new();
    license.set_title("许可");
    license.set_subtitle("MIT · 协议研究来自 caigg188/batteryharbor");
    about.add(&version);
    about.add(&license);

    page.add(&reminders);
    page.add(&about);
    (page.upcast(), notifications, threshold)
}

fn connect_settings(
    store: &Rc<Store>,
    flag: &Rc<Cell<bool>>,
    notifications: &adw::SwitchRow,
    threshold: &adw::SpinRow,
) {
    {
        let store = store.clone();
        let flag = flag.clone();
        notifications.connect_active_notify(move |row| {
            if flag.get() {
                return;
            }
            store.set_notifications(row.is_active());
        });
    }
    let store = store.clone();
    let flag = flag.clone();
    threshold.connect_value_notify(move |row| {
        if flag.get() {
            return;
        }
        let value = row.value().round().clamp(1.0, 100.0) as u8;
        store.set_threshold(value);
    });
}
