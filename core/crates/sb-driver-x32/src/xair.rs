// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Behringer X Air (XR12, XR16, XR18, X18) and Midas MR12 / MR18 address map.
//!
//! These mixers speak the same OSC dialect as the X32 on UDP port 10024, with fewer strips and
//! `/xinfo` in place of `/info`. Behringer publishes the protocol (X AIR Remote Control
//! Protocol); the full parameter list is in the unofficial Parameters document by
//! Patrick-Gilles Maillot. Every address below that the published document does not show is a
//! VERIFY item in spec/verify.md. Nothing here has been tried on a real mixer.
//!
//! Model paths use two digits everywhere (`bus/03`) so they look the same as X32 paths. The OSC
//! side follows the console: `/ch/03`, `/bus/3`, `/rtn/2`, `/lr`.

use crate::map::{AddressMap, Conv, DB_GAIN};
use sb_model::{PreampCaps, StripCaps};

/// Number of snapshots. VERIFY.
pub const SNAPSHOT_COUNT: usize = 64;

/// Which X Air model, by what it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XAirModel {
    /// XR12: 12 inputs, 2 buses.
    Xr12,
    /// XR16: 16 inputs, 4 buses.
    Xr16,
    /// XR18, X18 and MR18: 16 inputs, 6 buses.
    Xr18,
}

impl XAirModel {
    /// Model from the name the mixer reports in `/xinfo`, for example "XR18". Anything
    /// unknown is treated as the biggest model so no strip is hidden.
    pub fn from_reported(model: &str) -> Self {
        let m = model.to_ascii_uppercase();
        if m.contains("12") {
            Self::Xr12
        } else if m.contains("16") {
            Self::Xr16
        } else {
            Self::Xr18
        }
    }

    /// Model from a configuration word: xr12, xr16 or xr18 (also mr12, mr18, x18).
    pub fn from_config(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            "xr12" | "mr12" => Some(Self::Xr12),
            "xr16" => Some(Self::Xr16),
            "xr18" | "x18" | "mr18" => Some(Self::Xr18),
            _ => None,
        }
    }

    /// Input channels.
    pub fn channels(self) -> usize {
        match self {
            Self::Xr12 => 12,
            _ => 16,
        }
    }

    /// Mix buses.
    pub fn buses(self) -> usize {
        match self {
            Self::Xr12 => 2,
            Self::Xr16 => 4,
            Self::Xr18 => 6,
        }
    }
}

/// FX sends, FX returns and DCAs on every model. VERIFY for XR12 and XR16.
const FX: usize = 4;
const DCAS: usize = 4;
const MUTE_GROUPS: usize = 4;
/// Bus sends on a channel are `/ch/NN/mix/01` to `/mix/06`, FX sends 07 to 10. VERIFY.
const FIRST_FX_SEND: usize = 7;

impl AddressMap {
    /// The X Air map for a model.
    pub fn xair(model: XAirModel) -> Self {
        let cats = [
            ("ch", "Input channels"),
            ("auxin", "Aux return"),
            ("fxrtn", "FX returns"),
            ("bus", "Mix buses"),
            ("fxsend", "FX sends"),
        ];
        let mut m = Self::blank(cats.iter().map(|(a, b)| ((*a).to_string(), (*b).to_string())).collect());
        let mut targets: Vec<(usize, String)> = (1..=model.buses()).map(|b| (b, format!("Bus {b}"))).collect();
        targets.extend((1..=FX).map(|f| (FIRST_FX_SEND + f - 1, format!("FX send {f}"))));
        for (n, name) in &targets {
            // Names for send targets, used when the tree names a send. Real buses overwrite
            // these with the console's own names once read.
            m.set_default_name(&format!("bus/{n:02}"), name.clone());
        }

        for i in 1..=model.channels() {
            let g = format!("ch/{i:02}");
            let o = format!("/ch/{i:02}");
            m.set_default_name(&g, format!("Channel {i}"));
            m.basic_strip(&g, &o, true);
            for (n, _) in &targets {
                m.add(
                    format!("{g}/send/{n:02}/level"),
                    format!("{o}/mix/{n:02}/level"),
                    Conv::Fader,
                );
                m.add(format!("{g}/send/{n:02}/on"), format!("{o}/mix/{n:02}/on"), Conv::Bool);
            }
            // Head amp. VERIFY: path, scale, and that input N reads head amp N.
            let h = format!("/headamp/{i:02}");
            m.add(format!("{g}/gain"), format!("{h}/gain"), Conv::Num(DB_GAIN));
            m.add(format!("{g}/phantom"), format!("{h}/phantom"), Conv::Bool);
            m.set_strip_caps(
                &g,
                StripCaps {
                    preamp: Some(PreampCaps {
                        gain: Some(DB_GAIN.spec()),
                        phantom: true,
                        trim: None,
                        invert: false,
                    }),
                    ..StripCaps::default()
                },
            );
        }

        // The stereo line input on the XR18, which the mixer calls the aux return.
        m.set_default_name("auxin/01", "Aux return".into());
        m.basic_strip("auxin/01", "/rtn/aux", true);

        for i in 1..=FX {
            let g = format!("fxrtn/{i:02}");
            m.set_default_name(&g, format!("FX return {i}"));
            m.basic_strip(&g, &format!("/rtn/{i}"), true);
        }
        for n in 1..=model.buses() {
            let g = format!("bus/{n:02}");
            m.set_default_name(&g, format!("Bus {n}"));
            m.basic_strip(&g, &format!("/bus/{n}"), true);
        }
        for i in 1..=FX {
            let g = format!("fxsend/{i:02}");
            m.set_default_name(&g, format!("FX send {i}"));
            m.basic_strip(&g, &format!("/fxsend/{i}"), true);
        }
        m.set_default_name("main/st", "Main".into());
        m.basic_strip("main/st", "/lr", true);

        for n in 1..=DCAS {
            let g = format!("dca/{n}");
            let o = format!("/dca/{n}");
            m.set_default_name(&g, format!("DCA {n}"));
            m.add(format!("{g}/fader"), format!("{o}/fader"), Conv::Fader);
            m.add(format!("{g}/mute"), format!("{o}/on"), Conv::MuteInverted);
            m.add(format!("{g}/name"), format!("{o}/config/name"), Conv::Text);
            m.add(format!("{g}/color"), format!("{o}/config/color"), Conv::Color);
        }
        // VERIFY: address and meaning of the mute group switches.
        for n in 1..=MUTE_GROUPS {
            m.add(format!("mutegroup/{n}/mute"), format!("/config/mute/{n}"), Conv::Bool);
        }
        // VERIFY: snapshot addresses; the published document shows /snap/ in one place and
        // the console's own tree uses a leading dash for hidden nodes.
        for s in 1..=SNAPSHOT_COUNT {
            m.add(format!("scene/{s:03}/name"), format!("/-snap/{s:02}/name"), Conv::Text);
            m.add(
                format!("scene/{s:03}/recall"),
                "/-snap/load".into(),
                Conv::SceneRecall(s as u16),
            );
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn sizes_follow_the_model() {
        for (model, ch, bus) in [
            (XAirModel::Xr12, 12, 2),
            (XAirModel::Xr16, 16, 4),
            (XAirModel::Xr18, 16, 6),
        ] {
            let m = AddressMap::xair(model);
            assert!(m.by_path(&format!("ch/{ch:02}/fader")).is_some());
            assert!(m.by_path(&format!("ch/{:02}/fader", ch + 1)).is_none());
            assert!(m.by_path(&format!("bus/{bus:02}/fader")).is_some());
            assert!(m.by_path(&format!("bus/{:02}/fader", bus + 1)).is_none());
            assert_eq!(m.by_path("bus/01/fader").unwrap().osc, "/bus/1/mix/fader");
        }
    }

    #[test]
    fn osc_addresses_are_unique_and_round_trip() {
        let m = AddressMap::xair(XAirModel::Xr18);
        for b in m.bindings() {
            if matches!(b.conv, Conv::SceneRecall(_)) {
                continue;
            }
            assert_eq!(m.path_for_osc(&b.osc), Some(b.path.as_str()), "{}", b.osc);
        }
        assert_eq!(m.by_path("main/st/fader").unwrap().osc, "/lr/mix/fader");
        assert_eq!(m.by_path("fxrtn/02/mute").unwrap().osc, "/rtn/2/mix/on");
        assert_eq!(m.by_path("ch/05/send/03/level").unwrap().osc, "/ch/05/mix/03/level");
        assert_eq!(m.by_path("ch/05/send/07/level").unwrap().osc, "/ch/05/mix/07/level");
    }

    #[test]
    fn tree_has_spoken_names_and_every_parameter_is_mapped() {
        let m = AddressMap::xair(XAirModel::Xr18);
        let tree = m.build_tree(&HashMap::new());
        assert_eq!(tree.group("ch/03").unwrap().name, "Channel 3");
        assert_eq!(tree.group("main/st").unwrap().name, "Main");
        assert!(tree.group("ch/01/send/07").unwrap().name.contains("FX send 1"));
        for d in tree.params() {
            assert!(m.by_path(&d.path).is_some(), "unmapped {}", d.path);
        }
        assert!(tree.param("ch/01/gain").is_some());
        assert!(tree.param("ch/01/phantom").is_some());
    }

    #[test]
    fn model_from_reported_name() {
        assert_eq!(XAirModel::from_reported("XR12"), XAirModel::Xr12);
        assert_eq!(XAirModel::from_reported("XR16"), XAirModel::Xr16);
        assert_eq!(XAirModel::from_reported("XR18"), XAirModel::Xr18);
        assert_eq!(XAirModel::from_reported("MR18"), XAirModel::Xr18);
        assert_eq!(XAirModel::from_config("x18"), Some(XAirModel::Xr18));
        assert_eq!(XAirModel::from_config("wing"), None);
    }
}
