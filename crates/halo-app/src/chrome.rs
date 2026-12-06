//! Settings → Appearance → Window: corner shape and window-button style and side.
//!
//! Corners are fixed when the window is created (a rounded window must be
//! transparent), so the saved choice is read from the database file at the
//! start of `main` and applies from the next launch — like the renderer.
//! Everything else changes the title bar live.

use std::sync::OnceLock;

pub const CORNERS_PREF: &str = "ui.window.corners";
pub const STYLE_PREF: &str = "ui.window.buttons";
pub const SIDE_PREF: &str = "ui.window.side";

/// Corner radius of a rounded window (`theme::R_LG`).
pub const RADIUS: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

pub fn current_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corners {
    Square,
    Rounded,
}

impl Corners {
    pub fn from_pref(v: Option<&str>) -> Self {
        match v {
            Some("rounded") => Corners::Rounded,
            _ => Corners::Square,
        }
    }

    pub fn as_pref(self) -> &'static str {
        match self {
            Corners::Square => "square",
            Corners::Rounded => "rounded",
        }
    }
}

/// How the window buttons look. `Auto` follows the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Auto,
    Windows,
    Mac,
    Round,
    /// Rounded squares, filled on hover.
    Soft,
    /// No background; minimise amber, maximise green, close red.
    Colour,
    /// Bare icons; a round highlight appears on hover.
    Minimal,
}

impl ButtonStyle {
    pub const ALL: [ButtonStyle; 7] = [
        ButtonStyle::Auto,
        ButtonStyle::Windows,
        ButtonStyle::Mac,
        ButtonStyle::Round,
        ButtonStyle::Soft,
        ButtonStyle::Colour,
        ButtonStyle::Minimal,
    ];

    pub fn from_pref(v: Option<&str>) -> Self {
        match v {
            Some("windows") => ButtonStyle::Windows,
            Some("mac") => ButtonStyle::Mac,
            Some("round") => ButtonStyle::Round,
            Some("soft") => ButtonStyle::Soft,
            Some("colour") => ButtonStyle::Colour,
            Some("minimal") => ButtonStyle::Minimal,
            _ => ButtonStyle::Auto,
        }
    }

    pub fn as_pref(self) -> &'static str {
        match self {
            ButtonStyle::Auto => "auto",
            ButtonStyle::Windows => "windows",
            ButtonStyle::Mac => "mac",
            ButtonStyle::Round => "round",
            ButtonStyle::Soft => "soft",
            ButtonStyle::Colour => "colour",
            ButtonStyle::Minimal => "minimal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ButtonStyle::Auto => "Automatic",
            ButtonStyle::Windows => "Windows",
            ButtonStyle::Mac => "macOS",
            ButtonStyle::Round => "Round",
            ButtonStyle::Soft => "Soft",
            ButtonStyle::Colour => "Coloured",
            ButtonStyle::Minimal => "Minimal",
        }
    }

    /// Never `Auto`: Windows look on Windows, macOS look on macOS, round on Linux.
    pub fn resolve(self, os: Os) -> ButtonStyle {
        match (self, os) {
            (ButtonStyle::Auto, Os::Windows) => ButtonStyle::Windows,
            (ButtonStyle::Auto, Os::Mac) => ButtonStyle::Mac,
            (ButtonStyle::Auto, Os::Linux) => ButtonStyle::Round,
            (s, _) => s,
        }
    }
}

/// Which side of the title bar the window buttons sit on. `Auto`: right,
/// except on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Auto,
    Left,
    Right,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Auto, Side::Left, Side::Right];

    pub fn from_pref(v: Option<&str>) -> Self {
        match v {
            Some("left") => Side::Left,
            Some("right") => Side::Right,
            _ => Side::Auto,
        }
    }

    pub fn as_pref(self) -> &'static str {
        match self {
            Side::Auto => "auto",
            Side::Left => "left",
            Side::Right => "right",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Side::Auto => "Automatic",
            Side::Left => "Left",
            Side::Right => "Right",
        }
    }

    pub fn is_left(self, os: Os) -> bool {
        match self {
            Side::Left => true,
            Side::Right => false,
            Side::Auto => os == Os::Mac,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chrome {
    pub corners: Corners,
    pub style: ButtonStyle,
    pub side: Side,
}

impl Chrome {
    /// Build from a preference lookup (missing = default).
    pub fn from_prefs(get: impl Fn(&str) -> Option<String>) -> Self {
        Chrome {
            corners: Corners::from_pref(get(CORNERS_PREF).as_deref()),
            style: ButtonStyle::from_pref(get(STYLE_PREF).as_deref()),
            side: Side::from_pref(get(SIDE_PREF).as_deref()),
        }
    }

    pub fn buttons_left(&self) -> bool {
        self.side.is_left(current_os())
    }

    pub fn resolved_style(&self) -> ButtonStyle {
        self.style.resolve(current_os())
    }
}

/// Close first (outermost) when the buttons are on the left or in the macOS
/// style; otherwise close last (outermost on the right).
pub fn close_first(style: ButtonStyle, left: bool) -> bool {
    style == ButtonStyle::Mac || left
}

static AT_LAUNCH: OnceLock<Corners> = OnceLock::new();

/// Read the saved corner choice (call at the start of `main`).
pub fn apply_saved() {
    let c = Corners::from_pref(halo_backend::commands::ui::read_pref_early(CORNERS_PREF).as_deref());
    let _ = AT_LAUNCH.set(c);
}

/// The corner shape this run started with.
pub fn corners_at_launch() -> Corners {
    AT_LAUNCH.get().copied().unwrap_or(Corners::Square)
}

/// Does this run paint its own rounded corners (and so need a transparent
/// window)? Windows rounds through DWM instead (`platform::set_corner_rounding`).
pub fn paints_corners() -> bool {
    corners_at_launch() == Corners::Rounded && current_os() != Os::Windows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_style_follows_the_os() {
        assert_eq!(ButtonStyle::Auto.resolve(Os::Windows), ButtonStyle::Windows);
        assert_eq!(ButtonStyle::Auto.resolve(Os::Mac), ButtonStyle::Mac);
        assert_eq!(ButtonStyle::Auto.resolve(Os::Linux), ButtonStyle::Round);
        assert_eq!(ButtonStyle::Mac.resolve(Os::Windows), ButtonStyle::Mac);
    }

    #[test]
    fn auto_side_is_right_except_on_mac() {
        assert!(!Side::Auto.is_left(Os::Windows));
        assert!(!Side::Auto.is_left(Os::Linux));
        assert!(Side::Auto.is_left(Os::Mac));
        assert!(Side::Left.is_left(Os::Windows));
        assert!(!Side::Right.is_left(Os::Mac));
    }

    #[test]
    fn prefs_round_trip_and_default() {
        for s in ButtonStyle::ALL {
            assert_eq!(ButtonStyle::from_pref(Some(s.as_pref())), s);
        }
        for s in Side::ALL {
            assert_eq!(Side::from_pref(Some(s.as_pref())), s);
        }
        for c in [Corners::Square, Corners::Rounded] {
            assert_eq!(Corners::from_pref(Some(c.as_pref())), c);
        }
        let d = Chrome::from_prefs(|_| None);
        assert_eq!(d.corners, Corners::Square);
        assert_eq!(d.style, ButtonStyle::Auto);
        assert_eq!(d.side, Side::Auto);
    }

    #[test]
    fn close_is_outermost() {
        assert!(!close_first(ButtonStyle::Windows, false)); // … min max close |
        assert!(close_first(ButtonStyle::Windows, true)); // | close min max …
        assert!(close_first(ButtonStyle::Mac, false));
        assert!(close_first(ButtonStyle::Round, true));
    }
}
