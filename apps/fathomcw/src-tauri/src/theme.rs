//! The desktop's own colours, so Fathom looks like the rest of the session.
//!
//! On Linux the theme comes from Qt first (KDE Plasma's `kdeglobals`, then the
//! qt6ct / qt5ct colour scheme), then GTK (GNOME's `color-scheme` and accent,
//! the GTK 4 / GTK 3 `settings.ini`, and the GTK theme's own `gtk.css`). The
//! page falls back to the browser's light / dark preference everywhere else
//! (Windows and macOS report that themselves).

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Palette {
    /// Window background.
    pub window: String,
    /// Raised panels and text fields.
    pub panel: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemTheme {
    /// "qt" (KDE / qt6ct / qt5ct), "gtk", or "none".
    pub source: String,
    /// Theme or scheme name, for the Display tab.
    pub name: String,
    pub dark: Option<bool>,
    pub palette: Option<Palette>,
}

pub fn detect() -> SystemTheme {
    if !cfg!(target_os = "linux") {
        return SystemTheme {
            source: "none".into(),
            ..SystemTheme::default()
        };
    }
    let config = config_home();
    if let Some(theme) = qt_theme(&config) {
        return theme;
    }
    if let Some(theme) = gtk_theme(&config) {
        return theme;
    }
    SystemTheme {
        source: "none".into(),
        ..SystemTheme::default()
    }
}

fn config_home() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
}

// --- Qt ---------------------------------------------------------------------

fn qt_theme(config: &Path) -> Option<SystemTheme> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_uppercase();
    let platform = std::env::var("QT_QPA_PLATFORMTHEME")
        .unwrap_or_default()
        .to_ascii_lowercase();
    // qt6ct / qt5ct only apply when Qt is told to use them.
    for (tool, flag) in [("qt6ct", "qt6ct"), ("qt5ct", "qt5ct")] {
        if platform.contains(flag) {
            if let Some(theme) = qtct_theme(&config.join(tool).join(format!("{tool}.conf"))) {
                return Some(theme);
            }
        }
    }
    let kde = config.join("kdeglobals");
    if desktop.contains("KDE") || kde.exists() {
        let text = std::fs::read_to_string(&kde).ok()?;
        return parse_kdeglobals(&text);
    }
    None
}

/// Plasma 5 and 6 write the active colours to `kdeglobals` as `r,g,b`.
pub fn parse_kdeglobals(text: &str) -> Option<SystemTheme> {
    let window = ini_get(text, "Colors:Window", "BackgroundNormal").and_then(kde_rgb)?;
    let text_fg = ini_get(text, "Colors:Window", "ForegroundNormal").and_then(kde_rgb)?;
    let panel = ini_get(text, "Colors:View", "BackgroundNormal")
        .and_then(kde_rgb)
        .unwrap_or(window);
    let accent = ini_get(text, "General", "AccentColor")
        .and_then(kde_rgb)
        .or_else(|| ini_get(text, "Colors:Selection", "BackgroundNormal").and_then(kde_rgb))
        .unwrap_or([61, 174, 233]);
    let muted = ini_get(text, "Colors:Window", "ForegroundInactive")
        .and_then(kde_rgb)
        .unwrap_or_else(|| mix(text_fg, window, 0.45));
    let name = ini_get(text, "General", "ColorScheme").unwrap_or_default();
    Some(build("qt", name, window, panel, text_fg, muted, accent))
}

fn qtct_theme(conf: &Path) -> Option<SystemTheme> {
    let text = std::fs::read_to_string(conf).ok()?;
    let scheme = ini_get(&text, "Appearance", "color_scheme_path")?;
    let use_custom = ini_get(&text, "Appearance", "custom_palette").unwrap_or_default();
    if use_custom != "true" {
        return None;
    }
    let colors = std::fs::read_to_string(&scheme).ok()?;
    let mut theme = parse_qtct_scheme(&colors)?;
    theme.name = Path::new(&scheme)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(theme)
}

/// qt5ct / qt6ct colour schemes: `active_colors=` lists the QPalette roles in
/// order, each `#aarrggbb` or `#rrggbb`.
pub fn parse_qtct_scheme(text: &str) -> Option<SystemTheme> {
    let list = ini_get(text, "ColorScheme", "active_colors")?;
    let colors: Vec<[u8; 3]> = list
        .split(',')
        .filter_map(|item| hex_rgb(item.trim()))
        .collect();
    // WindowText, Button, Light, Midlight, Dark, Mid, Text, BrightText,
    // ButtonText, Base, Window, Shadow, Highlight, ...
    let role = |index: usize| colors.get(index).copied();
    let window = role(10)?;
    let text_fg = role(0)?;
    let panel = role(9).unwrap_or(window);
    let accent = role(12).unwrap_or([61, 174, 233]);
    let muted = role(20).unwrap_or_else(|| mix(text_fg, window, 0.45));
    Some(build(
        "qt",
        String::new(),
        window,
        panel,
        text_fg,
        muted,
        accent,
    ))
}

// --- GTK --------------------------------------------------------------------

fn gtk_theme(config: &Path) -> Option<SystemTheme> {
    let scheme = gsettings("org.gnome.desktop.interface", "color-scheme");
    let accent_name = gsettings("org.gnome.desktop.interface", "accent-color");
    let mut name = gsettings("org.gnome.desktop.interface", "gtk-theme").unwrap_or_default();
    let mut prefer_dark = scheme.as_deref().map(|value| value.contains("dark"));
    for version in ["gtk-4.0", "gtk-3.0"] {
        if let Ok(text) = std::fs::read_to_string(config.join(version).join("settings.ini")) {
            if name.is_empty() {
                name = ini_get(&text, "Settings", "gtk-theme-name").unwrap_or_default();
            }
            if prefer_dark.is_none() {
                prefer_dark = ini_get(&text, "Settings", "gtk-application-prefer-dark-theme")
                    .map(|value| value == "1" || value == "true");
            }
        }
    }
    if name.is_empty() && prefer_dark.is_none() && accent_name.is_none() {
        return None;
    }
    let dark = prefer_dark.unwrap_or(false) || name.to_ascii_lowercase().contains("dark");
    let accent = accent_name.as_deref().and_then(gnome_accent);
    // A theme on disk names its own colours. Adwaita lives inside GTK itself.
    let from_css = theme_css(&name, dark).and_then(|css| parse_gtk_css(&css, &name));
    if let Some(mut theme) = from_css {
        if let (Some(accent), Some(palette)) = (accent, theme.palette.as_mut()) {
            palette.accent = hex(accent);
        }
        return Some(theme);
    }
    Some(adwaita(&name, dark, accent))
}

fn gsettings(schema: &str, key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&out.stdout)
        .trim()
        .trim_matches('\'')
        .to_string();
    (!value.is_empty()).then_some(value)
}

fn theme_css(name: &str, dark: bool) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let roots = [
        home.join(".themes"),
        home.join(".local/share/themes"),
        PathBuf::from("/usr/share/themes"),
        PathBuf::from("/usr/local/share/themes"),
    ];
    let files: &[&str] = if dark {
        &[
            "gtk-4.0/gtk-dark.css",
            "gtk-3.0/gtk-dark.css",
            "gtk-4.0/gtk.css",
            "gtk-3.0/gtk.css",
        ]
    } else {
        &["gtk-4.0/gtk.css", "gtk-3.0/gtk.css"]
    };
    for root in &roots {
        for file in files {
            if let Ok(css) = std::fs::read_to_string(root.join(name).join(file)) {
                if css.contains("@define-color") {
                    return Some(css);
                }
            }
        }
    }
    None
}

/// Most GTK 3 and GTK 4 themes define their palette with `@define-color`.
pub fn parse_gtk_css(css: &str, name: &str) -> Option<SystemTheme> {
    let color = |keys: &[&str]| keys.iter().find_map(|key| define_color(css, key));
    let window = color(&["theme_bg_color", "window_bg_color", "bg_color"])?;
    let text_fg = color(&["theme_fg_color", "window_fg_color", "fg_color"])?;
    let panel = color(&["theme_base_color", "view_bg_color", "base_color"]).unwrap_or(window);
    let accent = color(&[
        "accent_bg_color",
        "theme_selected_bg_color",
        "selected_bg_color",
    ])
    .unwrap_or([53, 132, 228]);
    let muted = color(&["insensitive_fg_color", "theme_unfocused_fg_color"])
        .unwrap_or_else(|| mix(text_fg, window, 0.45));
    Some(build(
        "gtk",
        name.to_string(),
        window,
        panel,
        text_fg,
        muted,
        accent,
    ))
}

fn define_color(css: &str, key: &str) -> Option<[u8; 3]> {
    let needle = format!("@define-color {key} ");
    let start = css.find(&needle)? + needle.len();
    let rest = &css[start..];
    let value = rest[..rest.find(';')?].trim();
    hex_rgb(value).or_else(|| css_rgb(value))
}

/// libadwaita's own colours, with GNOME's accent when one is set.
fn adwaita(name: &str, dark: bool, accent: Option<[u8; 3]>) -> SystemTheme {
    let accent = accent.unwrap_or([53, 132, 228]);
    let (window, panel, text_fg) = if dark {
        ([34, 34, 38], [30, 30, 30], [255, 255, 255])
    } else {
        ([250, 250, 251], [255, 255, 255], [0, 0, 6])
    };
    let muted = mix(text_fg, window, 0.45);
    let label = if name.is_empty() {
        "Adwaita".to_string()
    } else {
        name.to_string()
    };
    build("gtk", label, window, panel, text_fg, muted, accent)
}

/// GNOME 47 and later: `accent-color` is one of nine names.
pub fn gnome_accent(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "blue" => [53, 132, 228],
        "teal" => [33, 144, 164],
        "green" => [58, 148, 74],
        "yellow" => [200, 136, 0],
        "orange" => [237, 91, 0],
        "red" => [230, 45, 66],
        "pink" => [213, 97, 153],
        "purple" => [145, 65, 172],
        "slate" => [111, 131, 150],
        _ => return None,
    })
}

// --- helpers ------------------------------------------------------------------

fn build(
    source: &str,
    name: String,
    window: [u8; 3],
    panel: [u8; 3],
    text: [u8; 3],
    muted: [u8; 3],
    accent: [u8; 3],
) -> SystemTheme {
    let dark = luminance(window) < 0.5;
    // Panels that match the window would vanish; lift them a little.
    let panel = if panel == window {
        mix(text, window, 0.06)
    } else {
        panel
    };
    let muted = readable(muted, text, &[window, panel]);
    SystemTheme {
        source: source.into(),
        name,
        dark: Some(dark),
        palette: Some(Palette {
            window: hex(window),
            panel: hex(panel),
            text: hex(text),
            muted: hex(muted),
            accent: hex(accent),
            line: hex(mix(text, window, 0.18)),
        }),
    }
}

fn ini_get(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            inside = &line[1..line.len() - 1] == section;
            continue;
        }
        if !inside || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

fn kde_rgb(value: String) -> Option<[u8; 3]> {
    let parts: Vec<u8> = value
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    (parts.len() >= 3).then(|| [parts[0], parts[1], parts[2]])
}

fn hex_rgb(value: &str) -> Option<[u8; 3]> {
    let digits = value.strip_prefix('#')?;
    let digits = match digits.len() {
        8 => &digits[2..], // #aarrggbb (Qt)
        6 => digits,
        3 => {
            let expand: String = digits.chars().flat_map(|c| [c, c]).collect();
            return hex_rgb(&format!("#{expand}"));
        }
        _ => return None,
    };
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn css_rgb(value: &str) -> Option<[u8; 3]> {
    let inner = value
        .strip_prefix("rgb(")
        .or_else(|| value.strip_prefix("rgba("))?;
    let inner = inner.trim_end_matches(')');
    let parts: Vec<u8> = inner
        .split(',')
        .take(3)
        .filter_map(|part| {
            part.trim()
                .parse::<f32>()
                .ok()
                .map(|v| v.round().clamp(0.0, 255.0) as u8)
        })
        .collect();
    (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]])
}

fn mix(a: [u8; 3], b: [u8; 3], amount_a: f32) -> [u8; 3] {
    let m =
        |x: u8, y: u8| (f32::from(x) * amount_a + f32::from(y) * (1.0 - amount_a)).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// Desktop themes give the colour of disabled text, which is too faint for
/// labels and hints. Move it towards the text until it reads (4.5 to 1).
fn readable(mut color: [u8; 3], text: [u8; 3], on: &[[u8; 3]]) -> [u8; 3] {
    let from = color;
    for step in 1..=10u8 {
        if on.iter().all(|back| contrast(color, *back) >= 4.5) {
            break;
        }
        color = mix(text, from, f32::from(step) / 10.0);
    }
    color
}

/// The contrast ratio of WCAG 2.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let light = |c: [u8; 3]| {
        let [r, g, b] = c.map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

fn luminance(c: [u8; 3]) -> f32 {
    (0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2])) / 255.0
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breeze_dark_from_kdeglobals() {
        let text = "[General]\nColorScheme=BreezeDark\nAccentColor=61,174,233\n\n\
                    [Colors:View]\nBackgroundNormal=20,22,24\n\n\
                    [Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNormal=252,252,252\nForegroundInactive=161,169,177\n";
        let theme = parse_kdeglobals(text).unwrap();
        assert_eq!(theme.source, "qt");
        assert_eq!(theme.name, "BreezeDark");
        assert_eq!(theme.dark, Some(true));
        let p = theme.palette.unwrap();
        assert_eq!(p.window, "#202326");
        assert_eq!(p.panel, "#141618");
        assert_eq!(p.text, "#fcfcfc");
        assert_eq!(p.muted, "#a1a9b1");
        assert_eq!(p.accent, "#3daee9");
    }

    #[test]
    fn qt6ct_scheme_roles() {
        // WindowText .. PlaceholderText, as qt6ct writes them (#aarrggbb).
        let roles = [
            "#ff000000",
            "#ffefefef",
            "#ffffffff",
            "#ffcacaca",
            "#ff9f9f9f",
            "#ffb8b8b8",
            "#ff111111",
            "#ffffffff",
            "#ff000000",
            "#ffffffff",
            "#ffefefef",
            "#ff767676",
            "#ff308cc6",
            "#ffffffff",
            "#ff0000ff",
            "#ffff00ff",
            "#fff7f7f7",
            "#ff000000",
            "#ffffffdc",
            "#ff000000",
            "#ff808080",
        ];
        let text = format!("[ColorScheme]\nactive_colors={}\n", roles.join(", "));
        let theme = parse_qtct_scheme(&text).unwrap();
        assert_eq!(theme.dark, Some(false));
        let p = theme.palette.unwrap();
        assert_eq!(p.window, "#efefef");
        assert_eq!(p.panel, "#ffffff");
        assert_eq!(p.accent, "#308cc6");
        // The theme's own #808080 is too faint on this window.
        assert_eq!(p.muted, "#666666");
    }

    #[test]
    fn muted_text_can_be_read() {
        for (window, panel, text) in [
            ([250, 250, 251], [255, 255, 255], [0, 0, 6]),
            ([34, 34, 38], [30, 30, 30], [255, 255, 255]),
            ([239, 239, 239], [255, 255, 255], [0, 0, 0]),
        ] {
            let muted = readable(mix(text, window, 0.45), text, &[window, panel]);
            assert!(contrast(muted, window) >= 4.5 && contrast(muted, panel) >= 4.5);
        }
        assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 0.01);
    }

    #[test]
    fn gtk_theme_css_colours() {
        let css = "@define-color theme_bg_color #2b2e37;\n@define-color theme_fg_color #d3dae3;\n\
                   @define-color theme_base_color rgb(56, 60, 74);\n@define-color theme_selected_bg_color #5294e2;\n";
        let theme = parse_gtk_css(css, "Arc-Dark").unwrap();
        assert_eq!(theme.source, "gtk");
        assert_eq!(theme.dark, Some(true));
        let p = theme.palette.unwrap();
        assert_eq!(p.window, "#2b2e37");
        assert_eq!(p.panel, "#383c4a");
        assert_eq!(p.accent, "#5294e2");
        assert!(parse_gtk_css("/* no colours */", "x").is_none());
    }

    #[test]
    fn adwaita_follows_dark_and_accent() {
        let light = adwaita("", false, None);
        assert_eq!(light.name, "Adwaita");
        assert_eq!(light.dark, Some(false));
        let dark = adwaita("Adwaita", true, gnome_accent("purple"));
        assert_eq!(dark.dark, Some(true));
        assert_eq!(dark.palette.unwrap().accent, "#9141ac");
        assert!(gnome_accent("chartreuse").is_none());
    }

    #[test]
    fn colour_parsing() {
        assert_eq!(hex_rgb("#abc"), Some([0xaa, 0xbb, 0xcc]));
        assert_eq!(hex_rgb("#80112233"), Some([0x11, 0x22, 0x33]));
        assert_eq!(hex_rgb("blue"), None);
        assert_eq!(css_rgb("rgba(1, 2, 3, 0.5)"), Some([1, 2, 3]));
    }
}
