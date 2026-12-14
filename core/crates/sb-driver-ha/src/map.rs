// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Home Assistant entities as parameters, by domain (spec M7). Paths are
//! `domain/object_id/leaf`, for example `light/kitchen/brightness`.

use std::collections::BTreeMap;

use sb_model::{Danger, Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Steps, ToggleLabels, Unit, Value};
use serde_json::{Value as Json, json};

/// Domains Switchboard maps, with their spoken category names.
pub const DOMAINS: &[(&str, &str)] = &[
    ("light", "Lights"),
    ("switch", "Switches"),
    ("input_boolean", "Toggles"),
    ("fan", "Fans"),
    ("cover", "Blinds and covers"),
    ("lock", "Locks"),
    ("media_player", "Media players"),
    ("climate", "Thermostats"),
    ("input_number", "Numbers"),
    ("scene", "Scenes"),
    ("script", "Scripts"),
    ("sensor", "Sensors"),
    ("binary_sensor", "Binary sensors"),
];

/// A Home Assistant service call.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceCall {
    /// Domain, for example `light`.
    pub domain: String,
    /// Service, for example `turn_on`.
    pub service: String,
    /// The entity.
    pub entity_id: String,
    /// Extra data.
    pub data: Json,
}

impl ServiceCall {
    fn new(domain: &str, service: &str, entity: &str, data: Json) -> Self {
        Self {
            domain: domain.into(),
            service: service.into(),
            entity_id: entity.into(),
            data,
        }
    }

    /// The WebSocket command, without its id.
    pub fn command(&self) -> Json {
        json!({
            "type": "call_service",
            "domain": self.domain,
            "service": self.service,
            "service_data": self.data,
            "target": { "entity_id": self.entity_id },
        })
    }
}

fn attr<'a>(state: &'a Json, key: &str) -> Option<&'a Json> {
    state.get("attributes")?.get(key).filter(|v| !v.is_null())
}

fn name_of(state: &Json, entity: &str) -> String {
    attr(state, "friendly_name").and_then(Json::as_str).map_or_else(
        || entity.split_once('.').map_or(entity, |e| e.1).replace('_', " "),
        str::to_string,
    )
}

/// False while the entity is unavailable or unknown: its parameters stay listed with no value.
fn known(state: &Json) -> bool {
    !matches!(
        state.get("state").and_then(Json::as_str),
        Some("unavailable" | "unknown") | None
    )
}

/// A finite number, from a JSON number or a numeric string. Guards against "nan".
fn finite(v: &Json) -> Option<f64> {
    let n = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?;
    n.is_finite().then_some(n)
}

fn on_of(state: &Json) -> Option<bool> {
    match state.get("state")?.as_str()? {
        "on" | "open" | "playing" | "paused" | "idle" | "home" => Some(true),
        "off" | "closed" | "standby" => Some(false),
        _ => None,
    }
}

fn percent(path: &str, name: &str, group: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Number, name);
    d.unit = Unit::Percent;
    d.range = Some(Range { min: 0.0, max: 100.0 });
    d.steps = Some(Steps {
        fine: 1.0,
        coarse: 10.0,
    });
    d.group = group.into();
    d
}

fn toggle(path: &str, name: &str, group: &str, on: &str, off: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Toggle, name);
    d.group = group.into();
    d.toggle_labels = Some(ToggleLabels {
        on: on.into(),
        off: off.into(),
    });
    d
}

fn trigger(path: &str, name: &str, group: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Trigger, name);
    d.group = group.into();
    d
}

/// One entity's parameters and current values. Empty for domains not mapped.
pub fn entity_params(state: &Json) -> Vec<(ParamDef, Option<Value>)> {
    let Some(entity) = state.get("entity_id").and_then(Json::as_str) else {
        return vec![];
    };
    let Some((domain, object)) = entity.split_once('.') else {
        return vec![];
    };
    let g = format!("{domain}/{object}");
    let name = name_of(state, entity);
    let ok = known(state);
    let on = on_of(state).filter(|_| ok);
    let num = |k: &str| attr(state, k).and_then(finite).filter(|_| ok);
    // A step of zero would make stepping do nothing forever.
    let step_of = |k: &str, default: f64| num(k).filter(|s| *s > 0.0).unwrap_or(default);
    let class = attr(state, "device_class").and_then(Json::as_str).unwrap_or("");
    let mut v: Vec<(ParamDef, Option<Value>)> = Vec::new();
    match domain {
        "light" => {
            v.push((
                toggle(&format!("{g}/on"), &format!("{name} power"), &g, "on", "off"),
                on.map(Value::Bool),
            ));
            let dims = attr(state, "supported_color_modes")
                .and_then(Json::as_array)
                .is_none_or(|m| m.iter().any(|x| x.as_str() != Some("onoff")));
            if dims {
                let mut d = percent(&format!("{g}/brightness"), &format!("{name} brightness"), &g);
                d.tags = vec!["fader".into()];
                let b = match on {
                    Some(false) => Some(0.0),
                    // A light that is on is never shown as 0 percent.
                    _ => num("brightness").map(|b| {
                        if b > 0.0 {
                            (b / 255.0 * 100.0).round().max(1.0)
                        } else {
                            0.0
                        }
                    }),
                };
                v.push((d, b.map(Value::Number)));
            }
        }
        "switch" | "input_boolean" | "fan" => {
            v.push((toggle(&format!("{g}/on"), &name, &g, "on", "off"), on.map(Value::Bool)));
        }
        "cover" => {
            // Garage doors, gates and doors move something people can be hurt by or locked out
            // with: opening, closing and position need a second press. Stop never does.
            let risky = matches!(class, "garage" | "gate" | "door");
            let danger = if risky { Danger::Confirm } else { Danger::None };
            let mut d = percent(&format!("{g}/position"), &format!("{name} position"), &g);
            d.tags = vec!["fader".into()];
            d.dangerous = danger;
            v.push((d, num("current_position").map(Value::Number)));
            for (leaf, word) in [("open", "open"), ("close", "close"), ("stop", "stop")] {
                let mut t = trigger(&format!("{g}/{leaf}"), &format!("{name} {word}"), &g);
                if leaf != "stop" {
                    t.dangerous = danger;
                }
                v.push((t, None));
            }
        }
        "lock" => {
            let mut d = toggle(&format!("{g}/locked"), &name, &g, "locked", "unlocked");
            d.dangerous = Danger::Confirm;
            // Jammed, locking, unlocking and opening are not certain either way: no value.
            let locked = match state.get("state").and_then(Json::as_str) {
                Some("locked") => Some(true),
                Some("unlocked" | "open") => Some(false),
                _ => None,
            };
            v.push((d, locked.map(Value::Bool)));
        }
        "media_player" => {
            v.push((
                toggle(&format!("{g}/on"), &format!("{name} power"), &g, "on", "off"),
                on.map(Value::Bool),
            ));
            let mut d = percent(&format!("{g}/volume"), &format!("{name} volume"), &g);
            d.tags = vec!["fader".into()];
            v.push((d, num("volume_level").map(|x| Value::Number((x * 100.0).round()))));
            let mut m = toggle(&format!("{g}/mute"), &format!("{name} mute"), &g, "muted", "unmuted");
            m.tags = vec!["mute".into()];
            v.push((
                m,
                attr(state, "is_volume_muted").and_then(Json::as_bool).map(Value::Bool),
            ));
        }
        "climate" => {
            let mut d = ParamDef::new(
                format!("{g}/target"),
                ParamKind::Number,
                format!("{name} target temperature"),
            );
            d.group = g.clone();
            let step = step_of("target_temp_step", 0.5);
            d.range = Some(Range {
                min: num("min_temp").unwrap_or(7.0),
                max: num("max_temp").unwrap_or(35.0),
            });
            d.steps = Some(Steps {
                fine: step,
                coarse: step * 4.0,
            });
            v.push((d, num("temperature").map(Value::Number)));
        }
        "input_number" => {
            let mut d = ParamDef::new(format!("{g}/value"), ParamKind::Number, name.clone());
            d.group = g.clone();
            let step = step_of("step", 1.0);
            d.range = Some(Range {
                min: num("min").unwrap_or(0.0),
                max: num("max").unwrap_or(100.0),
            });
            d.steps = Some(Steps {
                fine: step,
                coarse: step * 10.0,
            });
            let value = state.get("state").and_then(finite).filter(|_| ok);
            v.push((d, value.map(Value::Number)));
        }
        "scene" => v.push((trigger(&format!("{g}/activate"), &format!("{name} scene"), &g), None)),
        "script" => v.push((trigger(&format!("{g}/run"), &name, &g), None)),
        "sensor" => {
            let mut d = ParamDef::new(format!("{g}/value"), ParamKind::Text, name.clone());
            d.group = g.clone();
            d.readonly = true;
            let s = state.get("state").and_then(Json::as_str).unwrap_or("unknown");
            let text = match attr(state, "unit_of_measurement").and_then(Json::as_str) {
                Some(u) => format!("{s} {u}"),
                None => s.to_string(),
            };
            v.push((d, Some(Value::Text(text))));
        }
        "binary_sensor" => {
            // What "on" means depends on the device class: for a lock, on is unlocked.
            let (yes, no) = match class {
                "lock" => ("unlocked", "locked"),
                "door" | "window" | "opening" | "garage_door" => ("open", "closed"),
                "motion" | "occupancy" | "presence" | "moisture" | "smoke" | "gas" => ("detected", "clear"),
                "battery" => ("low", "normal"),
                "connectivity" => ("connected", "disconnected"),
                _ => ("on", "off"),
            };
            let mut d = toggle(&format!("{g}/value"), &name, &g, yes, no);
            d.readonly = true;
            v.push((d, on.map(Value::Bool)));
        }
        _ => {}
    }
    v
}

/// The tree and values for a list of states (the reply to `get_states`).
pub fn build(states: &[Json]) -> (ParamTree, BTreeMap<String, Value>) {
    let mut t = ParamTree::new();
    let mut values = BTreeMap::new();
    let mut entities: Vec<&Json> = states.iter().collect();
    entities.sort_by_key(|s| {
        let id = s.get("entity_id").and_then(Json::as_str).unwrap_or("");
        let domain = id.split_once('.').map_or("", |d| d.0);
        let rank = DOMAINS.iter().position(|d| d.0 == domain).unwrap_or(usize::MAX);
        (rank, name_of(s, id).to_lowercase())
    });
    for s in entities {
        let params = entity_params(s);
        let Some((first, _)) = params.first() else { continue };
        let group = first.group.clone();
        let domain = group.split_once('/').map_or("", |d| d.0).to_string();
        if t.group(&domain).is_none() {
            let label = DOMAINS.iter().find(|d| d.0 == domain).map_or("Other", |d| d.1);
            t.add_group(Group {
                path: domain.clone(),
                name: label.into(),
                kind: GroupKind::Device,
                parent: None,
                roles: BTreeMap::new(),
            });
        }
        let id = s.get("entity_id").and_then(Json::as_str).unwrap_or("");
        t.add_group(Group {
            path: group.clone(),
            name: name_of(s, id),
            kind: GroupKind::Device,
            parent: Some(domain),
            roles: BTreeMap::new(),
        });
        for (d, v) in params {
            if let Some(v) = v {
                values.insert(d.path.clone(), v);
            }
            t.add_param(d);
        }
    }
    (t, values)
}

/// The entity ID for a path: `light/kitchen/on` is `light.kitchen`.
pub fn entity_of(path: &str) -> Option<String> {
    let mut parts = path.splitn(3, '/');
    let (d, o) = (parts.next()?, parts.next()?);
    parts.next()?;
    Some(format!("{d}.{o}"))
}

/// The service call that sets a parameter, or why it cannot be set.
pub fn call_for(path: &str, value: &Value) -> Result<ServiceCall, String> {
    let entity = entity_of(path).ok_or_else(|| format!("{path} is not a Home Assistant parameter."))?;
    let (domain, rest) = path.split_once('/').unwrap_or_default();
    let leaf = rest.rsplit_once('/').map_or(rest, |r| r.1);
    let e = entity.as_str();
    let bad = || format!("{path} cannot be set to that value.");
    Ok(match (domain, leaf, value) {
        ("light" | "switch" | "input_boolean" | "fan" | "media_player", "on", Value::Bool(b)) => {
            ServiceCall::new(domain, if *b { "turn_on" } else { "turn_off" }, e, json!({}))
        }
        ("light", "brightness", Value::Number(n)) if *n <= 0.0 => ServiceCall::new("light", "turn_off", e, json!({})),
        ("light", "brightness", Value::Number(n)) => ServiceCall::new(
            "light",
            "turn_on",
            e,
            json!({ "brightness_pct": n.clamp(0.0, 100.0).round() }),
        ),
        ("cover", "position", Value::Number(n)) => ServiceCall::new(
            "cover",
            "set_cover_position",
            e,
            json!({ "position": n.clamp(0.0, 100.0).round() }),
        ),
        ("media_player", "volume", Value::Number(n)) => ServiceCall::new(
            "media_player",
            "volume_set",
            e,
            json!({ "volume_level": (n.clamp(0.0, 100.0) / 100.0) }),
        ),
        ("media_player", "mute", Value::Bool(b)) => {
            ServiceCall::new("media_player", "volume_mute", e, json!({ "is_volume_muted": b }))
        }
        ("climate", "target", Value::Number(n)) => {
            ServiceCall::new("climate", "set_temperature", e, json!({ "temperature": n }))
        }
        ("lock", "locked", Value::Bool(b)) => {
            ServiceCall::new("lock", if *b { "lock" } else { "unlock" }, e, json!({}))
        }
        ("input_number", "value", Value::Number(n)) => {
            ServiceCall::new("input_number", "set_value", e, json!({ "value": n }))
        }
        _ => return Err(bad()),
    })
}

/// The service call for a trigger.
pub fn trigger_for(path: &str) -> Result<ServiceCall, String> {
    let entity = entity_of(path).ok_or_else(|| format!("{path} is not a Home Assistant action."))?;
    let (domain, rest) = path.split_once('/').unwrap_or_default();
    let leaf = rest.rsplit_once('/').map_or(rest, |r| r.1);
    let service = match (domain, leaf) {
        ("cover", "open") => "open_cover",
        ("cover", "close") => "close_cover",
        ("cover", "stop") => "stop_cover",
        ("scene", "activate") | ("script", "run") => "turn_on",
        _ => return Err(format!("{path} is not an action.")),
    };
    Ok(ServiceCall::new(domain, service, &entity, json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states() -> Vec<Json> {
        vec![
            json!({"entity_id": "light.kitchen", "state": "on", "attributes": {"friendly_name": "Kitchen", "brightness": 128, "supported_color_modes": ["brightness"]}}),
            json!({"entity_id": "light.porch", "state": "off", "attributes": {"supported_color_modes": ["onoff"]}}),
            json!({"entity_id": "sensor.hall_temperature", "state": "21.5", "attributes": {"friendly_name": "Hall temperature", "unit_of_measurement": "°C"}}),
            json!({"entity_id": "media_player.sanctuary", "state": "playing", "attributes": {"friendly_name": "Sanctuary speakers", "volume_level": 0.42, "is_volume_muted": false}}),
            json!({"entity_id": "scene.service_start", "state": "unknown", "attributes": {"friendly_name": "Service start"}}),
            json!({"entity_id": "automation.x", "state": "on", "attributes": {}}),
        ]
    }

    #[test]
    fn entities_become_grouped_parameters() {
        let (t, v) = build(&states());
        assert_eq!(t.group("light").unwrap().name, "Lights");
        assert_eq!(t.group("light/kitchen").unwrap().name, "Kitchen");
        assert_eq!(v["light/kitchen/brightness"], Value::Number(50.0));
        assert_eq!(v["light/kitchen/on"], Value::Bool(true));
        assert!(t.param("light/porch/brightness").is_none(), "on and off only");
        assert_eq!(t.group("light/porch").unwrap().name, "porch");
        assert_eq!(v["sensor/hall_temperature/value"], Value::Text("21.5 °C".into()));
        assert_eq!(v["media_player/sanctuary/volume"], Value::Number(42.0));
        assert_eq!(
            t.param("scene/service_start/activate").unwrap().kind,
            ParamKind::Trigger
        );
        assert!(t.group("automation").is_none(), "unmapped domains are left out");
        // Lights come before sensors.
        let first = t.groups().iter().position(|g| g.path == "light").unwrap();
        let sensors = t.groups().iter().position(|g| g.path == "sensor").unwrap();
        assert!(first < sensors);
    }

    #[test]
    fn edge_cases_are_safe() {
        let p = |s: Json| entity_params(&s);
        let v = |s: Json, leaf: &str| p(s).into_iter().find(|(d, _)| d.path.ends_with(leaf)).and_then(|x| x.1);
        assert_eq!(
            v(
                json!({"entity_id": "light.a", "state": "on", "attributes": {"brightness": 1}}),
                "brightness"
            ),
            Some(Value::Number(1.0))
        );
        let lock =
            p(json!({"entity_id": "binary_sensor.door_lock", "state": "on", "attributes": {"device_class": "lock"}}));
        assert_eq!(lock[0].0.toggle_labels.as_ref().unwrap().on, "unlocked");
        assert_eq!(v(json!({"entity_id": "lock.front", "state": "jammed"}), "locked"), None);
        assert_eq!(
            v(json!({"entity_id": "lock.front", "state": "locked"}), "locked"),
            Some(Value::Bool(true))
        );
        let garage =
            p(json!({"entity_id": "cover.garage", "state": "closed", "attributes": {"device_class": "garage"}}));
        let danger = |leaf: &str| garage.iter().find(|(d, _)| d.path.ends_with(leaf)).unwrap().0.dangerous;
        assert_eq!(danger("open"), Danger::Confirm);
        assert_eq!(danger("position"), Danger::Confirm);
        assert_eq!(danger("stop"), Danger::None);
        let n =
            p(json!({"entity_id": "input_number.x", "state": "nan", "attributes": {"step": 0, "min": 0, "max": 10}}));
        assert_eq!(n[0].1, None);
        assert_eq!(n[0].0.steps.unwrap().fine, 1.0);
        let gone = p(json!({"entity_id": "light.b", "state": "unavailable", "attributes": {"brightness": 200}}));
        assert_eq!(gone.len(), 2, "still listed");
        assert!(gone.iter().all(|(_, v)| v.is_none()));
    }

    #[test]
    fn sets_become_service_calls() {
        let c = call_for("light/kitchen/brightness", &Value::Number(30.0)).unwrap();
        assert_eq!(
            c.command(),
            json!({"type": "call_service", "domain": "light", "service": "turn_on", "service_data": {"brightness_pct": 30.0}, "target": {"entity_id": "light.kitchen"}})
        );
        assert_eq!(
            call_for("light/kitchen/brightness", &Value::Number(0.0))
                .unwrap()
                .service,
            "turn_off"
        );
        assert_eq!(
            call_for("media_player/sanctuary/volume", &Value::Number(50.0))
                .unwrap()
                .data,
            json!({"volume_level": 0.5})
        );
        assert!(call_for("sensor/hall_temperature/value", &Value::Text("1".into())).is_err());
        assert_eq!(trigger_for("scene/service_start/activate").unwrap().service, "turn_on");
    }
}
