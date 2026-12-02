//! The window's stylesheet.
//!
//! Loaded once per display at application priority, so it can name libadwaita's colours
//! (`@accent_bg_color`, `@window_fg_color`, …) and follow the desktop theme. Everything in
//! `style.css` is presentation only; no behaviour lives here.

const STYLESHEET: &str = include_str!("style.css");

/// Installs the stylesheet on the default display. Called once, after the application exists
/// and before the window is built.
///
/// The provider sits one step above `STYLE_PROVIDER_PRIORITY_USER`, not at the usual
/// `APPLICATION` level. A desktop's own `~/.config/gtk-4.0/gtk.css` is loaded at user
/// priority and commonly ends with a bare `label { color: … }`; because priority is compared
/// before specificity, such a rule repaints every label in the app — including the hero card's
/// ivory text — in the theme's window foreground. One step above it keeps the window's own
/// colours authoritative while still resolving `@window_fg_color` and friends from the theme.
pub fn install() {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(STYLESHEET);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
        );
    }
}
