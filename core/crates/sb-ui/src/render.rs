// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Turns a view into a fully resolved tree for a platform to draw: the cascade applied, theme
//! tokens turned into colours, templates filled, hidden nodes dropped and repeats expanded.
//! Platforms draw this and nothing else, so every platform looks the same.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::color::Rgba;
use crate::expr::{Env, Expr, Value, interpolate};
use crate::node::{Dashboard, Node, NodeKind};
use crate::style::{NodeContext, SizeSpec, Style, StyleRule, resolve_cascade};
use crate::theme::ThemeSet;

/// One member of a group, for repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Number shown to people, from 1.
    pub number: u32,
    /// Spoken name.
    pub name: String,
    /// Path inside the device, such as "ch/03".
    pub path: String,
}

/// Where groups and variables come from.
pub trait Source: Env {
    /// The members of a group such as "x32-main:group/inputs".
    fn members(&self, group: &str) -> Vec<Item>;
}

/// A colour ready to draw, or none.
pub type Hex = Option<String>;

/// Resolved outline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ROutline {
    /// "#RRGGBB" or "#RRGGBBAA".
    pub color: Hex,
    /// Width in points.
    pub width: f64,
    /// Corner radius.
    pub radius: f64,
}

/// Resolved text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RText {
    /// Points, with the theme's scale and smallest size applied.
    pub size: f64,
    /// Weight name.
    pub weight: String,
    /// Colour.
    pub color: String,
}

/// A resolved part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RPart {
    /// Colour.
    pub color: Hex,
    /// Size.
    pub size: Option<SizeSpec>,
}

/// A resolved node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RNode {
    /// ID. Repeats add the item's path, so IDs stay unique.
    pub id: String,
    /// Kind.
    pub kind: NodeKind,
    /// Spoken and shown name, templates filled.
    pub label: Option<String>,
    /// Parameter IDs, templates filled.
    pub targets: Vec<String>,
    /// Lowest settable value.
    pub min: Option<f64>,
    /// Highest settable value.
    pub max: Option<f64>,
    /// Fine step.
    pub fine: Option<f64>,
    /// Coarse step.
    pub coarse: Option<f64>,
    /// Variable set when used.
    pub sets: Option<String>,
    /// Background colour.
    pub background: Hex,
    /// Outline.
    pub outline: ROutline,
    /// Text.
    pub text: RText,
    /// Parts by name.
    pub parts: BTreeMap<String, RPart>,
    /// Size.
    pub size: Option<SizeSpec>,
    /// Smallest touch target from the theme, for interactive nodes.
    pub min_touch: f64,
    /// Kind-specific settings.
    pub props: BTreeMap<String, Json>,
    /// Page and page count when this node comes from a paged repeat.
    pub paging: Option<(u32, u32)>,
    /// Children in reading order.
    pub children: Vec<RNode>,
}

struct Overlay<'a> {
    base: &'a dyn Env,
    item: Option<&'a Item>,
}

impl Env for Overlay<'_> {
    fn get(&self, name: &str) -> Option<Value> {
        if let Some(i) = self.item {
            match name {
                "item.number" => return Some(Value::Num(f64::from(i.number))),
                "item.name" => return Some(Value::Text(i.name.clone())),
                "item.path" => return Some(Value::Text(i.path.clone())),
                _ => {}
            }
        }
        self.base.get(name)
    }
}

struct Ctx<'a> {
    themes: &'a ThemeSet,
    theme: crate::theme::Theme,
    src: &'a dyn Source,
    states: &'a BTreeMap<String, Vec<Style>>,
}

fn tok(c: &Ctx<'_>, token: &str) -> Option<String> {
    if token.starts_with('#') {
        return Rgba::parse(token).map(Rgba::to_hex);
    }
    c.theme.colors.get(token).cloned()
}

/// Resolves one view of one screen. `page` picks the page of paged repeats by node ID (default 0).
/// Returns None when the screen or view does not exist or the theme is invalid.
pub fn resolve_view(
    d: &Dashboard,
    themes: &ThemeSet,
    screen: &str,
    view: &str,
    src: &dyn Source,
    pages: &BTreeMap<String, u32>,
) -> Option<RNode> {
    resolve_view_with_state(d, themes, screen, view, src, pages, &BTreeMap::new())
}

/// Like [`resolve_view`], with styles that rules have switched on, by node ID (see
/// [`crate::RuleEngine`]). They sit above the node's own style in the cascade.
pub fn resolve_view_with_state(
    d: &Dashboard,
    themes: &ThemeSet,
    screen: &str,
    view: &str,
    src: &dyn Source,
    pages: &BTreeMap<String, u32>,
    states: &BTreeMap<String, Vec<Style>>,
) -> Option<RNode> {
    let mut set = themes.clone();
    for t in &d.themes {
        set.insert(t.clone());
    }
    let s = d.screens.iter().find(|s| s.id == screen)?;
    let v = s.views.iter().find(|v| v.id == view)?;
    let theme_id = s.theme.as_deref().or(d.theme.as_deref()).unwrap_or("system-dark");
    let theme = set.resolve(theme_id).ok()?;
    let c = Ctx {
        themes: &set,
        theme,
        src,
        states,
    };
    let layers: Vec<&[StyleRule]> = vec![&d.styles, &s.styles, &v.styles];
    let _ = c.themes;
    resolve_node(&c, &v.root, &layers, NodeContext::default(), src, None, pages)
        .into_iter()
        .next()
}

fn fill(t: &str, env: &dyn Env) -> String {
    interpolate(t, env).unwrap_or_else(|_| t.to_string())
}

fn resolve_node(
    c: &Ctx<'_>,
    n: &Node,
    layers: &[&[StyleRule]],
    ctx: NodeContext,
    env: &dyn Env,
    item: Option<&Item>,
    pages: &BTreeMap<String, u32>,
) -> Vec<RNode> {
    if let Some(r) = &n.repeat
        && item.is_none()
    {
        let mut all = c.src.members(&r.over);
        if let Some(f) = &r.filter
            && let Ok(e) = Expr::parse(f)
        {
            all.retain(|i| {
                e.eval_bool(&Overlay {
                    base: env,
                    item: Some(i),
                })
                .unwrap_or(true)
            });
        }
        let per = r.per_page.unwrap_or(0) as usize;
        let (slice, paging) = if per > 0 {
            let total = all.len().div_ceil(per).max(1) as u32;
            let page = pages.get(&n.id).copied().unwrap_or(0).min(total - 1);
            let start = page as usize * per;
            (
                all[start..(start + per).min(all.len())].to_vec(),
                Some((page + 1, total)),
            )
        } else {
            (all, None)
        };
        return slice
            .iter()
            .flat_map(|i| resolve_node(c, n, layers, ctx.clone(), env, Some(i), pages))
            .map(|mut r| {
                r.paging = paging;
                r
            })
            .collect();
    }
    let env = Overlay { base: env, item };
    if let Some(v) = &n.visible
        && let Ok(e) = Expr::parse(v)
        && matches!(e.eval_bool(&env), Ok(false))
    {
        return vec![];
    }
    let id = match item {
        Some(i) => format!("{}:{}", n.id, i.path),
        None => n.id.clone(),
    };
    let mut nctx = ctx.clone();
    nctx.id = n.id.clone();
    nctx.kind = n.kind.name();
    nctx.tags = n.tags.clone();
    let state: Vec<Style> = c.states.get(&n.id).cloned().unwrap_or_default();
    let st = resolve_cascade(layers, &n.style, &state, &nctx);
    let interactive = n.kind.is_interactive();
    let t = &c.theme;
    let fallback = || "#FFFFFF".to_string();
    let text_scale = t.text_scale.unwrap_or(1.0);
    let min_text = t.min_text.unwrap_or(17.0);
    let text = st.text.clone().unwrap_or_default();
    let ol = st.outline.clone().unwrap_or_default();
    let node_layers_owned: Vec<&[StyleRule]> = layers
        .iter()
        .copied()
        .chain(std::iter::once(n.styles.as_slice()))
        .collect();
    let is_grid = n.kind == NodeKind::Grid;
    let cols = n.props.get("columns").and_then(Json::as_u64).unwrap_or(1).max(1) as usize;
    let children = n
        .children
        .iter()
        .enumerate()
        .flat_map(|(i, ch)| {
            let mut cctx = NodeContext::default();
            if is_grid {
                cctx.row = i / cols + 1;
                cctx.column = i % cols + 1;
            }
            resolve_node(c, ch, &node_layers_owned, cctx, &env, item, pages)
        })
        .collect();
    let b = n.bind.clone().unwrap_or_default();
    vec![RNode {
        id,
        kind: n.kind,
        label: n.label.as_deref().map(|l| fill(l, &env)),
        targets: b.targets.iter().map(|x| fill(x, &env)).collect(),
        min: b.min,
        max: b.max,
        fine: b.fine,
        coarse: b.coarse,
        sets: b.sets,
        background: st.background.as_deref().and_then(|b| tok(c, b)),
        outline: ROutline {
            color: ol
                .color
                .as_deref()
                .and_then(|x| tok(c, x))
                .or_else(|| tok(c, "outline")),
            width: ol.width.unwrap_or(if interactive {
                t.outline_width.unwrap_or(2.0)
            } else {
                0.0
            }),
            radius: ol.radius.or(t.radius).unwrap_or(8.0),
        },
        text: RText {
            size: (text.size.unwrap_or(17.0) * text_scale).max(min_text),
            weight: text.weight.unwrap_or_else(|| "regular".into()),
            color: text
                .color
                .as_deref()
                .and_then(|x| tok(c, x))
                .or_else(|| tok(c, "text"))
                .unwrap_or_else(fallback),
        },
        parts: st
            .parts
            .iter()
            .map(|(k, p)| {
                (
                    k.clone(),
                    RPart {
                        color: p.color.as_deref().and_then(|x| tok(c, x)),
                        size: p.size,
                    },
                )
            })
            .collect(),
        size: st.size.or(n.size),
        min_touch: t.min_touch.unwrap_or(44.0),
        props: n.props.clone(),
        paging: None,
        children,
    }]
}
