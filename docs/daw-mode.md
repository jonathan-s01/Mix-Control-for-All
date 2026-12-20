# Using a mixer's DAW mode as a control surface

Many mixers, including the Behringer X32 and the Allen and Heath SQ, have a DAW remote mode. In that mode the mixer stops being a mixer for a moment and acts as a control surface for recording software, speaking the Mackie Control protocol over MIDI, usually through its USB port. Switchboard already speaks Mackie Control to surfaces, so a mixer in DAW mode is simply another surface. All you need is the mixer, a USB cable and a computer running the Switchboard server.

## What works today

- Switchboard sees the mixer's eight faders, their touch sensing, mute, solo, select and record buttons, the knobs, the bank and channel buttons and the transport keys.
- Switchboard can move the motorized faders, light the buttons and write text to the display.
- Describe mode works. Hold the preview button (shift in the example) and press a button, move a fader or turn a knob. Switchboard speaks what that control is bound to and changes nothing. Without a held preview button, moving a fader changes whatever it is bound to.
- A surface controls one device. The mixer's faders can drive lights, Home Assistant, Companion, a second mixer, or the software's own model. See spec/config/examples/mixer-as-daw-surface.json, which you can copy. Set the port setting to part of the name your computer shows for the mixer's MIDI port, and set the mixer to Mackie Control emulation in its DAW remote setup.

## What does not work

In DAW mode the mixer does not change its own mix. Its faders and mute buttons are sent to the computer instead, so moving a fader on a mixer in DAW mode does not change that mixer's output. That means this route cannot let the software run the same mixer with only a USB cable.

The routes that can control a mixer's own mix are these.

- X32 and M32: the network driver, over Ethernet or Wi-Fi. This is built.
- SQ: its MIDI protocol over USB, which uses NRPN messages for fader levels, mutes and pans. This needs only the mixer and a computer, but no driver exists yet. It is the best candidate if you want mixer control over a single USB cable.
- X32 over USB MIDI: the X32 only sends and receives a few things over MIDI, such as scene recall and its assignable buttons, so it is not a full control route.

## Not checked on real hardware

Nothing here has been tried with a real X32 or SQ. Which MIDI port name appears, whether the display text arrives in the Mackie sysex format, and how many strips each mixer reports are all guesses from the published Mackie Control protocol. See item 23 in spec/verify.md.
