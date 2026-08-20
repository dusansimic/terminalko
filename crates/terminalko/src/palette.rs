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
pub fn all() -> &'static [Palette] {
    PALETTES
}

/// Terminalko's own palette, drawn from the GNOME HIG palette so that terminal
/// output sits inside the rest of the desktop rather than beside it. The
/// accents match the ones the session sidebar uses, so a session's colour and
/// its terminal output agree.
///
/// Every value is a named HIG step, except the cyans, which the HIG does not
/// define — see [`crate::accent`] for how those are derived.
///
/// The backgrounds are libadwaita's greys. A terminal is a *view* inside a
/// window, so the dark background is `view_bg_color` (`#1d1d20`), one step
/// below `window_bg_color` (`#222226`). libadwaita's light `view_bg_color` is
/// plain white, so the day scheme uses Light 2 instead to keep the same
/// recessed relationship against the light window at `#fafafb`.
///
/// Normals are HIG steps 3–4 at night and 4–5 by day; brights are steps 1–2 and
/// 3–4. Red and magenta run one step lighter at night than the pattern would
/// suggest, because Red 4 and Purple 3 fall below 3:1 against `#1d1d20`.
const TERMINALKO: Palette = Palette {
    id: "terminalko",
    name: "Terminalko",
    night: Scheme {
        foreground: "#ffffff",
        background: "#1d1d20", // libadwaita view_bg_color, dark
        cursor: "#3584e4",     // Blue 3
        colours: [
            // Dark 4,  Red 3,     Green 4,   Yellow 4,  Blue 3,    Purple 2,  Cyan 3,    Light 4
            "#241f31", "#e01b24", "#2ec27e", "#f5c211", "#3584e4", "#c061cb", "#00b6cc", "#c0bfbc",
            // Dark 1,  Red 1,     Green 2,   Yellow 2,  Blue 2,    Purple 1,  Cyan 1,    Light 2
            "#77767b", "#f66151", "#57e389", "#f8e45c", "#62a0ea", "#dc8add", "#63dfe8", "#f6f5f4",
        ],
    },
    day: Scheme {
        foreground: "#241f31", // Dark 4
        background: "#f6f5f4", // Light 2
        cursor: "#1c71d8",     // Blue 4
        colours: [
            // Dark 4,  Red 4,     Green 5,   Brown 3,   Blue 5,    Purple 4,  Cyan 5,    Light 4
            "#241f31", "#c01c28", "#26a269", "#986a44", "#1a5fb4", "#813d9c", "#008aa0", "#c0bfbc",
            // Dark 2,  Red 3,     Green 4,   Yellow 5,  Blue 4,    Purple 3,  Cyan 4,    Light 1
            "#5e5c64", "#e01b24", "#2ec27e", "#e5a50a", "#1c71d8", "#9141ac", "#00a6bf", "#ffffff",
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

    /// WCAG relative luminance.
    fn luminance(colour: RGBA) -> f64 {
        fn channel(value: f32) -> f64 {
            let value = f64::from(value);
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }

        0.2126 * channel(colour.red())
            + 0.7152 * channel(colour.green())
            + 0.0722 * channel(colour.blue())
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(parse(a)), luminance(parse(b)));
        let (lighter, darker) = if a > b { (a, b) } else { (b, a) };
        (lighter + 0.05) / (darker + 0.05)
    }

    /// The default palette is the one most people will read all day, so its
    /// colours must stay legible against its own background. A future edit that
    /// picks a prettier hex has to fail here rather than in someone's eyes.
    ///
    /// The exemptions are deliberate, not slack:
    ///
    /// * Slot 0 in both schemes is ANSI black, which is *meant* to vanish into a
    ///   dark background and is only ever read on a light one.
    /// * Day slot 2 is Green 5 at 2.99:1. The HIG has no darker green, so this
    ///   is the best the palette can do rather than a bad choice.
    /// * The day bright row — 7, 10, 11, 14, 15 — is inherently weak, because
    ///   "bright" means lighter and lighter on a light background is low
    ///   contrast. Every light terminal theme has this. Fixing it means making
    ///   the day brights *darker* than the day normals, which is a change of
    ///   convention and wants its own palette.
    #[test]
    fn default_palette_stays_legible() {
        const FLOOR: f64 = 3.0;

        for (scheme, exempt) in [
            (&default().night, [0].as_slice()),
            (&default().day, [0, 2, 7, 10, 11, 14, 15].as_slice()),
        ] {
            assert!(
                contrast(scheme.foreground, scheme.background) >= 4.5,
                "foreground {} on {} is only {:.2}:1",
                scheme.foreground,
                scheme.background,
                contrast(scheme.foreground, scheme.background),
            );

            for (slot, colour) in scheme.colours.iter().enumerate() {
                if exempt.contains(&slot) {
                    continue;
                }

                let ratio = contrast(colour, scheme.background);
                assert!(
                    ratio >= FLOOR,
                    "slot {slot} ({colour}) on {} is only {ratio:.2}:1",
                    scheme.background,
                );
            }
        }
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
