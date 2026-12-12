// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Parameter IDs: `{device_id}:{path}` (spec section 5.1).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A full parameter ID, for example `x32-main:ch/01/fader`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ParamId {
    /// Stable, user-renamable device slug, for example `x32-main`.
    pub device: String,
    /// Driver-defined slash-separated path, for example `ch/01/fader`.
    pub path: String,
}

/// Why a parameter ID could not be parsed. Messages are written to be spoken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// No colon between device and path.
    #[error("A parameter ID needs a device and a path separated by a colon, for example x32-main:ch/01/fader.")]
    MissingColon,
    /// Device slug has characters other than lowercase letters, digits and hyphens.
    #[error("The device name {0} can only use lowercase letters, digits and hyphens.")]
    BadDevice(String),
    /// Path is empty or has an empty segment.
    #[error("The path {0} is empty or has an empty part between slashes.")]
    BadPath(String),
}

impl ParamId {
    /// Builds an ID, checking both parts.
    pub fn new(device: impl Into<String>, path: impl Into<String>) -> Result<Self, IdError> {
        let id = Self {
            device: device.into(),
            path: path.into(),
        };
        id.validate()?;
        Ok(id)
    }

    fn validate(&self) -> Result<(), IdError> {
        if !is_slug(&self.device) {
            return Err(IdError::BadDevice(self.device.clone()));
        }
        if !is_path(&self.path) {
            return Err(IdError::BadPath(self.path.clone()));
        }
        Ok(())
    }
}

/// True if `s` is a valid device slug.
pub(crate) fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// True if `s` is a valid path: non-empty segments separated by slashes.
pub(crate) fn is_path(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(|seg| !seg.is_empty())
}

impl FromStr for ParamId {
    type Err = IdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (device, path) = s.split_once(':').ok_or(IdError::MissingColon)?;
        Self::new(device, path)
    }
}

impl fmt::Display for ParamId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.device, self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_displays() {
        let id: ParamId = "x32-main:ch/01/fader".parse().unwrap();
        assert_eq!(id.device, "x32-main");
        assert_eq!(id.path, "ch/01/fader");
        assert_eq!(id.to_string(), "x32-main:ch/01/fader");
    }

    #[test]
    fn rejects_bad_ids() {
        assert_eq!("nocolon".parse::<ParamId>(), Err(IdError::MissingColon));
        assert!(matches!("X32:ch".parse::<ParamId>(), Err(IdError::BadDevice(_))));
        assert!(matches!("x32:ch//fader".parse::<ParamId>(), Err(IdError::BadPath(_))));
        assert!(matches!("x32:".parse::<ParamId>(), Err(IdError::BadPath(_))));
    }
}
