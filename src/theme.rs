//! Color tokens from the source's globals.css and themes.css, kept in OKLCH so they
//! can be compared line by line.

/// Lightness, chroma, hue.
pub type Oklch = (f32, f32, f32);

pub struct Tokens {
    pub dark: bool,
    pub canvas: Oklch,
    pub surface: Oklch,
    pub raised: Oklch,
    pub hover: Oklch,
    pub press: Oklch,
    pub ink: Oklch,
    pub ink_2: Oklch,
    pub ink_3: Oklch,
    pub ink_4: Oklch,
    pub line: Oklch,
    pub line_strong: Oklch,
    pub accent: Oklch,
    pub accent_ink: Oklch,
    pub accent_soft: Oklch,
    pub on_accent: Oklch,
    pub soon: Oklch,
    pub late: Oklch,
    pub late_soft: Oklch,
    pub good: Oklch,
}

pub const LIGHT: Tokens = Tokens {
    dark: false,
    canvas: (0.972, 0.003, 255.0),
    surface: (0.996, 0.001, 255.0),
    raised: (1.0, 0.0, 0.0),
    hover: (0.955, 0.004, 255.0),
    press: (0.935, 0.005, 255.0),
    ink: (0.23, 0.012, 262.0),
    ink_2: (0.44, 0.012, 262.0),
    ink_3: (0.54, 0.01, 262.0),
    ink_4: (0.72, 0.008, 262.0),
    line: (0.915, 0.005, 262.0),
    line_strong: (0.86, 0.007, 262.0),
    accent: (0.54, 0.165, 263.0),
    accent_ink: (0.47, 0.16, 263.0),
    accent_soft: (0.955, 0.025, 263.0),
    on_accent: (0.99, 0.005, 263.0),
    soon: (0.55, 0.13, 62.0),
    late: (0.53, 0.17, 27.0),
    late_soft: (0.96, 0.03, 27.0),
    good: (0.52, 0.12, 155.0),
};

pub const DARK: Tokens = Tokens {
    dark: true,
    canvas: (0.175, 0.006, 262.0),
    surface: (0.205, 0.007, 262.0),
    raised: (0.245, 0.008, 262.0),
    hover: (0.245, 0.008, 262.0),
    press: (0.28, 0.009, 262.0),
    ink: (0.94, 0.004, 262.0),
    ink_2: (0.78, 0.006, 262.0),
    ink_3: (0.67, 0.007, 262.0),
    ink_4: (0.5, 0.008, 262.0),
    line: (0.28, 0.008, 262.0),
    line_strong: (0.34, 0.009, 262.0),
    accent: (0.68, 0.14, 263.0),
    accent_ink: (0.76, 0.12, 263.0),
    accent_soft: (0.28, 0.05, 263.0),
    on_accent: (0.17, 0.02, 263.0),
    soon: (0.8, 0.12, 75.0),
    late: (0.72, 0.15, 27.0),
    late_soft: (0.3, 0.06, 27.0),
    good: (0.74, 0.12, 155.0),
};

pub const LATTE: Tokens = Tokens {
    dark: false,
    canvas: (0.955, 0.014, 78.0),
    surface: (0.978, 0.009, 80.0),
    raised: (0.992, 0.005, 82.0),
    hover: (0.94, 0.016, 76.0),
    press: (0.918, 0.02, 74.0),
    ink: (0.27, 0.035, 48.0),
    ink_2: (0.44, 0.04, 52.0),
    ink_3: (0.53, 0.035, 56.0),
    ink_4: (0.7, 0.03, 62.0),
    line: (0.905, 0.018, 72.0),
    line_strong: (0.85, 0.024, 68.0),
    accent: (0.56, 0.12, 55.0),
    accent_ink: (0.47, 0.11, 50.0),
    accent_soft: (0.94, 0.03, 70.0),
    on_accent: (0.985, 0.01, 80.0),
    soon: (0.54, 0.12, 70.0),
    late: (0.52, 0.16, 30.0),
    late_soft: (0.95, 0.03, 30.0),
    good: (0.52, 0.11, 145.0),
};

pub const CAPPUCCINO: Tokens = Tokens {
    dark: false,
    canvas: (0.875, 0.03, 68.0),
    surface: (0.905, 0.026, 70.0),
    raised: (0.935, 0.02, 72.0),
    hover: (0.86, 0.034, 66.0),
    press: (0.835, 0.038, 64.0),
    ink: (0.24, 0.04, 45.0),
    ink_2: (0.37, 0.045, 48.0),
    ink_3: (0.46, 0.042, 52.0),
    ink_4: (0.61, 0.04, 58.0),
    line: (0.815, 0.032, 64.0),
    line_strong: (0.76, 0.036, 60.0),
    accent: (0.5, 0.13, 42.0),
    accent_ink: (0.43, 0.12, 40.0),
    accent_soft: (0.86, 0.045, 55.0),
    on_accent: (0.97, 0.012, 75.0),
    soon: (0.49, 0.12, 65.0),
    late: (0.47, 0.16, 28.0),
    late_soft: (0.87, 0.04, 30.0),
    good: (0.45, 0.11, 145.0),
};

pub const MOCHA: Tokens = Tokens {
    dark: true,
    canvas: (0.3, 0.028, 45.0),
    surface: (0.335, 0.03, 47.0),
    raised: (0.375, 0.032, 48.0),
    hover: (0.375, 0.032, 48.0),
    press: (0.41, 0.034, 50.0),
    ink: (0.95, 0.015, 78.0),
    ink_2: (0.85, 0.022, 72.0),
    ink_3: (0.75, 0.026, 68.0),
    ink_4: (0.59, 0.028, 60.0),
    line: (0.41, 0.03, 48.0),
    line_strong: (0.47, 0.032, 50.0),
    accent: (0.79, 0.1, 72.0),
    accent_ink: (0.85, 0.09, 76.0),
    accent_soft: (0.41, 0.05, 60.0),
    on_accent: (0.25, 0.03, 45.0),
    soon: (0.85, 0.11, 80.0),
    late: (0.77, 0.13, 30.0),
    late_soft: (0.41, 0.06, 30.0),
    good: (0.79, 0.11, 150.0),
};

pub const ESPRESSO: Tokens = Tokens {
    dark: true,
    canvas: (0.175, 0.014, 45.0),
    surface: (0.205, 0.016, 47.0),
    raised: (0.245, 0.018, 48.0),
    hover: (0.245, 0.018, 48.0),
    press: (0.28, 0.02, 50.0),
    ink: (0.93, 0.014, 78.0),
    ink_2: (0.79, 0.02, 72.0),
    ink_3: (0.68, 0.024, 66.0),
    ink_4: (0.51, 0.024, 58.0),
    line: (0.28, 0.018, 48.0),
    line_strong: (0.34, 0.02, 50.0),
    accent: (0.72, 0.12, 65.0),
    accent_ink: (0.79, 0.11, 70.0),
    accent_soft: (0.29, 0.05, 55.0),
    on_accent: (0.18, 0.02, 45.0),
    soon: (0.8, 0.12, 75.0),
    late: (0.72, 0.15, 27.0),
    late_soft: (0.3, 0.06, 27.0),
    good: (0.74, 0.12, 155.0),
};

/// Role colors in the order new roles pick them up.
pub const ROLE_COLORS: [(&str, Oklch); 8] = [
    ("coral", (0.66, 0.15, 32.0)),
    ("blue", (0.6, 0.15, 255.0)),
    ("green", (0.64, 0.13, 150.0)),
    ("violet", (0.58, 0.15, 295.0)),
    ("amber", (0.74, 0.14, 72.0)),
    ("teal", (0.64, 0.1, 200.0)),
    ("pink", (0.66, 0.15, 350.0)),
    ("slate", (0.6, 0.02, 260.0)),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ThemeId {
    /// Follows the system's light or dark setting.
    #[default]
    Default,
    Latte,
    Cappuccino,
    Mocha,
    Espresso,
}

impl ThemeId {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Latte,
        Self::Cappuccino,
        Self::Mocha,
        Self::Espresso,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Latte => "Latte",
            Self::Cappuccino => "Cappuccino",
            Self::Mocha => "Mocha",
            Self::Espresso => "Espresso",
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            Self::Default => "Follows your system",
            Self::Latte => "Light",
            Self::Cappuccino => "Light, warmer",
            Self::Mocha => "Dark, softer",
            Self::Espresso => "Dark",
        }
    }
    pub fn from_name(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|t| t.name() == name)
            .unwrap_or_default()
    }
    pub fn tokens(self, system_dark: bool) -> &'static Tokens {
        match self {
            Self::Default if system_dark => &DARK,
            Self::Default => &LIGHT,
            Self::Latte => &LATTE,
            Self::Cappuccino => &CAPPUCCINO,
            Self::Mocha => &MOCHA,
            Self::Espresso => &ESPRESSO,
        }
    }
}

/// A role's own color, or the one its position in the list gives it.
pub fn role_color(color: Option<&str>, index: usize) -> (&'static str, Oklch) {
    color
        .and_then(|name| ROLE_COLORS.into_iter().find(|(n, _)| *n == name))
        .unwrap_or(ROLE_COLORS[index % ROLE_COLORS.len()])
}

/// sRGB channels in 0..=1, clipped to gamut.
pub fn srgb((l, c, h): Oklch) -> [f32; 3] {
    let (sin, cos) = h.to_radians().sin_cos();
    let (a, b) = (c * cos, c * sin);
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
    .map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_converts_like_a_browser() {
        let hex = |c| srgb(c).map(|v| (v * 255.0).round() as u8);
        assert_eq!(hex((1.0, 0.0, 0.0)), [255, 255, 255]);
        // oklch(0.628 0.2577 29.23) is pure red.
        let [r, g, b] = hex((0.628, 0.2577, 29.23));
        assert!(r >= 254 && g <= 3 && b <= 3, "{r} {g} {b}");
    }

    #[test]
    fn unknown_role_colors_fall_back_to_position() {
        assert_eq!(role_color(Some("teal"), 0).0, "teal");
        assert_eq!(role_color(Some("beige"), 1).0, "blue");
        assert_eq!(role_color(None, 8).0, "coral");
    }
}
