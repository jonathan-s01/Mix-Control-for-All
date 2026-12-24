# Writing Switchboard mapping files with an AI

A mapping file says what each control on a hardware control surface does: a Mackie style surface, a Stream Deck, or similar. It is plain text, one idea per line. This guide is for an AI assistant that has been asked to write one from a plain-language description. A person can read it too. It works like the layout guide in docs/ai-layouts, and the same checking and paste-back loop applies.

Give the AI this file, the two examples in the examples folder, and the parameter list for the device the surface will control (in the iPad app: Add a layout, then Copy parameter list for an AI; on a computer: sb params). Then describe what you want, in words such as "faders move the first 8 channels, the select buttons choose a channel, and the bank buttons move by 8".

## Rules for the AI

- Output the mapping file text and nothing else. No explanation inside the file. Lines that start with # are comments and are allowed.
- Use only the words in this guide. A line that starts with a word not listed here is an error.
- Use only control names from the list below. If the person names a control by its printed label, ask what it does instead, and match it by function.
- Use only parameter paths from the parameter list the person gives you. Never invent a path. If you have no list, ask for one.
- Describe controls by function, never by looks or print.

## Lines before the first layer

- surface ID: a short id in lowercase letters, digits and hyphens. Required.
- name TEXT: the spoken name of the surface.
- device ID: the device the surface controls, such as x32-main. Required.
- port TEXT: part of the MIDI port name, if more than one surface is plugged in.
- profile mackie strips=N: a Mackie Control style surface with N strips. Other settings: touch=yes or no, master=yes or no.
- profile streamdeck columns=N rows=N knobs=N: a Stream Deck.
- announcer all, server, client ID, or user ID: who hears speech from the surface.
- preview CONTROL: hold this control to hear what a control does without doing it.
- publish NAME and follow NAME: share the selected channel with other screens, or follow it.
- bank COUNT NOUN: for example bank 32 channel. How many strips there are to bank through.
- feedback CONTROL led CONDITION, or feedback CONTROL text WORDS: lights and displays, optionally followed by when CONDITION.

## Layers and bindings

A layer is a set of bindings that is active together. Start one with: layer ID. Add base for the layer that is always on, or momentary or latching together with key=CONTROL for a layer that another control switches on. Under it, name TEXT gives it a spoken name, and bank COUNT NOUN sets its own bank.

A binding line is: CONTROL -> ACTION, with two optional endings: strip=N, and when CONDITION.

The actions:

- param PATH: the control sets that parameter. A fader sets a level, a button toggles it.
- speak PATH: the control speaks that parameter's value.
- component ID: the control operates a node of the current layout by its id.
- setvar NAME VALUE: sets a variable, for example setvar sel.channel ${n}.
- bank NUMBER: moves the bank by that many channels, for example bank -8 or bank 8.
- whereami: speaks where the surface is now.

In a CONTROL name, a star at the end means every control of that kind: fader* is every fader. In a path or value, ${n} is the strip's number, and ${nn} is the same number with two digits. So fader* -> param ch/${nn}/fader makes fader 3 control ch/03/fader. A condition uses braces for variables, for example when {mode} == "show".

## Control names

Mackie style surface: fader1 to faderN, vpot1 to vpotN (the knob above each fader), vpot_press1 and so on (pressing that knob), rec1 (record arm), solo1, mute1, select1, and master (the master fader). Also these single controls: assign_track, assign_send, assign_pan, assign_plugin, assign_eq, assign_instrument, bank_left, bank_right, channel_left, channel_right, flip, global, name_value, smpte_beats, f1 to f8, shift, option, control, alt, read, write, trim, touch, latch, group, save, undo, cancel, enter, marker, nudge, cycle, drop, replace, click, solo_global, rewind, forward, stop, play, record, up, down, left, right, zoom, scrub, user_a, user_b and jog.

Stream Deck: key1 to keyN, counted left to right then top to bottom, knob1 to knobN, and knob_press1 to knob_pressN.

Other surfaces use their own names. If the person's surface is not one of these, ask them to run the surface setup in the app or to give you the control names.

## Examples

- examples/mackie-8-strips.map: eight strips, with faders, mutes, solos, pans, channel selection and bank buttons.
- examples/streamdeck-scenes.map: a Stream Deck whose keys mute channels.
- spec/mappings/nano-follow-mode.map: a layer that depends on a variable, and publish and follow.

The examples are tested with the code, so they stay valid.

## Checking and fixing

Check a file with: sb check-mapping FILE. It reports every syntax mistake with its line number, in plain sentences. It also warns, without rejecting the file, about a control name the surface does not have (with the closest real one) and, where the device's parameters are known, about a path that does not exist. Paste the whole report back to the AI and ask for a corrected file. Fix every item, and send the whole corrected file, not a patch.

## Getting the file into the iPad app

The app keeps mappings as plain .map files in Documents/Mappings, which appear in the Files app. Save the text there with a name ending in .map. The Surface mappings screen opens them and shows any problems. There is no paste step for mappings yet.
