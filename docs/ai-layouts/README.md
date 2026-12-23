# Writing Switchboard layouts with an AI

This guide is for an AI assistant (Claude or any other) that has been asked to write a Switchboard layout from a plain-language description. A person can also read it. Give the AI this file, the file spec/ui/dashboard.schema.json, and the three example files in the examples folder next to this guide. Then describe the layout you want.

Switchboard has no AI inside it. The AI works outside the app. You paste or open the file it writes, Switchboard checks it, and you edit the result in the app's layout editor.

## What to ask the AI, and what to do with the answer

1. Give the AI this guide, the schema, and the examples. Also give it the parameter list for your device: in the iPad app use Copy parameter list, or on a computer run: sb params (while connected). The list names every control the device offers, so the AI never has to guess a path.
2. Describe the layout in plain words. Say which mixer or device, which channels, how big the controls should be, and which theme or contrast you need.
3. Ask for one complete JSON file and nothing else around it, with no explanation inside the file.
4. In the iPad app, copy the JSON and use Paste layout, or save it as a .json file and use Import. On a computer you can run: sb check-layout FILE
5. If Switchboard reports errors, use Copy errors, paste them back to the AI, and ask it to send the whole corrected file.

## Rules for the AI

- Output one JSON object and nothing else. No comments, no trailing commas, no text before or after it. Do not wrap it in anything the person has to remove if you can avoid it.
- Use only fields and values that appear in the schema. Unknown fields are errors.
- Set "version" to 1. Give the layout a short lowercase "id" with hyphens, and a spoken "name".
- Every node has a unique "id" within the file. Lowercase letters, digits and hyphens.
- The order of "children" is the reading order for a screen reader. Put things in the order a person should hear them: left to right, then top to bottom, or the order they say.
- Every control a person uses (fader, knob, button, toggle, selector, and so on) needs a "label" that says what it does in plain words, such as "Lead vocal level" or "Lead vocal mute". Do not label by position or by what is printed on hardware.
- Make touch targets big. Use size "large" or "huge" for controls unless the person asks for small ones. Do not go below 44 points.
- Prefer built-in themes for contrast. Theme ids: system-dark, high-contrast-dark, high-contrast-light, yellow-on-black, light-sensitive, large-print, colour-blind-safe, stage, daylight, calm. If the person says they need high contrast, use high-contrast-dark or high-contrast-light. If they are sensitive to light, use light-sensitive. Do not invent hex colours unless asked.
- Never invent parameter paths. Use only paths from the parameter list, or from the examples when the device is an X32. If you have no list, ask the person to copy it from the app (Copy parameter list) or from sb params.
- If a request cannot be done with what is in the schema, say so in your reply instead of guessing a field.

## The shape of a file

A layout has screens. A screen has views, which are pages. A view has one root node, and nodes can hold other nodes.

- Top level: version, id, name, theme (optional), variables (optional), screens, note (optional).
- Screen: id, name, views.
- View: id, title (spoken on arrival), root.
- Node: id, kind, label, bind, size, props, children, and a few optional extras.

Container kinds arrange children: stack, grid, flow, canvas, scroll, pager, tabs, layer, group. A stack takes the prop "direction" with the value "row" or "column". A grid takes "columns" and "rows". A group is a labelled group, which screen readers announce as a heading, so use one per channel strip or section.

Control and display kinds: fader, knob, button, toggle, selector, display, indicator, meter, eq_graph, dynamics_curve, xy_pad, scene_list, strip, label, image, spacer, divider.

Sizes: small, medium, large, huge, fill, or a number of points.

## Binding a control to a parameter

A control's "bind" has "targets", a list of parameter ids. A parameter id is a device id, a colon, then a path, such as x32-main:ch/01/fader.

Use only paths from the parameter list the person gives you. The list has one line per kind of parameter. Where a path has braces, such as ch/{01-32}/fader, pick one number from the range, with the same number of digits, to get a real path like ch/05/fader. Each line says what the parameter is (level, toggle, choice, number, text), its unit and range, and what true and false mean for a toggle. If you do not have the list, ask the person for it. Do not invent paths. The examples use the X32 family. Their paths work on an X32 but may not exist on other devices.

Several targets in one bind move together. A layout can repeat a node over a group, for example every input, and use a variable such as sel.channel for "the selected channel". The traditional-faders example shows both. Copy its pattern rather than inventing one.

## Examples

- examples/vocal-monitor.json is the smallest useful layout: three channels with a fader and a mute each, plus the main level. Start from this shape for most requests.
- examples/scenes.json is one big scene list.
- examples/traditional-faders.json is a full mixer view with a repeated bank of eight strips and a selected-channel panel with EQ and dynamics.

All three pass the checker. They are generated and tested with the code, so they stay correct.

## Errors, and how to answer them

Switchboard's error text is written to be read aloud and pasted back to you. Each line says where the problem is and how to fix it. When you receive one:

- Fix every error, not only the first.
- Send the whole corrected file again, not a patch.
- Warnings do not stop the import. They are suggestions, such as a small touch target or low contrast. Fix them if you can without changing what the person asked for.
- If the error says the file could not be read, the JSON itself is malformed. Check commas, quotes and brackets, and remove any text outside the JSON object.

## What is not covered yet

- Hardware mapping files have the same approach but are not described here.
