# Dashboards, layouts, mappings and themes: design v0.1

Status: design only. Nothing here is built. It extends spec sections 8 (controls), 9 (panels), 10 (surfaces) and 16 (config). Where this document and the spec disagree, the spec wins until a decision log entry says otherwise.

Open questions for Jonathan are in section 14. The proposed build order is in section 13.

## 1. Goals

1. One system for controlling any device: mixer, Home Assistant, lights, MIDI, Companion, anything with a driver.
2. Everything about how it looks and behaves lives in plain text files. The app edits them with no code. A person or an AI can edit them directly.
3. Per control styling: the control, its background, its outline, its size, its text.
4. Large indicator modules: a big colour, number, word or meter that can be read across a room or with low vision.
5. Controls and their looks can change with any input (a mode, a scene, a parameter value, a surface layer).
6. Physical surfaces map to any control, and can show a HUD of what the surface is doing, on the iPad.
7. Built-in themes: high contrast, light sensitivity, large print, colour blind safe, and more.
8. A traditional fader view, with a control panel across the top, is the first built-in layout. It is aimed at low vision.
9. The current UI (sidebar of channels, one strip per row, list-first) stays as one built-in layout.
10. Screen reader first throughout. A layout can never remove or reorder what a screen reader user reaches, unless they choose to.

## 2. The three layers: what, where, how it looks

Today a panel mixes what a control does with where it sits. Split into three kinds of file. Each is JSON, each validated by a JSON Schema in spec/config/.

| Kind | Answers | Example |
|---|---|---|
| Panel (exists) | What controls exist, what they bind to, in reading order | "Channel 1 fader, bound to x32-main:ch/01/fader" |
| Layout (new) | Where each control sits, how big, in what view | "8 faders across, control panel on top" |
| Theme (new) | Colours, type, outlines, spacing, motion | "High contrast yellow on black" |

A panel works with no layout and no theme (automatic, as today). A layout references a panel. A theme is applied to a layout, per device, or globally. Per-control style overrides live in the layout, never in the panel, so the reading order and bindings stay clean for screen reader users and for the engine.

Files live in the server data directory next to config.json:

- panels/*.json
- layouts/*.json
- themes/*.json
- mappings/*.json (hardware, section 9)
- Built-ins ship in the app and are read-only. A user copies one to customise it ("duplicate to edit").

Why JSON: it matches spec 16, it has a schema, and AI and the app both write it reliably. Comments are not allowed in JSON, so every object may carry a "note" string that is ignored by the engine. If Jonathan prefers a friendlier text format, see question 5.

## 3. Layout file

```json
{
  "version": 1,
  "id": "traditional-8",
  "name": "Traditional faders, 8 across",
  "panel": "auto:x32-main",
  "theme": "high-contrast-yellow",
  "views": [
    {
      "id": "main",
      "title": "Mix",
      "grid": { "columns": 8, "rows": 1, "region": "body" },
      "regions": {
        "top": { "height": "auto", "role": "control-panel" },
        "body": { "height": "fill" }
      },
      "items": [ ]
    }
  ]
}
```

### 3.1 Views and regions

- A layout has views. A view is one screen or tab. Views have a title for the screen reader and a tab bar.
- A view has regions: top, body, bottom, left, right. The traditional view uses top (control panel) and body (faders). Regions can scroll or not.
- Inside a region, items sit on a grid (columns, rows, spans) or flow in a row or column. Grid is the default; flow is used by auto layouts.
- Size classes: a view can hold alternative item sets for compact (phone), regular (iPad) and large (external display or wall). The same panel drives all of them.
- Paging: when a view has more strips than columns, a bank control moves across channels, spoken as "Channels 9 to 16".

### 3.2 Items

An item places one control, or a repeating group, or a module.

```json
{ "id": "strip", "repeat": { "over": "x32-main:group/inputs", "per_page": 8 },
  "control": "strip", "presentation": "traditional" }
```

- control: any control kind from spec 8.1, plus the new kinds in 3.3.
- repeat: stamps the item once per member of a group (channels 1 to 32), paged. This is how one entry makes a whole fader bank.
- bind: usually inherited from the panel control. A layout item may carry its own bind for layout-only things such as a HUD readout.
- span, align, order_visual: placement only. They never change reading order (section 11).

### 3.3 New control kinds

| Kind | Purpose |
|---|---|
| indicator | Large module showing a state: a colour, a number, a word, or an icon plus word |
| bigmeter | Large level bar or numeric readout, high contrast |
| readout | Number or text with a unit, resizable to fill its cell |
| group_header | Section title, also a rotor stop |
| selector_bar | A row of buttons for one enumerated choice (mode, bank, scene, layer) |
| spacer | Empty cell, ignored by screen readers |
| pad | A touch XY or multi-button grid (later) |

Indicator modules ("large size modules for different indicators"):

- shape: tile, bar, circle, banner (full width strip).
- content: value, label, unit, state word. Any of these can be hidden.
- Value sources: any parameter, a formula over parameters (section 5), a surface state (current layer, bank), or a device state (connected, number of devices).
- Size: small, medium, large, huge, or an exact cell span. Text scales to fill the module and to follow Dynamic Type.
- State rules map values to looks: "above -3 dB: red, word CLIPPING", "muted: grey with a slash", "occupied: green".
- Colour is never the only carrier: every colour state also has a word, a pattern or an icon, and a spoken label. This is a hard rule (section 11).

## 4. Per-control styling

Every item may have a "style" object. Everything is optional and falls back to the theme.

```json
"style": {
  "background": { "color": "surface.alt" },
  "outline": { "color": "accent", "width": 3, "style": "solid", "radius": 8 },
  "control": { "track": "text.muted", "thumb": "accent", "thumb_size": "large", "tick_marks": "db" },
  "text": { "size": "xl", "weight": "bold", "color": "text", "case": "none", "font": "theme.body" },
  "icon": { "name": "mic", "position": "above" },
  "size": { "width": "fill", "height": 320, "min_touch": 56 },
  "spacing": { "padding": 8, "gap": 6 }
}
```

- Colours are named theme tokens (accent, danger, text, surface, and so on) or literal values "#RRGGBB". Tokens are preferred so a theme change restyles everything.
- A style can target a part: control.track, control.thumb, control.scale, label, value, meter, mute_button, solo_button, pan, and so on. Parts are defined per control kind and listed in the schema.
- Style cascade, lowest to highest: theme defaults, control kind defaults from the theme, layout view style, item group style, item style, state rule style. Later wins.
- Selectors: a layout can hold a "styles" list with rules like { "match": { "kind": "toggle", "tag": "mute" }, "style": { ... } } so "all mute buttons red" is one rule, not 32 edits. Tags come from the panel control or the driver (mute, solo, level, pan, eq, comp, gate, gain).
- Per-instance edits in the app: select a control, edit its style in a list of named properties. Each property is a labelled field with a live preview and a "revert to theme" action. All of it works with VoiceOver.
- Limits: contrast is checked at edit time. A style that fails the chosen minimum ratio is flagged, not blocked (the user can override with a clear warning). Minimum touch size is enforced by default.

Note on the iOS keyboard idea: what transfers is "everything is a property with a default, an override, and a preview", plus "start from a preset, then change one thing". Section 12 builds that into the editor. Question 3 asks for the project name in case more can be borrowed.

## 5. Conditional behaviour: rules over any input

Rules let anything change based on anything. They are data, not code.

```json
"rules": [
  { "id": "clip-warning",
    "when": { "param": "x32-main:ch/01/meter", "op": ">", "value": -3, "for_ms": 200 },
    "then": [ { "set_style": { "outline": { "color": "danger", "width": 6 } } },
              { "announce": "Channel 1 clipping", "if_enabled": "clip_alerts" } ] },
  { "id": "show-speech-mode",
    "when": { "param": "local:mode", "op": "==", "value": "speech" },
    "then": [ { "show": ["speech-faders"] }, { "hide": ["music-faders"] } ] }
]
```

### 5.1 Conditions

- Sources: any parameter ID (any device), a surface state (layer, bank, modifier held, control touched), a local variable (mode, selected channel, page), time of day, device connection state, a scene name.
- Operators: ==, !=, <, <=, >, >=, in, between, changed, is_available, is_muted semantics via the parameter's own kind.
- Combinators: all, any, not. Max depth 4 so a person can read them aloud.
- for_ms: must hold this long (debounce). cooldown_ms: do not fire again within this time.
- Formulas: a small, safe expression language (no loops, no I/O, bounded time) for derived values, such as "max(ch01, ch02)" or "main fader - 6". Evaluated by the Rust core only, so every platform agrees. Not a general scripting language.

### 5.2 Actions

- set_style, show, hide, enable, disable, swap_item (replace a control with another), set_theme, go_to_view, set_local (a variable), set_param, trigger, run_macro, announce (speak), haptic, flash (visual pulse), bank_to, select_channel.
- Actions that change the device obey the safety rules in spec 12. A rule can never bypass confirm mode.
- Rules are evaluated in the core and the result streams to clients as ordinary state, so iPad, web and a kiosk all agree. Clients only render.

### 5.3 Modes

A "mode" is a named local variable with a selector_bar in the layout. Examples: "Setup / Show / Soundcheck", or "Speech / Music". Rules on mode show, hide or restyle things. This is the simple way to get "per device per mode per screen" without a rule for every control.

### 5.4 Per device, mode, screen

An item or a rule can carry a "scope": { "device": "x32-main", "mode": "show", "view": "main", "client": "ipad-fob" }. Matching scopes apply. A client scope means a different look on different screens (the sighted tech's iPad and the blind engineer's iPad), from the same panel.

### 5.5 Speech and rules

Rules that change visuals do not announce by default. Only an explicit announce action speaks. Rules never spam: announcements go through the existing announcement engine (spec 13) and its rate rules.

## 6. Control any device, one model

Everything already resolves to parameters (spec 5). A layout item binds to a parameter ID in any driver. So a fader, a light brightness, a Companion button, an Art-Net channel and an MIDI CC all use the same control kinds. No new device work is needed for the dashboard itself.

Two additions:

- Virtual devices: a "local" device holds variables (mode, selected channel, scratch values, counters). Rules and surfaces use it. Never sent to hardware.
- Mixed bindings: one control may bind to parameters on several devices (one toggle that mutes the X32 channel and turns off a light). Already supported by multi-target bindings (spec 8.5); the layout shows "mixed" when they disagree.

## 7. The traditional fader view (first built-in layout, aimed at low vision)

Name: "Traditional faders". Views:

### 7.1 Body: fader strips

- 8 strips across on a 13-inch iPad in landscape by default; fewer, larger strips (4 or 6) selectable. Strip count and size are layout settings, so changing them is a one-field edit (question 1).
- Each strip, top to bottom: scribble name (large, bold), channel number, colour bar from the console channel colour (with the name, never colour alone), pan, mute, solo, big fader with a wide track, high contrast dB scale, large thumb, numeric dB readout, meter beside the fader.
- Fader: tall, track at least 24 pt wide, thumb at least 56 pt, tick marks labelled at 10, 5, 0, -5, -10, -20, -30, -40, -60. Scale labels at least 18 pt and scale with Dynamic Type.
- Meter: bar plus peak hold plus clip lamp with a word ("CLIP"), never colour alone.
- Bank buttons: previous and next, with the spoken range ("Channels 9 to 16"). Also a layer bar for Inputs, Aux, FX, Buses, Matrix, Main, DCAs.
- The selected channel has a thick outline, a "selected" word in its accessibility value, and a stripe at the top.
- Main fader sits at the right, always visible, wider than the others.

### 7.2 Top: control panel

Holds the selected channel's detail and the show-wide controls. First proposal (changeable, see question 2):

- Left: selected channel name, number and colour, big.
- Gain, phantom (48V), polarity, low cut, with large knobs and readouts.
- EQ summary: bands as four big knobs (gain) plus on/off, and a link "open full EQ" (full parametric view later).
- Compressor and gate: threshold, ratio, on/off, with gain reduction as a bigmeter.
- Right: scene recall, mute groups, main mute, DCA buttons.
- The panel collapses to a one-line summary when the user wants more room, via a button with state.

The channel strip parameters (gain, EQ, comp, gate) come from the channel strip work now under way in another thread. This view only places them.

### 7.3 Low vision defaults

- Default theme: high contrast. Default text size: extra large. Both come from the user's iOS settings (Dynamic Type, Increase Contrast, Reduce Transparency, Bold Text, Reduce Motion) unless overridden.
- No information by colour alone, no hairlines, no text under 17 pt, no thumb under 56 pt.
- Magnify gesture: double-tap a strip to zoom it to a single large channel (the "focus" view), which doubles the fader width and shows every parameter of that channel. Double-tap again to return.
- Touch: fader supports drag, tap-to-nudge on the scale (coarse step), and plus/minus fine buttons next to the thumb, so people who cannot drag precisely can still set a value.

### 7.4 Screen reader in this view

Reading order is strip by strip (the compact presentation, spec 8.2): one element per strip with name, level, mute state, and custom actions. The control panel is a heading with its own rotor stops. A user can switch the view between "Traditional" and "Compact" at any time with state preserved. Visual position never changes reading order.

## 8. The existing UI as a layout

The current sidebar and list UI becomes the built-in layout "Compact list" (reading-order first, one strip per row). No behaviour changes. It is the default for people who turn on VoiceOver or Switch Control and have not chosen otherwise. Built-in layouts at first release:

1. Compact list (the current UI)
2. Traditional faders (section 7)
3. Focus (one channel, everything, very large)
4. Sends on fader (spec 9.4)
5. Scenes and cues (big buttons)
6. HUD (section 9.4)

## 9. Hardware mapping and the HUD

### 9.1 Mapping file

Surface mapping files extend spec 10. A mapping binds hardware controls to layout items or directly to parameters, per layer.

```json
{
  "version": 1,
  "id": "nano-mix",
  "surface": "icon-nano",
  "layers": [
    { "id": "inputs", "name": "Inputs", "bindings": [
      { "control": "fader1", "target": { "item": "strip.selected.fader" } },
      { "control": "enc1", "target": { "param": "x32-main:ch/{selected}/gain" }, "step": "fine" },
      { "control": "mute1", "target": { "item": "strip.selected.mute" } }
    ] }
  ],
  "feedback": [
    { "control": "mute1", "when": { "param": "x32-main:ch/{selected}/mute", "op": "==", "value": true }, "led": "on" }
  ]
}
```

- A binding targets either a parameter or a layout item. Targeting an item means "whatever that control is bound to right now", so the surface follows bank, selection and mode with no extra work.
- Templates like {selected}, {bank_offset} and {mode} resolve in the core.
- Layers, banks, modifiers, preview-on-touch and echo suppression are exactly spec 10.5. This file only adds item targets, feedback rules (conditions as in section 5), and device-agnostic surface names.
- Any input can run any action: a button can change theme, switch view, set a mode or run a macro.

### 9.2 Adapting to what is happening

Because mapping rules use the same conditions as layout rules, a surface can adapt: "when mode is show, the big knob controls monitor level; in setup it controls gain". Independent of the iPad, or synced.

### 9.3 Sync with the iPad's screen

Per surface, a sync setting:

- independent: the surface has its own bank and layer; the iPad has its own view.
- mirror surface: the iPad follows the surface (selected channel, bank, layer).
- mirror screen: the surface follows the iPad.
- both: two-way, with the last mover winning and an announcement of who moved ("Surface moved to channel 12").

### 9.4 HUD mode

A built-in layout that shows what the surface is doing: current layer, bank, the 8 channel names and levels under the faders, touched control and its value in a huge readout, and a "where am I" line. It uses indicator and bigmeter modules and is driven only by surface state and parameters. It can run on a second iPad, the same iPad in a split view, or the web client on a wall display. It can also run without any hardware, as a status board.

## 10. Themes

### 10.1 Theme file

```json
{
  "version": 1,
  "id": "high-contrast-yellow",
  "name": "High contrast, yellow on black",
  "extends": "base",
  "appearance": "dark",
  "colors": {
    "surface": "#000000", "surface.alt": "#141414", "text": "#FFFF00", "text.muted": "#FFFFFF",
    "accent": "#00FFFF", "danger": "#FF5050", "ok": "#00FF00", "warn": "#FFA500", "outline": "#FFFFFF"
  },
  "type": { "family": "system", "scale": 1.4, "weight": "bold", "min_size": 20 },
  "shape": { "outline_width": 3, "radius": 6, "min_touch": 56, "spacing": 12 },
  "motion": { "animations": false, "meter_smoothing": "off" },
  "contrast": { "min_ratio": 7.0 },
  "kinds": { "fader": { "thumb_size": "large" }, "toggle": { "on_pattern": "solid", "off_pattern": "outline" } }
}
```

- Tokens are semantic. A theme can only set colours, type, shape, motion and per-kind defaults. It cannot move controls or change behaviour (layouts do that).
- "extends" gives inheritance. A user theme is usually "extends high-contrast-yellow, change accent".
- Every theme declares a contrast target (4.5, 7.0). The app computes and shows the actual worst ratio for text and for control parts.
- State patterns: every on/off or alert state has a non-colour cue (fill pattern, icon, text).

### 10.2 Built-in themes (first set)

1. System (follows iOS light and dark and accessibility settings)
2. High contrast dark (white on black)
3. High contrast light (black on white)
4. High contrast yellow on black
5. Light sensitive (dim, low-glare warm dark, no pure white, muted accent, no flashing)
6. Large print (type scale 1.6 plus extra spacing)
7. Colour blind safe (colour pairs chosen to be distinguishable under the common colour-vision types, plus patterns)
8. Stage (very dark red-only palette, to save night vision at a gig)
9. Daylight (high-brightness outdoor, max contrast)
10. Calm (low saturation, reduced motion)

All must pass the checks in the test plan (section 12). Users add their own by copying one.

### 10.3 Per-person, per-device, per-situation

Theme choice resolves in this order: rule set_theme, layout's theme, client's chosen theme, user's chosen theme, global default, "System". So a blind-and-sighted shared setup works: each person's device uses their own theme without changing the panel.

## 11. Screen reader first: hard rules

1. Reading order is defined by the panel, not the layout. Visual position, size and overlap never change it. A layout may offer "reading order" overrides only when the user turns that on.
2. Every item has a spoken label, value and hint, from the panel or auto-generated from the binding. The layout editor refuses an item with no label.
3. Hidden items (rules, modes) are removed from the accessibility tree, not just invisible. Items that appear speak a polite announcement only if a rule asks.
4. Colour never carries state alone. Every colour state has a word or pattern and a spoken value.
5. All styling edits, layout edits and rule edits are list based (spec 9.2): add, remove, rename, move, change a field. Visual drag layout is an extra, never the only way.
6. A dashboard that is large (many modules) still has a compact reading mode: headings per region, one stop per strip, jump to region from the rotor.
7. Large indicator modules expose their value as a single accessible element with the state word first ("Main level, minus 6 dB, OK").
8. Animations respect Reduce Motion and the theme's motion settings. Flashing is capped at three per second, and off in the light sensitive theme.
9. Preview and test mode (spec 9.2) apply to rules and mappings: "Test rules" speaks what each rule would do for a chosen input.
10. Validation errors in layout, theme, rule and mapping files are speakable messages with the file, path and fix ("layouts/mine.json, view main, item 3: unknown colour token accent2. Known tokens are ...").

## 12. Editing, with no code and with code

- App editor: lists of views, regions, items, rules, themes. Every property is a labelled field. Pick-from-list for tokens, kinds and targets. Live preview beside or below the list. Undo and redo for every edit (spec 9.2).
- Start from a preset: duplicate a built-in layout, theme or mapping, then change fields. Presets for each control kind, for each surface, and for "small stage", "church", "podcast", "home".
- Learn mode: touch a surface control and the app selects (or creates) the binding; announce what was learned.
- Text editing: every file is plain JSON. The app has a raw view with validation. The server reloads on file change (spec 16) and speaks validation errors.
- AI editing: JSON Schemas plus a short "authoring guide" document and examples ship in the repo, so an AI can write a layout from a description ("8 faders, big, yellow on black, with a clip lamp") and the result validates.
- Import and export: a layout, theme or mapping is one file. Sharing is copy a file. A bundle can hold layout, theme and mapping with a manifest. No code runs from a shared file: files are data only, so opening one is safe.
- Extensibility: formulas (5.1) cover derived values. If a person needs more, a driver or a custom control kind is a Rust or WASM plugin, which is out of scope for v1.

## 13. Build order proposal

Each step is shippable and leaves the app working. Steps 1 to 4 are the early wins.

1. Style and theme engine in the core: theme tokens, style cascade, schemas, built-in themes, contrast checker, and rendering in the existing iPad UI (so the current UI gets themes and per-control style first). No layout changes yet.
2. Layout model and traditional fader view: layout schema, views and regions, the repeat and paging mechanism, strip, fader, meter and control panel items, plus the Compact list as a layout. Renders on iPad (SwiftUI) and the web client.
3. Channel strip parameters in the top panel: placed once the other thread lands gain, EQ, comp and gate.
4. Indicator and bigmeter modules, and state rules for styling.
5. Rules and modes: condition and action engine in the core, local device, mode selector, formulas.
6. Editor: list-based layout, style, theme and rule editing in the app, with live preview and learn mode.
7. Surface mapping files, item targets, feedback rules, sync modes, HUD layout. App-side CoreMIDI for direct mode comes in here.
8. Per device, mode, screen and client scopes; bundles; sharing; authoring guide for AI; more built-in themes and layouts.

Cross-cutting at every step: screen reader tests (UI tests and Xcode audits, as today), contrast checks for every built-in theme, schema validation fixtures in cargo test, and a note in the decision log.

## 14. Open questions

1. How many faders should be on screen at once in the traditional view: 8 (default proposed), 16, or other? Should it change with landscape and portrait?
2. What goes in the control panel at the top first: the selected channel's gain, EQ and comp (proposed), or scenes and mute groups, or both?
3. What is the name or link of the iOS keyboard project, so we can borrow its approach?
4. Which first: the traditional fader view, or the whole customization engine? The proposed order above gets the style and theme engine in the current UI first, then the traditional fader view, then the rest.
5. Is JSON fine for the files (matches spec 16, validated, AI-friendly), or would you prefer something with comments, like JSON5 or YAML? YAML is indentation sensitive, which is harder to edit by ear.
6. Does the traditional view need landscape only on iPad, or phone too?
7. How strict should contrast enforcement be: warn only (proposed), or block styles that fail?
8. Which devices matter most first for the dashboard beyond the X32: Home Assistant lights, Companion, MIDI?

## 15. Not in this design

Free-form scripting or code in layouts, remote code or plugin download, per-pixel drawing and animation authoring, cloud sharing of layouts, and full parametric EQ graph editing (later, as its own control kind).
