//! Colour palettes.
//!
//! A palette is sixteen ANSI colours plus foreground, background and cursor,
//! in two schemes: one for a dark background and one for a light one. See
//! `docs/spec/colour-palettes.md`.

use gtk::gdk::RGBA;

/// Default palette id, used when the configured one is unknown.
pub const DEFAULT_ID: &str = "terminalko";

/// One background/foreground combination with its sixteen ANSI colours, in the
/// usual order: black, red, green, yellow, blue, magenta, cyan, white, then the
/// eight bright variants.
#[derive(Debug, Clone, Copy)]
pub struct Scheme {
    pub foreground: &'static str,
    pub background: &'static str,
    pub cursor: &'static str,
    pub colours: [&'static str; 16],
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub id: &'static str,
    #[expect(dead_code, reason = "shown by the palette picker in preferences (M5)")]
    pub name: &'static str,
    pub night: Scheme,
    pub day: Scheme,
}

impl Palette {
    /// The scheme for a dark or light background.
    #[must_use]
    pub fn scheme(&self, dark: bool) -> &Scheme {
        if dark { &self.night } else { &self.day }
    }
}

impl Scheme {
    /// Foreground, background and the sixteen ANSI colours as GDK values.
    ///
    /// # Panics
    ///
    /// Only if a built-in palette contains an unparseable colour, which
    /// `builtin_palettes_parse` rules out at test time.
    #[must_use]
    pub fn resolve(&self, transparency: f64) -> ResolvedScheme {
        let mut background = parse(self.background);
        background.set_alpha(1.0 - transparency.clamp(0.0, 0.95) as f32);

        ResolvedScheme {
            foreground: parse(self.foreground),
            background,
            cursor: parse(self.cursor),
            colours: self.colours.map(parse),
        }
    }
}

/// A [`Scheme`] with every colour parsed, ready to hand to VTE.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedScheme {
    pub foreground: RGBA,
    pub background: RGBA,
    pub cursor: RGBA,
    pub colours: [RGBA; 16],
}

fn parse(colour: &str) -> RGBA {
    RGBA::parse(colour).unwrap_or_else(|_| panic!("built-in palette colour {colour} should parse"))
}

/// Looks a palette up by id, falling back to the default so that an id written
/// by a newer version cannot break startup.
#[must_use]
pub fn by_id(id: &str) -> &'static Palette {
    PALETTES
        .iter()
        .find(|palette| palette.id == id)
        .unwrap_or(default())
}

#[must_use]
pub fn default() -> &'static Palette {
    PALETTES
        .iter()
        .find(|palette| palette.id == DEFAULT_ID)
        .expect("default palette exists")
}

#[must_use]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "populates the palette picker in preferences (M5)")
)]
pub fn all() -> &'static [Palette] {
    PALETTES
}

/// Terminalko's own palette. The accents match the ones the session sidebar
/// uses, so a session's colour and its terminal output agree.
const TERMINALKO: Palette = Palette {
    id: "terminalko",
    name: "Terminalko",
    night: Scheme {
        foreground: "#e6e6e6",
        background: "#0d0d10",
        cursor: "#4cc9f0",
        colours: [
            "#1c1c22", "#ff6b6b", "#52d273", "#ffb703", "#4cc9f0", "#b388ff", "#5ed4d4", "#c8c8cf",
            "#3a3a44", "#ff8f8f", "#7ade95", "#ffc94d", "#7ad8f5", "#c9a8ff", "#8ae2e2", "#f2f2f2",
        ],
    },
    day: Scheme {
        foreground: "#1c1c22",
        background: "#fbfbfa",
        cursor: "#0a7ea4",
        colours: [
            "#2b2b33", "#c93b3b", "#2e8b4a", "#a86a00", "#0a7ea4", "#6b3fc4", "#00857f", "#d5d5d8",
            "#5a5a66", "#e05555", "#3aa85c", "#c78a00", "#1a9cc4", "#8a5fe0", "#00a39c", "#ffffff",
        ],
    },
};

/// The GNOME Tango palette, as used by GNOME terminals for two decades. The day
/// scheme keeps the same sixteen colours on a white background.
const TANGO: Palette = Palette {
    id: "tango",
    name: "Tango",
    night: Scheme {
        foreground: "#d3d7cf",
        background: "#2e3436",
        cursor: "#d3d7cf",
        colours: TANGO_COLOURS,
    },
    day: Scheme {
        foreground: "#2e3436",
        background: "#ffffff",
        cursor: "#2e3436",
        colours: TANGO_COLOURS,
    },
};

const TANGO_COLOURS: [&str; 16] = [
    "#2e3436", "#cc0000", "#4e9a06", "#c4a000", "#3465a4", "#75507b", "#06989a", "#d3d7cf",
    "#555753", "#ef2929", "#8ae234", "#fce94f", "#729fcf", "#ad7fa8", "#34e2e2", "#eeeeec",
];

/// Solarized by Ethan Schoonover. Both schemes share one set of sixteen
/// colours; only foreground and background swap, which is the point of the
/// design. See NOTICE.
const SOLARIZED: Palette = Palette {
    id: "solarized",
    name: "Solarized",
    night: Scheme {
        foreground: "#839496", // base0
        background: "#002b36", // base03
        cursor: "#93a1a1",     // base1
        colours: SOLARIZED_COLOURS,
    },
    day: Scheme {
        foreground: "#657b83", // base00
        background: "#fdf6e3", // base3
        cursor: "#586e75",     // base01
        colours: SOLARIZED_COLOURS,
    },
};

const SOLARIZED_COLOURS: [&str; 16] = [
    "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5",
    "#002b36", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
];

/// Nord by Arctic Ice Studio. The day scheme puts Nord's Snow Storm behind
/// Polar Night text; upstream defines no light variant, so this pairing is ours.
/// See NOTICE.
const NORD: Palette = Palette {
    id: "nord",
    name: "Nord",
    night: Scheme {
        foreground: "#d8dee9", // nord4
        background: "#2e3440", // nord0
        cursor: "#d8dee9",
        colours: NORD_COLOURS,
    },
    day: Scheme {
        foreground: "#2e3440", // nord0
        background: "#eceff4", // nord6
        cursor: "#2e3440",
        colours: NORD_COLOURS,
    },
};

const NORD_COLOURS: [&str; 16] = [
    "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0",
    "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4",
];

const PALETTES: &[Palette] = &[TERMINALKO, TANGO, SOLARIZED, NORD];

#[cfg(test)]
mod tests {
    use super::*;

    /// Palette data is compiled in, so a typo must fail here rather than show
    /// up as a wrong colour at runtime.
    #[test]
    fn builtin_palettes_parse() {
        for palette in all() {
            for scheme in [&palette.night, &palette.day] {
                for colour in [scheme.foreground, scheme.background, scheme.cursor]
                    .into_iter()
                    .chain(scheme.colours)
                {
                    assert!(
                        RGBA::parse(colour).is_ok(),
                        "palette {} has unparseable colour {colour}",
                        palette.id
                    );
                }
            }
        }
    }

    #[test]
    fn unknown_id_falls_back_to_default() {
        assert_eq!(by_id("no-such-palette").id, DEFAULT_ID);
    }

    #[test]
    fn transparency_only_affects_background_alpha() {
        let resolved = default().night.resolve(0.25);
        assert!((resolved.background.alpha() - 0.75).abs() < f32::EPSILON);
        assert!((resolved.foreground.alpha() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn transparency_is_clamped() {
        let resolved = default().night.resolve(5.0);
        assert!(resolved.background.alpha() >= 0.05);
    }
}
