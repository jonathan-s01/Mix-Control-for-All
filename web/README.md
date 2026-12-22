# Switchboard web client

Control the server from a web browser on a phone, tablet or computer, with nothing to install. The server sends the page itself, on the same address and port the apps use.

## Trying it

Start the server with the built-in fake console:

cargo run -p sb-server -- --mock

It prints an address to open, and a 6-digit pairing code when a new browser connects. On the same computer, open http://localhost:8650. On a phone or iPad on the same network, use the address the server prints, or the computer's IP address followed by :8650.

The first device ever paired becomes the admin; later ones are operators. The browser remembers the pairing.

The page uses plain http, so use it only on a network you trust, as with the apps.

## What works

- Pairing, reconnecting by itself, and staying paired.
- A page for each part of the console: inputs, aux and FX, buses, matrix, main, DCAs, mute groups, scenes, and the sends to each bus.
- Each strip's fader, mute, solo, pan, meter on demand, name, colour and sends.
- Typing an exact value, for example -6, off, L30 or centre.
- A question before anything dangerous, such as muting the main mix or recalling a scene.
- Other devices, such as Home Assistant and lighting, as a plain list of controls.
- Announcements through the screen reader, or aloud with the browser's own voice.
- A choice of full strips, or compact strips with one slider per channel.
- Dashboards: the built-in layouts (traditional faders, focus, sends on fader, scenes, surface HUD) and any dashboard file in the server's dashboards folder, with the same themes as the iPad app (high contrast, yellow on black, light sensitive and more), selected channel and bank controls, and rules. The server works out each view, so changes to a layout take a moment to show. Open them from Dashboards in the navigation. Admins can make a copy of a dashboard and edit it from lists and forms (including its name and style rules for the items inside a container), with undo, redo and a spoken result for every change. Kiosk mode (Settings, Kiosk mode setup) turns a browser into a wall panel. Snapshots (save the settings of all devices together, hear what recalling one would change, recall it; the main mix mute and other confirm-first settings are never changed by a recall) and a guided setup for control surfaces open from the Devices screen. EQ, compressor and gate settings are drawn as graphs: each graph is one slider whose keys move the chosen band, it has a spoken summary, and every band and setting also has ordinary controls. Not in the web client: a drag canvas, and hardware mapping.

## Review checklist

This is for listening to it with VoiceOver. Nothing here touches a real console: use the fake one. Note anything that is wrong, slow to reach, or says too much or too little.

### On the Mac, in Safari

Turn VoiceOver on with Command F5. VO means Control and Option together.

1. Open http://localhost:8650. Listen for: "Pair with the server", heading level 1.
2. Type 12 in the pairing code box and press Return. Listen for: "The code has 6 digits."
3. Type the code the server printed. Listen for: "Devices", heading level 1.
4. Open the console, then Inputs. Each time, focus should land on the new page's heading.
5. Press VO Command H to go from channel to channel by heading. Each heading should give the name, then the number.
6. Go to the first channel's level slider. Listen for: its name, then its level, such as "minus 6 dB".
7. Press Tab so the keyboard is on the slider, then the arrow keys for small steps and Page Up and Page Down for large ones. Listen for: only the new value, with no lag.
8. Press Return on the slider. Type loud and press Return. Listen for: "Enter a level from off to plus 10 dB." Then type -12 and press Return. Focus should return to the slider.
9. Use the Mute button. Listen for: the button saying it is pressed or selected. Check that the slider's value now ends in "muted".
10. Press the Meter button. After about a second, listen for: the name, then "peak" and a level.
11. Open Main and press Mute. Listen for: "Are you sure?" and the question. Focus should be on Cancel. Press Escape.
12. Open Scenes and recall one. Listen for: the question, then "done".
13. Open Settings and turn on Compact strips. Go back to Inputs. Each channel should now be one slider. With the keyboard on a slider, try M, S, L, R, V, J and K. Quick Nav must be off for these keys to arrive: press the left and right arrows together to switch it.
14. Stop the server with Control C. Listen for: "Not connected to the server. Trying again." Start it again. Listen for: "Connected to the server again." Focus should still be where it was.
15. Open Messages. It should list what was announced, newest first.

### On the iPad or iPhone, in Safari

1. Open the address the server prints and pair. The number keyboard should appear for the code.
2. Swipe right through one channel on Inputs. Is the order right: heading, level down, level, level up, type a value, mute, solo, meter, pan?
3. On a level slider, swipe up and down with one finger. Safari moves a slider by its own step, about a tenth of the whole range, so this is coarser than in the app. Are the Level down and Level up buttons beside it good enough?
4. Set the rotor to Headings and move by channel. Then try compact strips in Settings. Which do you prefer on a touch screen?
5. Turn on larger text in Safari's page menu. Nothing should be cut off.
6. Lock the iPad for a minute and unlock it. It should reconnect by itself.

### Compared with the iPad app

1. Does anything have a different name in the app and on the web?
2. Which values or words do you wish were shorter?
3. Is anything missing here that you would need during a show?

## Tests

Unit tests need only Node 22 or later. They include the cases in spec/vectors/values.json, which the Rust core writes, so a value is spoken and typed the same way here as in the apps:

cd web && npm test

Browser tests start the server with the fake console, use the page by keyboard and by its accessible names, and run axe-core on every kind of screen, in light and dark, at computer and phone sizes:

cd web && npm ci && npx playwright install chromium && npm run test:browser

These are the only uses of npm. The page itself has no dependencies and no build step. Its files are built into the server, so run the server again after changing one. A new file must also be added to the list in core/crates/sb-server/src/web.rs.

## What is not tested

- A person listening with a real screen reader. The automatic checks find missing names and poor contrast, not whether it is pleasant to use. The checklist above is for that.
- Safari and Firefox. The automatic tests use Chromium.
- A real console.

## What is left

- Custom panels, and editing them.
- Locking and unlocking, undo and redo, where-am-I, and learning a control. The server supports them; the page has no buttons for them yet.
- Moving meters on screen. Meters are spoken on demand only.
- https. Browsers on a local network have no simple way to trust the server.
- Installing the page as an app and waking the screen, which both need https.

## Files

- index.html and style.css are the page.
- js/client.js speaks the sync protocol.
- js/values.js speaks, reads and steps values.
- js/pages.js decides which pages and strips a device has.
- js/controls.js builds sliders, buttons and dialogs.
- js/announcer.js speaks messages.
- js/main.js ties them together.
