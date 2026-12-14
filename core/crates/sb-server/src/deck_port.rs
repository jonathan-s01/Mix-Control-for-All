// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Stream Decks over USB. Each open deck gets a thread that reads its keys and draws on them.
//!
//! Keys are white text on black, and black on bright yellow while on, as large as fits.
//! VERIFY: written from the device library's documentation; not yet tried on a real deck.

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use elgato_streamdeck::images::{ImageRect, convert_image_with_format};
use elgato_streamdeck::info::Kind;
use elgato_streamdeck::{StreamDeck, StreamDeckInput, list_devices, new_hidapi};
use image::{DynamicImage, Rgb, RgbImage};
use sb_surface::{Feedback, Input, InputEvent, Out};
use tokio::sync::mpsc;

use crate::surfaces::{DeckBackend, DeckLink};

/// How long each read waits. Drawing happens between reads, so this is also its delay.
const READ_WAIT: Duration = Duration::from_millis(15);
const OFF: (Rgb<u8>, Rgb<u8>) = (Rgb([255, 255, 255]), Rgb([0, 0, 0]));
const ON: (Rgb<u8>, Rgb<u8>) = (Rgb([0, 0, 0]), Rgb([255, 214, 0]));
/// Bold fonts that come with each system. No font is bundled.
const FONTS: &[&str] = &[
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    "C:\\Windows\\Fonts\\arialbd.ttf",
];

/// The Stream Decks plugged into this computer.
pub struct UsbDecks;

impl UsbDecks {
    /// Model and serial number of each deck.
    pub fn list() -> Result<Vec<(String, String)>, String> {
        let hid = new_hidapi().map_err(|e| e.to_string())?;
        let mut v: Vec<_> = list_devices(&hid)
            .into_iter()
            .map(|(k, s)| (format!("{k:?}"), s))
            .collect();
        v.sort();
        Ok(v)
    }
}

impl DeckBackend for UsbDecks {
    fn open(&self, serial: Option<&str>) -> Result<DeckLink, String> {
        let hid = new_hidapi().map_err(|e| e.to_string())?;
        let mut found = list_devices(&hid);
        found.sort_by(|a, b| a.1.cmp(&b.1));
        let (kind, serial) = found
            .into_iter()
            .find(|(_, s)| serial.is_none_or(|want| s.contains(want)))
            .ok_or("no Stream Deck found")?;
        let deck = StreamDeck::connect(&hid, kind, &serial)
            .map_err(|e| format!("could not open the Stream Deck. Is the Elgato app running? {e}"))?;
        let (to_deck, outs) = std::sync::mpsc::channel();
        let (events, from_deck) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name(format!("deck {serial}"))
            .spawn(move || {
                if let Err(e) = drive(&deck, &outs, &events) {
                    tracing::warn!("Stream Deck {serial}: {e}");
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(DeckLink {
            size: (kind.column_count(), kind.row_count(), kind.encoder_count()),
            to_deck,
            from_deck,
        })
    }
}

/// Runs a deck until it is unplugged or the surface stops.
fn drive(
    deck: &StreamDeck,
    outs: &Receiver<Feedback>,
    events: &mpsc::UnboundedSender<InputEvent>,
) -> Result<(), String> {
    let font = load_font();
    if font.is_none() && deck.kind().is_visual() {
        tracing::warn!("No font was found, so keys show colour only. On Linux, install fonts-dejavu-core.");
    }
    deck.reset().map_err(|e| e.to_string())?;
    let mut down = Down::default();
    let mut shown: BTreeMap<String, (String, bool)> = BTreeMap::new();
    loop {
        let input = deck.read_input(Some(READ_WAIT)).map_err(|e| e.to_string())?;
        for e in down.events(&input) {
            if events.send(e).is_err() {
                return Ok(());
            }
        }
        // Only the newest look of each control is drawn.
        let mut changed = std::collections::BTreeSet::new();
        loop {
            match outs.try_recv() {
                Ok(f) => {
                    let look = shown.entry(f.control.clone()).or_default();
                    match f.out {
                        Out::Text(t) => look.0 = t,
                        Out::Led(on) => look.1 = on,
                        Out::Position(_) => continue,
                    }
                    changed.insert(f.control);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        if changed.is_empty() {
            continue;
        }
        for id in &changed {
            let (text, on) = &shown[id];
            draw(deck, id, text, *on, font.as_ref())?;
        }
        deck.flush().map_err(|e| e.to_string())?;
    }
}

fn draw(deck: &StreamDeck, id: &str, text: &str, on: bool, font: Option<&FontVec>) -> Result<(), String> {
    let kind = deck.kind();
    let number = |prefix: &str| {
        id.strip_prefix(prefix)
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| *n > 0)
    };
    if let Some(n) = number("key") {
        if !kind.is_visual() || n > kind.key_count() {
            return Ok(());
        }
        let format = kind.key_image_format();
        let (w, h) = (format.size.0 as u32, format.size.1 as u32);
        let picture = DynamicImage::ImageRgb8(render(w, h, text, on, font));
        let data = convert_image_with_format(format, picture).map_err(|e| e.to_string())?;
        deck.write_image(n - 1, &data).map_err(|e| e.to_string())
    } else if let Some(n) = number("knob")
        && let Some((x, w, h)) = knob_area(kind, n)
    {
        let rect =
            ImageRect::from_image(DynamicImage::ImageRgb8(render(w, h, text, on, font))).map_err(|e| e.to_string())?;
        deck.write_lcd(x, 0, &rect).map_err(|e| e.to_string())
    } else {
        Ok(())
    }
}

/// The part of the screen above a knob: its left edge, width and height.
fn knob_area(kind: Kind, knob: u8) -> Option<(u16, u32, u32)> {
    let (w, h) = kind.lcd_strip_size()?;
    let each = w.checked_div(kind.encoder_count().into())?;
    let x = each * usize::from(knob.checked_sub(1)?);
    (x + each <= w).then(|| Some((u16::try_from(x).ok()?, each as u32, h as u32)))?
}

/// Which keys and knobs are down, to turn the deck's full reports into presses.
#[derive(Default)]
struct Down(HashMap<String, bool>);

impl Down {
    fn events(&mut self, input: &StreamDeckInput) -> Vec<InputEvent> {
        match input {
            StreamDeckInput::ButtonStateChange(now) => self.changes("key", now),
            StreamDeckInput::EncoderStateChange(now) => self.changes("knob_press", now),
            StreamDeckInput::EncoderTwist(turns) => (1..)
                .zip(turns)
                .filter(|(_, t)| **t != 0)
                .map(|(i, t)| InputEvent {
                    control: format!("knob{i}"),
                    input: Input::Turn((*t).into()),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn changes(&mut self, prefix: &str, now: &[bool]) -> Vec<InputEvent> {
        let mut out = Vec::new();
        for (i, down) in (1..).zip(now) {
            let control = format!("{prefix}{i}");
            if self.0.insert(control.clone(), *down).unwrap_or(false) != *down {
                let input = if *down { Input::Press } else { Input::Unpress };
                out.push(InputEvent { control, input });
            }
        }
        out
    }
}

fn load_font() -> Option<FontVec> {
    FONTS
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .find_map(|b| FontVec::try_from_vec(b).ok())
}

/// Draws lines of text in the middle, as large as fits.
fn render(w: u32, h: u32, text: &str, on: bool, font: Option<&FontVec>) -> RgbImage {
    let (ink, paper) = if on { ON } else { OFF };
    let mut img = RgbImage::from_pixel(w, h, paper);
    let Some(font) = font else { return img };
    let (lines, size) = layout(w, h, text, font);
    let f = font.as_scaled(PxScale::from(size));
    let mut y = (h as f32 - f.height() * lines.len() as f32) / 2.0 + f.ascent();
    for line in lines {
        let mut x = (w as f32 - width(&line, font, size)) / 2.0;
        for c in line.chars() {
            let id = f.glyph_id(c);
            if let Some(o) = font.outline_glyph(id.with_scale_and_position(size, point(x, y))) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cover| {
                    let (px, py) = (b.min.x as i64 + i64::from(gx), b.min.y as i64 + i64::from(gy));
                    if let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py))
                        && px < w
                        && py < h
                    {
                        let cover = cover.clamp(0.0, 1.0);
                        let p = img.get_pixel_mut(px, py);
                        for i in 0..3 {
                            p.0[i] = (f32::from(ink.0[i]) * cover + f32::from(paper.0[i]) * (1.0 - cover)) as u8;
                        }
                    }
                });
            }
            x += f.h_advance(id);
        }
        y += f.height();
    }
    img
}

fn width(line: &str, font: &FontVec, size: f32) -> f32 {
    let f = font.as_scaled(PxScale::from(size));
    line.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
}

/// Keeps whole lines, unless one word to a line makes the text much larger.
fn layout(w: u32, h: u32, text: &str, font: &FontVec) -> (Vec<String>, f32) {
    let whole: Vec<String> = text.lines().map(String::from).collect();
    let words: Vec<String> = text.split_whitespace().map(String::from).collect();
    let fit = |lines: &[String]| {
        // Widths and heights grow in step with the size, so measure once at 100.
        let widest = lines.iter().map(|l| width(l, font, 100.0)).fold(1.0, f32::max);
        let tall = font.as_scaled(PxScale::from(100.0)).height() * lines.len().max(1) as f32;
        100.0 * (w as f32 * 0.94 / widest).min(h as f32 * 0.94 / tall)
    };
    let (a, b) = (fit(&whole), fit(&words));
    if b > a * 1.25 { (words, b) } else { (whole, a) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(control: &str, input: Input) -> InputEvent {
        InputEvent {
            control: control.into(),
            input,
        }
    }

    #[test]
    fn full_reports_become_presses() {
        let mut d = Down::default();
        let report = |a, b| StreamDeckInput::ButtonStateChange(vec![a, b]);
        assert!(d.events(&report(false, false)).is_empty());
        assert_eq!(d.events(&report(false, true)), [press("key2", Input::Press)]);
        assert!(d.events(&report(false, true)).is_empty(), "still held");
        assert_eq!(
            d.events(&report(true, false)),
            [press("key1", Input::Press), press("key2", Input::Unpress)]
        );
        assert_eq!(
            d.events(&StreamDeckInput::EncoderTwist(vec![0, -3])),
            [press("knob2", Input::Turn(-3))]
        );
        assert_eq!(
            d.events(&StreamDeckInput::EncoderStateChange(vec![true])),
            [press("knob_press1", Input::Press)]
        );
        assert!(d.events(&StreamDeckInput::NoData).is_empty());
    }

    #[test]
    fn each_knob_has_its_part_of_the_screen() {
        assert_eq!(knob_area(Kind::Plus, 1), Some((0, 200, 100)));
        assert_eq!(knob_area(Kind::Plus, 4), Some((600, 200, 100)));
        assert_eq!(knob_area(Kind::Plus, 5), None);
        assert_eq!(knob_area(Kind::Mk2, 1), None);
    }

    #[test]
    fn keys_are_drawn_large_and_in_full_contrast() {
        // Without a font the colour still shows.
        assert_eq!(*render(72, 72, "x", true, None).get_pixel(0, 0), ON.1);
        // A build machine may have none of the fonts.
        let Some(font) = load_font() else { return };
        for text in ["Vocal 1\nmuted", "Where\nam I", "Monitor wedge\nminus 12.5 dB", ""] {
            let img = render(72, 72, text, false, Some(&font));
            let edge = (0..72).flat_map(|i| [(i, 0), (i, 71), (0, i), (71, i)]);
            for (x, y) in edge {
                assert_eq!(*img.get_pixel(x, y), OFF.1, "{text:?} is cut off");
            }
            assert_eq!(img.pixels().any(|p| *p == OFF.0), !text.is_empty(), "{text:?}");
        }
        let (lines, size) = layout(72, 72, "Vocal 1\nmuted", &font);
        assert_eq!(lines.len(), 2);
        assert!(size > 18.0, "{size}");
        // One word to a line lets long names be larger.
        assert_eq!(layout(72, 72, "Monitor wedge\nmuted", &font).0.len(), 3);
    }
}
