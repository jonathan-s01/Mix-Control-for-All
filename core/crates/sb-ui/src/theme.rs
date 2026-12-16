// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Themes: semantic colour tokens, type and shape, with inheritance and a contrast report.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::color::{ContrastVerdict, Rgba, contrast_words};

/// Tokens every theme must resolve.
pub const REQUIRED_TOKENS: [&str; 9] = [
    "surface",
    "surface.alt",
    "text",
    "text.muted",
    "accent",
    "danger",
    "ok",
    "warn",
    "outline",
];

/// A theme. Anything left out is inherited from `extends`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    /// Slug.
    pub id: String,
    /// Name, spoken in lists.
    pub name: String,
    /// Theme this one builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// "light" or "dark".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<String>,
    /// Colour tokens to "#RRGGBB".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    /// Multiplies all text sizes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_scale: Option<f64>,
    /// Smallest text, in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_text: Option<f64>,
    /// Default outline width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_width: Option<f64>,
    /// Default corner radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// Smallest touch target, in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_touch: Option<f64>,
    /// False turns animation, smoothing and flashing off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animations: Option<bool>,
    /// Contrast ratio the theme aims for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast_target: Option<f64>,
    /// Free comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Theme problems, written to be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeError {
    /// No theme with this ID.
    Unknown(String),
    /// Themes extend each other in a loop.
    Loop(String),
    /// A token is not a colour.
    BadColor {
        /// Theme.
        theme: String,
        /// Token.
        token: String,
        /// Value.
        value: String,
    },
    /// A required token is missing.
    Missing {
        /// Theme.
        theme: String,
        /// Token.
        token: String,
    },
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ThemeError::Unknown(id) => write!(f, "There is no theme called {id}."),
            ThemeError::Loop(id) => write!(
                f,
                "Theme {id} extends itself through a loop. Remove one of the extends."
            ),
            ThemeError::BadColor { theme, token, value } => {
                write!(
                    f,
                    "Theme {theme}: {token} is {value}, which is not a colour. Use six hex digits, such as #FFFF00."
                )
            }
            ThemeError::Missing { theme, token } => {
                write!(
                    f,
                    "Theme {theme} has no colour for {token}. Add one, or extend a theme that has."
                )
            }
        }
    }
}

impl std::error::Error for ThemeError {}

/// One measured colour pair.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastReport {
    /// Foreground token.
    pub foreground: String,
    /// Background token.
    pub background: String,
    /// Ratio.
    pub ratio: f64,
    /// Spoken verdict, for example "Contrast 7.5 to 1, easy to read".
    pub words: String,
    /// Whether the pair reaches the theme's target.
    pub meets_target: bool,
}

/// A set of themes, built-ins plus any the user adds.
#[derive(Debug, Clone, Default)]
pub struct ThemeSet {
    themes: Vec<Theme>,
}

impl ThemeSet {
    /// The built-in themes.
    pub fn builtin() -> Self {
        Self {
            themes: builtin_themes(),
        }
    }

    /// Adds or replaces a theme by ID.
    pub fn insert(&mut self, theme: Theme) {
        match self.themes.iter_mut().find(|t| t.id == theme.id) {
            Some(slot) => *slot = theme,
            None => self.themes.push(theme),
        }
    }

    /// Theme IDs in order.
    pub fn ids(&self) -> Vec<&str> {
        self.themes.iter().map(|t| t.id.as_str()).collect()
    }

    /// The theme as written.
    pub fn get(&self, id: &str) -> Option<&Theme> {
        self.themes.iter().find(|t| t.id == id)
    }

    /// The theme with everything inherited filled in, and its colours checked.
    pub fn resolve(&self, id: &str) -> Result<Theme, ThemeError> {
        let mut chain = vec![];
        let mut cur = id.to_string();
        loop {
            if chain.iter().any(|c: &&Theme| c.id == cur) {
                return Err(ThemeError::Loop(id.to_string()));
            }
            let t = self.get(&cur).ok_or_else(|| ThemeError::Unknown(cur.clone()))?;
            chain.push(t);
            match &t.extends {
                Some(p) => cur = p.clone(),
                None => break,
            }
        }
        let mut out = Theme {
            id: id.to_string(),
            name: chain[0].name.clone(),
            ..Theme::default()
        };
        for t in chain.iter().rev() {
            for (k, v) in &t.colors {
                out.colors.insert(k.clone(), v.clone());
            }
            out.appearance = t.appearance.clone().or(out.appearance);
            out.text_scale = t.text_scale.or(out.text_scale);
            out.min_text = t.min_text.or(out.min_text);
            out.outline_width = t.outline_width.or(out.outline_width);
            out.radius = t.radius.or(out.radius);
            out.min_touch = t.min_touch.or(out.min_touch);
            out.animations = t.animations.or(out.animations);
            out.contrast_target = t.contrast_target.or(out.contrast_target);
        }
        for (token, value) in &out.colors {
            if Rgba::parse(value).is_none() {
                return Err(ThemeError::BadColor {
                    theme: id.to_string(),
                    token: token.clone(),
                    value: value.clone(),
                });
            }
        }
        for token in REQUIRED_TOKENS {
            if !out.colors.contains_key(token) {
                return Err(ThemeError::Missing {
                    theme: id.to_string(),
                    token: token.to_string(),
                });
            }
        }
        Ok(out)
    }

    /// Looks up a colour: either "#RRGGBB" or a token in the resolved theme.
    pub fn color(&self, theme: &str, token_or_hex: &str) -> Option<Rgba> {
        if token_or_hex.starts_with('#') {
            return Rgba::parse(token_or_hex);
        }
        let t = self.resolve(theme).ok()?;
        Rgba::parse(t.colors.get(token_or_hex)?)
    }

    /// Measures the main pairs of a theme: text, muted text, accent, the status colours and
    /// outline, each on the surface, plus text and muted text on the alternate surface.
    pub fn report(&self, id: &str) -> Result<Vec<ContrastReport>, ThemeError> {
        let t = self.resolve(id)?;
        let target = t.contrast_target.unwrap_or(4.5);
        let c = |k: &str| Rgba::parse(&t.colors[k]).expect("resolve checked colours");
        let mut pairs: Vec<(&str, &str)> = ["text", "text.muted", "accent", "danger", "ok", "warn", "outline"]
            .iter()
            .map(|k| (*k, "surface"))
            .collect();
        pairs.push(("text", "surface.alt"));
        pairs.push(("text.muted", "surface.alt"));
        Ok(pairs
            .into_iter()
            .map(|(f, b)| {
                let ratio = c(f).contrast(c(b));
                ContrastReport {
                    foreground: f.into(),
                    background: b.into(),
                    ratio,
                    words: contrast_words(ratio),
                    meets_target: ratio >= target || ContrastVerdict::of(ratio) == ContrastVerdict::Easy,
                }
            })
            .collect())
    }
}

#[allow(clippy::too_many_arguments)]
fn theme(
    id: &str,
    name: &str,
    appearance: &str,
    colors: [&str; 9],
    text_scale: f64,
    min_text: f64,
    outline_width: f64,
    animations: bool,
    note: &str,
) -> Theme {
    Theme {
        id: id.into(),
        name: name.into(),
        appearance: Some(appearance.into()),
        colors: REQUIRED_TOKENS
            .iter()
            .zip(colors)
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        text_scale: Some(text_scale),
        min_text: Some(min_text),
        outline_width: Some(outline_width),
        radius: Some(8.0),
        min_touch: Some(44.0),
        animations: Some(animations),
        contrast_target: Some(7.0),
        note: Some(note.into()),
        ..Theme::default()
    }
}

/// The ten built-in themes. Order: surface, surface.alt, text, text.muted, accent, danger, ok, warn, outline.
pub fn builtin_themes() -> Vec<Theme> {
    let mut v = vec![
        theme(
            "system-dark",
            "System dark",
            "dark",
            [
                "#1C1C1E", "#2C2C2E", "#FFFFFF", "#EBEBF5", "#64D2FF", "#FF8A80", "#6EE7A0", "#FFD166", "#FFFFFF",
            ],
            1.0,
            17.0,
            2.0,
            true,
            "Starting point. Platforms may follow the system light and dark setting instead.",
        ),
        theme(
            "high-contrast-dark",
            "High contrast, white on black",
            "dark",
            [
                "#000000", "#141414", "#FFFFFF", "#E6E6E6", "#5AC8FF", "#FF7070", "#4CF28A", "#FFB820", "#FFFFFF",
            ],
            1.2,
            18.0,
            3.0,
            true,
            "Maximum contrast on black.",
        ),
        theme(
            "high-contrast-light",
            "High contrast, black on white",
            "light",
            [
                "#FFFFFF", "#F0F0F0", "#000000", "#1F1F1F", "#0030C0", "#A00018", "#005A1E", "#6A4A00", "#000000",
            ],
            1.2,
            18.0,
            3.0,
            true,
            "Maximum contrast on white.",
        ),
        theme(
            "yellow-on-black",
            "High contrast, yellow on black",
            "dark",
            [
                "#000000", "#141400", "#FFFF00", "#FFFFFF", "#00FFFF", "#FF7070", "#40FF70", "#FFB820", "#FFFF00",
            ],
            1.3,
            20.0,
            3.0,
            true,
            "Often easiest with low vision and glare.",
        ),
        theme(
            "light-sensitive",
            "Light sensitive",
            "dark",
            [
                "#1E1812", "#2A2218", "#F2E3C6", "#D9C7A5", "#E0A458", "#F09A8A", "#A8D5A2", "#E8C170", "#D9C7A5",
            ],
            1.2,
            18.0,
            2.0,
            false,
            "Warm, dim, no pure white, no flashing or smoothing.",
        ),
        theme(
            "large-print",
            "Large print",
            "light",
            [
                "#FFFFFF", "#EFEFEF", "#101010", "#2A2A2A", "#0B3FBF", "#A80F1F", "#0A6B2A", "#7A4F00", "#101010",
            ],
            1.6,
            24.0,
            3.0,
            true,
            "Big text and spacing.",
        ),
        theme(
            "colour-blind-safe",
            "Colour blind safe",
            "light",
            [
                "#FFFFFF", "#F2F2F2", "#000000", "#222222", "#005B96", "#8A3000", "#005E4A", "#7A5A00", "#000000",
            ],
            1.2,
            18.0,
            3.0,
            true,
            "Pairs chosen to differ in lightness, not only hue; state also uses words and patterns.",
        ),
        theme(
            "stage",
            "Stage, red only",
            "dark",
            [
                "#000000", "#180000", "#FF8A8A", "#FFB0B0", "#FF6A6A", "#FF5A5A", "#FF9090", "#FFA07A", "#FF8A8A",
            ],
            1.2,
            18.0,
            3.0,
            false,
            "Red only, to protect night vision. State relies on words and patterns.",
        ),
        theme(
            "daylight",
            "Daylight",
            "light",
            [
                "#FFFFFF", "#E8E8E8", "#000000", "#111111", "#0A2FA8", "#9C0014", "#00541C", "#5E4200", "#000000",
            ],
            1.2,
            18.0,
            3.0,
            true,
            "For bright rooms and outdoors.",
        ),
        theme(
            "calm",
            "Calm",
            "dark",
            [
                "#20262B", "#2B3339", "#E8EEF2", "#C5D0D8", "#8FC1D9", "#F0A0A0", "#A5D6B0", "#E6CE90", "#C5D0D8",
            ],
            1.1,
            17.0,
            2.0,
            false,
            "Low saturation, no animation.",
        ),
    ];
    v[0].contrast_target = Some(7.0);
    v
}
