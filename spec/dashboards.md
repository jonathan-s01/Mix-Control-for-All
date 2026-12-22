# Dashboards: a no-code UI designer for any device (design v0.2)

Status: design. Step 1 (themes, styles, the layout model and its checks) is being built in the crate sb-ui. The rest is not built. This extends spec sections 8, 9, 10 and 16. Where they disagree, the spec wins until a decision log entry says otherwise. Config files are JSON (spec 16, which settled it); every object may carry a "note" string for comments.

## 1. What this is

Jonathan's goal, in short: a person with little technical knowledge can connect a DSP (or lights, Home Assistant, MIDI, anything with a driver), build a few screens for different modes, map controls on them to the devices and to physical hardware, and stick the result on a wall for everyone to use. Someone else can rebuild any standard mixer app, or invent their own. Experts can go further with code. All of it is 110% accessible.

So the dashboard is a UI designer with a fixed palette of real controls (faders, knobs, buttons, switches, displays, indicators, sideways faders, EQ graphs and more). Nothing in it is tied to one way of working: the X32 fader view is just one dashboard that ships in the box.

Inspiration taken from the accessible iOS keyboard project (Jonathan's own): partial styles that fall through to defaults; ordered selector rules ("all", row, column, alternating, category, named keys) where the newest rule wins; every colour pair checked and described in words ("Contrast 5.2 to 1, readable, but harder than it needs to be", goal 7); starter themes; backup and share files; a try-it screen. All carried into sections 4, 9 and 10.

## 2. The model

```
Dashboard (one file, or a folder bundle)
  devices used, variables, themes, components (reusable), screens, mappings
  Screen        one display configuration: "FOH iPad", "Lobby wall panel", "HUD for Nano"
    View        a page of a screen: "Mix", "Setup", "Scenes". Screens switch views by tabs, rules or buttons
      Node      the tree: containers hold nodes, leaves are components
```

- A screen is bound to the clients that show it (an iPad, the web client on a wall tablet, a phone) or is chosen at launch. One dashboard can serve several screens at once, each with its own views, and they share variables if asked.
- Views can be shown together: a view may contain other views as regions (a persistent top bar over changing pages, a side panel that depends on what is selected in the main area).
- The tree order of nodes is the reading order for screen readers. Where things are drawn is a separate property and never changes reading order (section 12).

The existing sb-panel panel (spec 9) stays for auto-panels, templates and the list editor. A panel converts to a one-view dashboard on demand ("copy to dashboard"), and a dashboard control keeps the same binding model (targets, range limits, step, macros) as a panel control.

## 3. Layout: any arrangement, mixed freely

Container kinds (all nestable, any mix on one screen):

| Container | Arranges children |
|---|---|
| stack | in a row or a column, with gaps, grow/shrink weights |
| grid | columns and rows, spans, per-cell alignment |
| flow | wraps to the next line (a bank of however many fit) |
| canvas | free positions and sizes, snapped to a grid or exact (for faithfully rebuilt mixer apps and wall panels) |
| scroll | scrolls horizontally, vertically or both; may pin a header row or column |
| pager | pages with swipe, dots and a spoken "page 2 of 4" |
| tabs | a tab bar over one visible child at a time |
| layer | overlays stacked (a popup, a HUD over a mix) |
| group | a labelled group; a heading and a rotor stop for screen readers |

- Sizes: small, medium, large, huge, fill, a fraction, or exact points; per node. So "4 medium faders, 1 large, 5 small, some scrolling, some fixed" is one scroll container with some children, and one stack with others. A standard 8-per-page fader view is a pager with a grid of 8.
- Size classes: a view can carry alternatives for compact (phone), regular (iPad) and large (wall). Everything works on every platform (iPad, iPhone, web client).
- Repeat: a node can repeat over a group (all inputs, channels 1 to 32, every fixture, every light in a room), with a filter, an order, and a page size or scrolling. A repeat is how one entry makes a whole fader bank.
- Dynamic content: any property (a target, a size, a colour, visibility) can be a plain value or an expression over variables (section 6). "The strip on the right shows whatever channel is selected on the left" is one expression, `{sel.channel}`.

## 4. Components (the fixed palette)

Each is implemented once in the core (behaviour, step logic, speech, value entry) and drawn natively on each platform. Each has parts that styles can target.

| Component | Notes |
|---|---|
| fader | vertical or horizontal (sideways), scale with ticks, optional dB or any unit; fine and coarse steps |
| knob | rotary (or stepped), centre detent option |
| button, toggle, switch | momentary, latching, confirm-before, macro; any state words |
| selector | segmented bar, dropdown or radio list for an enum (mode, bank, scene) |
| number/text display | large readout with unit and live value, fits to the cell |
| indicator | large tile, bar, circle or banner showing a colour, number or word driven by rules |
| meter | bar, peak hold, clip lamp with a word; horizontal or vertical |
| eq graph | parametric curve with draggable band nodes AND a list of bands for screen reader and exact entry; also usable read-only |
| dynamics curve | compressor or gate transfer curve plus gain reduction |
| xy pad | two parameters at once, with a spoken position and exact entry |
| scene list, cue list | recall with confirmation |
| strip | a compound: name, colour, pan, mute, solo, fader, meter (parts can be hidden or restyled) |
| label, image, icon, clock | static or live text, pictures, time |
| spacer, divider | layout aids; ignored by screen readers |
| web/embed | later: a read-only web page or video tile |

Every numeric component accepts a typed exact value (spec 8.3), and every component exposes custom actions to VoiceOver (fine, coarse, set exact, speak value, reset).

### Extensibility, in three rungs

1. Compose: a "component" file defines a reusable parameterised subtree (a "monitor strip", a "light dimmer with scene buttons"). Use it many times, share it. No code.
2. Rules and formulas: small safe expressions (section 6). No code, bounded time, evaluated by the core.
3. Code: a sandboxed plugin (WASM) can add a driver, a component kind or a formula function, declared in the dashboard with permissions. Opt-in, never loaded from an imported file silently. Designed now, built last.

## 5. Per-part styling

Every node has a partial "style" and falls back to its component default, then to the theme. Any property may be left out.

```json
"style": {
  "background": "surface.alt",
  "outline": { "color": "accent", "width": 3, "radius": 8 },
  "parts": { "thumb": { "color": "accent", "size": "large" }, "track": { "color": "text.muted" } },
  "text": { "size": "xl", "weight": "bold", "color": "text" },
  "size": "large"
}
```

- Colours: theme tokens (preferred) or "#RRGGBB" or "#RRGGBBAA".
- Parts per component are defined in the schema (fader: track, thumb, scale, label, value; strip: name, number, colour_bar, mute, solo, pan; and so on).
- Selector rules (from the keyboard project): a dashboard, screen, view or container holds an ordered list `styles: [{ "match": {...}, "style": {...} }]`. Matches: all, kind, tag (mute, solo, level, pan, eq, comp, gate, gain, light, scene), id, parent, row, column, alternating rows/columns, checkerboard, named set. Later rules win. In the editor, changing the same selection again updates the newest rule, so the newest change always shows and the list does not pile up.
- Cascade, lowest to highest: theme, component default, dashboard rules, screen rules, view rules, container rules, node style, state rules (section 6).
- Contrast: every text and control colour pair is measured. The app speaks a verdict in words (easy to read at 7:1 or more, readable but harder than needed at 4.5, hard to read at 3, very hard under that). Warnings never block. Each theme has a target ratio.

## 6. Variables, selection and rules

Everything dynamic is data.

### 6.1 Variables

- Parameters from any device (`x32-main:ch/01/fader`).
- Local variables on the built-in "local" device: `sel.channel` (selected channel), `mode`, `page`, anything the designer adds. Typed (number, text, choice, group member). Kept per client or shared by the server, as chosen.
- Surface state (layer, bank, modifier, touched control), time of day, device connected, current scene.
- Controls can write local variables too: a strip's name button sets `sel.channel`. That is how "selected somewhere else" works.

### 6.2 Expressions

A tiny, safe language: literals, variables, `+ - * /`, comparisons, `and or not`, `if(a,b,c)`, `min max clamp abs`, `in`, `format`, `fader_db`. No loops, no state, bounded size. Used for targets (`ch/{sel.channel}/mix/on`), visibility, size, colours and labels. Parsed and evaluated by the core, so every platform agrees.

### 6.3 Rules

```json
{ "when": "x32-main:main/st/meter > -3 for 200ms",
  "then": [{ "style": { "outline": { "color": "danger", "width": 6 } } }, { "announce": "Main clipping" }] }
```

Conditions use expressions plus `for` (hold time) and `cooldown`. Actions: set style, show, hide, enable, disable, swap a node, go to view or screen, set theme, set a variable, set a parameter, trigger, run a macro, announce, flash, haptic. Device-changing actions respect safety (spec 12) and can never bypass confirm mode. Rules attach to a node (state rules), a view, a screen or the dashboard. Rules never announce unless they say so, and speech goes through the announcement engine (spec 13).

### 6.4 Modes

A mode is just a choice variable with a selector bound to it, plus views, visibility or themes that depend on it. "Setup, Show, Soundcheck" or "Day, Evening, Night". Set by a button, a schedule, a rule, a hardware button or a Home Assistant state.

## 7. Any device, one model

Every driver exposes parameters (spec 5), so any component binds to any device: a fader to an X32 channel, a lamp brightness, an Art-Net channel, a Companion button, a Home Assistant thermostat, a MIDI CC. A control may bind to several parameters across devices (mixed state shown as "mixed"). Priority after the X32: Home Assistant, then MIDI, then Companion. Nothing in the dashboard model names a specific device type.

## 8. Hardware mapping and HUD

- A mapping file binds a surface's controls to components (follow whatever it is bound to now) or to parameters, per layer. Spec 10 (layers, banks, preview on touch, echo suppression) applies unchanged.
- Feedback rules use the same expressions: LEDs, motor positions and scribble text follow state.
- A mapping can drive layout variables (`sel.channel`, `mode`, `page`) and a layout can drive a surface (bank follows the page).
- Sync per surface: independent, surface leads the screen, screen leads the surface, or both (last mover wins, with an announcement).
- HUD: any screen can be a HUD (current layer, bank, strip names and levels under the faders, the touched control in a huge readout). It can run beside the mix, on a second iPad, or on a wall display.

## 9. Themes

A theme is semantic tokens (colours, type, shape, motion) plus per-component defaults. Themes extend other themes and can be shared as a file. Ten ship in the box: System, High contrast dark, High contrast light, Yellow on black, Light sensitive (warm dim, no pure white, no flashing), Large print, Colour blind safe (distinguishable pairs plus patterns), Stage (red only, to protect night vision), Daylight, Calm. Choice resolves from rule, screen, client, user, global default, System. Colour never carries state alone: every state has a word, icon or pattern.

## 10. Built-in dashboards

1. Compact list: the current UI, unchanged, reading order first. Default when a screen reader is on.
2. Traditional faders: a control panel across the top (the selected channel's gain, polarity, phantom, low cut, EQ with its graph, compressor and gate, then scenes and mute groups) over a fader bank. Everything is a node, so Jonathan can change counts, sizes, what scrolls and what is pinned. Default 8 per page; tall wide faders, large thumbs, readable scale, and a double-tap zoom into one big channel. The channel strip parameters come from the channel strip thread.
3. Focus: one channel, everything, large.
4. Sends on fader (spec 9.4).
5. Scenes and cues.
6. HUD.
7. Starter wall panels: room lights and scenes (Home Assistant), simple volume and source for a room (DSP), a "kiosk mixer" with 4 big faders.

## 11. Setting it up with no technical knowledge, and permanent installs

Wizard, all list based: add a device, pick what you want to control (rooms, mics, lights), pick a starting dashboard, give each screen a name, preview, try it (a test screen that speaks what would happen), install on the wall.

Kiosk mode for wall panels (replacing Crestron-style panels):
- A client locked to one screen, full screen, auto-start, reconnect, no exit without a PIN.
- Roles (spec 9.3): operator, viewer, admin. Edit needs admin and the PIN.
- Idle: return to a home view after a time, dim, wake on touch. Optional screen schedule.
- Large targets by default (minimum 56 pt), no gestures that need dexterity, single-tap everything important.
- Health: shows device connection state and a spoken "device offline" banner. Config is pushed from the server and reloads live.
- Same dashboard works from the web client, so a cheap tablet with a browser can be the wall panel.

## 12. 110% accessible: hard rules

1. Reading order is the tree order. Drawing position, size, layering and scrolling never change it. A screen reader user can switch any dashboard to the Compact list view and keep state.
2. Every component needs a spoken label. The designer refuses to save a dashboard with an unlabeled interactive node, and the check names the node and how to fix it.
3. Hidden nodes are removed from the accessibility tree, not only invisible. Pinned or scrolled-off items remain reachable.
4. Colour never carries state alone. Every colour state has a word, icon or pattern and a spoken value.
5. Everything in the designer is possible from a list: add, remove, rename, move, nest, set a property, set a binding, write a rule, pick a theme. The visual canvas is optional and never the only way. Undo and redo for every edit (spec 9.2), history survives restarts.
6. Large indicator modules speak the state first ("Main level, minus 6 dB, OK").
7. Motion respects Reduce Motion; flashing is capped at 3 per second and off in the light sensitive theme.
8. Test mode speaks what controls, rules and mappings would do.
9. Every file error is a speakable sentence with the file, the path and the fix.
10. Text never under 17 points, touch targets never under 44 points (56 in kiosk) unless the designer overrides it knowingly; flagged by the checker.

## 13. Files

JSON, with stable key order and versions (spec 16). A dashboard is one file or a folder: `dashboard.json`, `screens/`, `components/`, `themes/`, `mappings/`. Built-ins are read-only; "duplicate to edit". Import and export one item or a bundle; imported files are data only. Server reloads on change. Automatic backups before every apply. JSON Schemas live in spec/ui/ (planned) and every example in the repo is a test fixture. The Rust model in sb-ui is the source for the schema.

## 14. Build order

1. sb-ui core (now): the style model (partial styles, selector rules, tokens, cascade), themes and the ten built-ins, the contrast checker with spoken verdicts, the node tree model, expressions, and the checker (accessibility lint with speakable messages). Tests.
2. Render it: SwiftUI renderer for the node tree and styles; make the existing UI use themes and styles first; Compact list as a dashboard.
3. Traditional faders dashboard with the control panel on top, fader, knob, meter, strip, eq graph components (the channel strip thread supplies parameters).
4. Variables, selection, rules, modes, repeat, scroll, pager.
5. The editor: list-based designer plus preview and a canvas; undo/redo; learn mode; wizard.
6. Hardware mapping, feedback and HUD, sync modes; kiosk mode and the web client renderer.
7. Composition components, bundles and sharing, more components (sideways fader polish, xy, dynamics curve), plugin rung.

## 15. Open questions

Settled 2026-12-22: the web client gets resolved views from the server (decision log), not from sb-ui compiled to WebAssembly.

- Which screens matter first for Jonathan's own use? (Traditional faders is the plan.)
- Where is the line for the plugin rung: WASM only, or also a scripting language for rules?
- Do wall panels need an on-screen way to switch screens for other roles, or is that configured only by an admin?
