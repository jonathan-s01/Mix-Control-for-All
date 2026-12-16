// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Colours and WCAG contrast, with spoken verdicts.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An sRGB colour with alpha, written "#RRGGBB" or "#RRGGBBAA" in files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 255 is opaque.
    pub a: u8,
}

impl Rgba {
    /// Opaque colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Parses "#RRGGBB" or "#RRGGBBAA".
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if !hex.is_ascii() || (hex.len() != 6 && hex.len() != 8) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Self {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: if hex.len() == 8 { byte(6)? } else { 255 },
        })
    }

    /// Writes "#RRGGBB", or "#RRGGBBAA" when not opaque.
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }

    /// This colour drawn over an opaque background.
    pub fn over(self, background: Rgba) -> Rgba {
        let a = f64::from(self.a) / 255.0;
        let mix = |f: u8, b: u8| (f64::from(f) * a + f64::from(b) * (1.0 - a)).round() as u8;
        Rgba::rgb(
            mix(self.r, background.r),
            mix(self.g, background.g),
            mix(self.b, background.b),
        )
    }

    /// Relative luminance (WCAG).
    pub fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// Contrast ratio with another colour, from 1 to 21. Ignores alpha: composite first.
    pub fn contrast(self, other: Rgba) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
}

impl Serialize for Rgba {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Rgba::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("{text} is not a colour like #RRGGBB")))
    }
}

/// How readable a colour pair is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContrastVerdict {
    /// 7 to 1 or more.
    Easy,
    /// 4.5 to 1 up to 7.
    Readable,
    /// 3 to 1 up to 4.5.
    Hard,
    /// Under 3 to 1.
    VeryHard,
}

impl ContrastVerdict {
    /// The verdict for a ratio.
    pub fn of(ratio: f64) -> Self {
        if ratio >= 7.0 {
            Self::Easy
        } else if ratio >= 4.5 {
            Self::Readable
        } else if ratio >= 3.0 {
            Self::Hard
        } else {
            Self::VeryHard
        }
    }
}

/// A sentence for a ratio, rounded down so a near miss never reads as a pass.
pub fn contrast_words(ratio: f64) -> String {
    let shown = (ratio * 10.0).floor() / 10.0;
    let verdict = match ContrastVerdict::of(ratio) {
        ContrastVerdict::Easy => "easy to read",
        ContrastVerdict::Readable => "readable, but harder than it needs to be",
        ContrastVerdict::Hard => "hard to read",
        ContrastVerdict::VeryHard => "very hard to read",
    };
    format!("Contrast {shown:.1} to 1, {verdict}")
}
