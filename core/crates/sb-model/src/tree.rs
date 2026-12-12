// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Groups and the parameter tree (spec section 5.3).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::param::ParamDef;

/// What a group represents. Generic UI uses this to build auto-panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    /// A channel-like strip (input, aux in, FX return).
    Channel,
    /// An output bus or matrix.
    Bus,
    /// A DCA.
    Dca,
    /// The main output.
    Main,
    /// A list of scenes.
    SceneList,
    /// Device-wide settings and other groups.
    Device,
}

/// Well-known roles inside channel-like groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Main level.
    Fader,
    /// Mute toggle (true = muted).
    Mute,
    /// Solo toggle.
    Solo,
    /// Pan.
    Pan,
    /// Name text.
    Name,
    /// Level meter.
    Meter,
    /// Colour.
    Color,
    /// Group holding sends.
    Sends,
}

/// A group in the tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// Group path, for example `ch/01`.
    pub path: String,
    /// Spoken name, for example "Channel 1".
    pub name: String,
    /// Kind.
    pub kind: GroupKind,
    /// Parent group path, if any.
    pub parent: Option<String>,
    /// Role to parameter or group path.
    pub roles: BTreeMap<Role, String>,
}

/// The tree of groups and parameters a driver publishes. Insertion order is reading order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "RawTree")]
pub struct ParamTree {
    groups: Vec<Group>,
    params: Vec<ParamDef>,
    #[serde(skip)]
    group_index: HashMap<String, usize>,
    #[serde(skip)]
    param_index: HashMap<String, usize>,
}

#[derive(Deserialize)]
struct RawTree {
    groups: Vec<Group>,
    params: Vec<ParamDef>,
}

impl From<RawTree> for ParamTree {
    fn from(raw: RawTree) -> Self {
        let mut t = ParamTree::new();
        raw.groups.into_iter().for_each(|g| t.add_group(g));
        raw.params.into_iter().for_each(|p| t.add_param(p));
        t
    }
}

impl ParamTree {
    /// An empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a group. A group with the same path is replaced.
    pub fn add_group(&mut self, group: Group) {
        if let Some(&i) = self.group_index.get(&group.path) {
            self.groups[i] = group;
        } else {
            self.group_index.insert(group.path.clone(), self.groups.len());
            self.groups.push(group);
        }
    }

    /// Adds a parameter. A parameter with the same path is replaced.
    pub fn add_param(&mut self, def: ParamDef) {
        if let Some(&i) = self.param_index.get(&def.path) {
            self.params[i] = def;
        } else {
            self.param_index.insert(def.path.clone(), self.params.len());
            self.params.push(def);
        }
    }

    /// Looks up a parameter by path.
    pub fn param(&self, path: &str) -> Option<&ParamDef> {
        self.param_index.get(path).map(|&i| &self.params[i])
    }

    /// Mutable lookup, for example to update a spoken name after a rename.
    pub fn param_mut(&mut self, path: &str) -> Option<&mut ParamDef> {
        self.param_index.get(path).map(|&i| &mut self.params[i])
    }

    /// Looks up a group by path.
    pub fn group(&self, path: &str) -> Option<&Group> {
        self.group_index.get(path).map(|&i| &self.groups[i])
    }

    /// Mutable group lookup.
    pub fn group_mut(&mut self, path: &str) -> Option<&mut Group> {
        self.group_index.get(path).map(|&i| &mut self.groups[i])
    }

    /// All groups in reading order.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// All parameters in reading order.
    pub fn params(&self) -> &[ParamDef] {
        &self.params
    }

    /// Parameters whose path equals `prefix` or starts with `prefix/`. An empty prefix matches all.
    pub fn params_under<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a ParamDef> + 'a {
        self.params.iter().filter(move |p| under(&p.path, prefix))
    }

    /// Groups whose path equals `prefix` or starts with `prefix/`.
    pub fn groups_under<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a Group> + 'a {
        self.groups.iter().filter(move |g| under(&g.path, prefix))
    }

    /// Direct child groups of `parent` (`None` for top level).
    pub fn children<'a>(&'a self, parent: Option<&'a str>) -> impl Iterator<Item = &'a Group> + 'a {
        self.groups.iter().filter(move |g| g.parent.as_deref() == parent)
    }
}

fn under(path: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || path == prefix
        || (path.starts_with(prefix) && path.as_bytes().get(prefix.len()) == Some(&b'/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::ParamKind;

    #[test]
    fn prefix_matching_respects_segments() {
        let mut t = ParamTree::new();
        t.add_param(ParamDef::new("ch/01/fader", ParamKind::Level, "a"));
        t.add_param(ParamDef::new("ch/010/fader", ParamKind::Level, "b"));
        t.add_param(ParamDef::new("bus/01/fader", ParamKind::Level, "c"));
        assert_eq!(t.params_under("ch/01").count(), 1);
        assert_eq!(t.params_under("ch").count(), 2);
        assert_eq!(t.params_under("").count(), 3);
        assert_eq!(t.param("bus/01/fader").unwrap().group, "bus/01");
    }
}
