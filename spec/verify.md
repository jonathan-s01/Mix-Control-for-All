# VERIFY items

Items the spec marks VERIFY, and assumptions the code makes, that must be checked against a real console or official documentation. When one is confirmed, say how, move it to the confirmed list, and note it in the decision log.

## Open, used by code now

1. X32 fader law segments and 1024-step quantizing (spec 7.2). Code: sb-driver-x32 fader_law.rs.
2. Every address in the v1 address map (spec 7.3). Code: sb-driver-x32 map.rs.
3. Matrix pan exists at /mtx/nn/mix/pan; main mono has no pan.
4. Solo addresses /-stat/solosw/NN with combined index: inputs 1 to 32, aux in 33 to 40, FX returns 41 to 48, buses 49 to 64, matrices 65 to 70, main stereo 71, main mono 72, DCAs 73 to 80.
5. Scene names at /-show/showfile/scene/NNN/name for 100 scenes, recall with /-action/goscene and an integer.
6. Channel colour values 0 to 15 and their names, including inverted colours.
7. Channel names are at most 12 characters.
8. Reply formats of /info (server version, name, model, firmware), /xinfo and /status.
9. The console does not echo a set back to its sender, but does send it to other /xremote subscribers.
10. Safe message rate. The default is 300 messages per second (spec 7.1 suggests 200 to 500).
11. Linked bus pairs and stereo sends (spec 7.3). Not handled yet: each bus is separate.
12. Stepping up from off lands on minus 60 dB (spec 8.4).
13. App store exception wording (spec 17).
14. mDNS advertising and discovery on a Raspberry Pi and on iPadOS (tested only on one Linux machine so far).
15. Server performance on a Raspberry Pi: the 100 ms change delivery was measured on one computer over loopback.
16. Meters (spec 7.4): the driver requests /meters with the string /meters/1, renews every 9 seconds, and reads a blob of a little-endian int32 count followed by little-endian floats, linear with 1.0 = 0 dBFS. It assumes 73 floats in this order: 32 channels, 8 aux ins, 8 FX returns, 16 buses, 6 matrices, main left, main right, main mono. Clipping is taken as -0.5 dBFS or above. Check all of this on a real console; the fake console uses the same assumptions, so the tests cannot catch a mistake here. See sb-driver-x32/src/map.rs (meter_layout).
17. Mackie Control on the iCON Platform Nano (spec 10.6). Checked on 2026-12-12 with Jonathan's Nano (port "PlatformNano V2.10") with a MIDI monitor: everything on channel 1; fader as pitch bend, full 0 to 16383, and the motor follows pitch bend sent to it; fader touch notes 104 and up; mute 16, solo 8, record arm 0, select 24 and up; knobs as controllers 16 to 23 in sign-magnitude; bank 46 and 47; transport 91 to 95; scrub 101; jog controller 60; the multi-buttons send the standard notes 50 to 90 depending on their layer; LEDs follow note-on; the LCD shows sysex text. The Nano behaves as 8 strips with one fader: its channel buttons send no notes of their own but select N plus a touch on fader N (and bank plus select at the edges), its 5-8 button switches the top knobs between strips 1 to 4 and 5 to 8 without sending anything, and its lock button sends nothing. Still to check: mute and solo in normal use with Lock off (the last live test logged neither), which knob the big knob is (it also sent controller 16), the arrow and zoom buttons (96 to 100), and the master button. See sb-surface/src/profile.rs.
18. midir on Linux (ALSA), macOS (CoreMIDI) and Windows: port names, and that unplugging a surface ends the connection so it is found again when plugged back in. Tested only in CI builds, never with a device.
19. Home Assistant (spec M7): the WebSocket messages (auth, get_states, subscribe_events, call_service and the services used) follow the documented API but were tested only against a fake. Check against a real Home Assistant, including how fast state_changed arrives after a call, and an encrypted connection (tls), both with a public certificate and with a home-made one in cert_file.
20. Art-Net and sACN packets (spec M7) were checked byte by byte against the published layouts in unit tests, not against a real node or a protocol analyser. Check with sACNView or a real node, including multicast on a Raspberry Pi.
21. Companion's HTTP remote control API (spec M8). Read from the documentation and source of Companion 5.1.4 (companion/lib/Service/HttpApi.ts), never tried against a running Companion: it is on by default on port 8000; a press answers 200, or 204 when there is no button at that place; 403 means the API is turned off; a variable that does not exist answers 404; versions without /api/connections answer 404 rather than refusing. Also check that HTTP/1.0 requests are accepted. The fake Companion in the tests makes the same assumptions. See sb-driver-companion.
22. Stream Deck (sb-server/src/deck_port.rs): written from the elgato-streamdeck library's documentation and tested only with a fake deck. Check on a real one: that it opens with the Elgato app closed, key order, pictures the right way up and not mirrored, knob direction and the screen above the knobs on a Plus, the delay between a press and its effect, and unplugging and plugging back in.
22. Web client (spec M9): tested in Chromium only, by accessible names, keyboard and axe-core. Check with VoiceOver in Safari on a Mac, an iPad and an iPhone, and with NVDA in Firefox or Chrome on Windows. web/README.md has a step by step list.
22. Companion's Satellite API (spec M8, driver companion_buttons). Read from the documentation and the main branch of Companion's source (companion/lib/Service/Satellite/SatelliteApi.ts and SatelliteTcp.ts), never tried against a running Companion: port 16622 is always open; ADD-SUB, SUB-STATE and SUB-PRESS need API 1.10 (Companion 4.3) and the Button Subscriptions API setting; text arrives as base64 and colours as #rrggbb; silence for 5 seconds ends the connection. Also check whether real labels hold formatting or emoji that should not be spoken.

23. Mixer DAW remote mode as a Mackie Control surface (docs/daw-mode.md). Written from the published protocol only. Check on a real X32 and SQ: the MIDI port name, that the console accepts our LCD and fader feedback, number of strips and whether the master fader is reported, and the SQ NRPN protocol for direct control over USB. Also unchecked: that the same X32 can be a surface over USB MIDI while the network driver controls it, and that the iPad sees the console as a MIDI device.

## Open, other mixers (mock-tested only; no real mixer of these kinds has been available)

X Air and Midas MR (sb-driver-x32, module xair; fake: sb-driver-mock xair). Written from Behringer's published "X AIR Remote Control Protocol" (UDP port 10024, /xremote with a 10 second timeout, /xinfo, /status, floats 0 to 1, ints as booleans) and the community address list. The published document does not list parameter addresses, so these are guesses to check on a real XR18, XR16 or XR12:

- XA1. Strip addresses: /ch/NN/mix/{fader,on,pan}, /ch/NN/config/{name,color}, /bus/N (one digit), /rtn/N, /rtn/aux, /fxsend/N, /lr, /dca/N/{fader,on,config/name,config/color}.
- XA2. Fader law. The code reuses the X32 law (0.75 is 0 dB, 1024 steps, up to plus 10 dB). Check the X Air law.
- XA3. Channel sends: /ch/NN/mix/01 to 06 are the buses and 07 to 10 the four FX sends, with /level and /on. On XR12 and XR16 check the FX send numbers.
- XA4. Counts: XR12 12 inputs and 2 buses, XR16 16 inputs and 4 buses, XR18 and MR18 16 inputs and 6 buses; 4 FX sends, 4 FX returns, 4 DCAs on all.
- XA5. Head amp /headamp/NN/gain (-12 to +60 dB linear) and /headamp/NN/phantom, and that input N reads head amp N.
- XA6. Mute groups at /config/mute/N (4 of them).
- XA7. Snapshots: recall with an integer sent to /-snap/load (1 to 64) and names at /-snap/NN/name. The published document shows these as /snap/, so the dash may be wrong.
- XA8. /xinfo reply: address, name, model, firmware, possibly each written as name=value (the driver strips the name= part). Whether the mixer answers /info at all (the driver does not ask it).
- XA9. Colour values 0 to 15 are the same as the X32. Name length is 12.
- XA10. Meters are not offered. Behringer's document says /meters takes a string such as /meters/1 and the reply is a blob of signed 16 bit values at 1/256 dB; the layout of each bank is not in the published document. Needs a real mixer.
- XA11. Channel strip sections (gate, compressor, EQ) and solo are not mapped.

Behringer WING (sb-driver-wing; fake: sb-driver-mock wing). Written from Behringer's "WING Remote Protocols" document (Patrick-Gilles Maillot, version 3.0.5; OSC chapter) and the property list shipped with the libwing project (firmware 3.0.x). Of all the added mixers this is the best documented, but it has never been tried on a real console:

- WG1. OSC on UDP 2223: a query is an address with no arguments; the reply is text, raw 0 to 1, real value (,sff or ,sfi), or just text for strings. /*S subscribes, lasts 10 seconds, events carry one value, sets are not echoed. The driver renews every 8 seconds and probes health with /?.
- WG2. /? reply "WING,address,name,model,serial,firmware" (the document's example shows a comma separated string). Model names ngc-full, wing-compact, wing-rack and so on.
- WG3. Strip addresses: /ch/N/{fdr,mute,pan,name,col} for 40 channels; the same for /aux (8), /bus (16), /main (4), /mtx (8); /dca/N/{fdr,mute,name,col} (16); /mgrp/N/mute (8). Sends /ch/N/send/M/{lvl,on} and /aux/N/send/M/{lvl,on} for buses 1 to 16.
- WG4. Fader values are dB, -144 means off; the model treats anything at or below -90 as off and sends -144. Maximum +10. The driver rounds to a tenth.
- WG5. Mute is 1 when muted. Colours are 1 to 12 with no names known, so they are spoken as "colour 3". Names are up to 16 characters.
- WG6. Scene stepping: set /$ctl/lib/$actionidx to 0, then /$ctl/lib/$action to GONEXT or GOPREV. Scene names and jumping to a scene by number are not read (the scene list is not in the OSC property list).
- WG7. Not mapped: meters (a separate native UDP channel), head amp gain and phantom (/io/in/LCL/N/g and vph, which depend on routing), channel strip sections, solo, bus sends to matrices and main sends.
- WG8. Full refresh speed: about 3000 single queries at 300 messages per second takes about 10 seconds. The document describes node requests that return many values at once; not used yet.
- WG9. Wildcard characters in addresses are reserved by the console and never used by the driver except /*S.

Allen and Heath SQ (sb-driver-allenheath; fake: sb-driver-mock sq). Written from Allen and Heath's "SQ MIDI Protocol" (Issue 5). It is an official document with full parameter tables, so the numbers are probably right, but the behaviour of a real console is unchecked:

- SQ1. Transport: MIDI over TCP to port 51325, sent as a raw byte stream. The driver reads with running status and skips sysex, active sensing and other bytes. Whether the console sends active sensing or anything unprompted is unknown; the driver asks for the LR mute every 2 seconds and calls the console lost after 6 seconds of silence.
- SQ2. MIDI channel: the driver uses channel 1 for the mixer. The console has a setting for this (Utility, General, MIDI); there is no config field for another channel yet.
- SQ3. Parameter numbers are computed from the regular reference tables: mutes at MSB 00 (inputs, groups, FX returns, LR, aux, FX sends, matrices), 02 (DCAs) and 04 (mute groups); levels at 40 (to LR and to aux) and 4F (masters, DCAs); pans at 50. A test checks the examples and table corners. Not mapped: input to FX sends, group to aux sends, assignments (on or off per send), matrix sends, aux pans.
- SQ4. The fader law is the document's "Linear Taper" (the console's default mode). The driver interpolates in dB between the 60 published points, so values between points may be slightly off. If someone switches the console to "Audio Taper" every fader value will be wrong; the driver cannot tell.
- SQ5. A get returns the same four control changes as a set. Mute is value 1 for muted. Whether the console also echoes a set to the sender is unknown; the driver copes either way.
- SQ6. The protocol has no names or colours. Strips are spoken as "Input 7", "Group 3", and so on. Names could come from the config file later.
- SQ7. Scene recall is a bank change then a program change; 300 scenes (blank scenes cannot be recalled). The document says the scene must exist.
- SQ8. Send rate 200 messages per second is a guess. The full refresh is about 900 gets.
- SQ9. Meters are not offered (the SQ sends them differently, if at all over MIDI). The Qu, Avantis, dLive, GLD and CQ families use the same transport with different tables and are not built.
- SC1. The Soundcraft Ui protocol is unofficial. Everything comes from the open source soundcraft-ui-connection package (version 4), not from Soundcraft documentation. It could change with a firmware update.
- SC2. The connection is a WebSocket to port 80 at path "/", text frames starting with 3::: and lines separated by newlines. Not confirmed on a real Ui12, Ui16 or Ui24R.
- SC3. Keep-alive is the line ALIVE once a second, and the mixer is treated as gone after 6 seconds of silence. Both are guesses from the package behaviour.
- SC4. On connecting the mixer sends its whole state. The driver builds the channel list from the keys it finds, so counts are never assumed. How long the dump takes, and whether it is ever split strangely, is unknown. The driver waits 400 ms of quiet.
- SC5. The fader law is a table of 471 points copied from the package. Faders are 0 to 1 on the wire. The driver maps them to the model range, with -90 as off.
- SC6. Mute groups are one number, mgmask, with group n as bit n minus 1. Setting one group changes the whole number, so two people changing different groups at the same moment could overwrite each other.
- SC7. Names are uppercase on the wire, at most 20 characters, and cannot contain the caret. The driver cleans names before sending. Real behaviour is unconfirmed.
- SC8. Meters, scenes and snapshots, headamp gain and phantom power, and effects are not offered. Meters on the Ui use a separate binary feed that is not decoded.
- SC9. The mixer model comes from the model key. The key name is from the package and is not confirmed on every model.
- DL1. The dLive driver follows the official dLive MIDI Over TCP Protocol V1.9. Nothing has been tried on a real dLive.
- DL2. Plain TCP on port 51325 is assumed to need no login. The document describes a TLS port 51327 with a user name and password, which is not built.
- DL3. The base MIDI channel (Utility, Control, MIDI) must match the driver setting, which defaults to 12 as in the document's example. The driver cannot discover it.
- DL4. The number of inputs, groups, auxes, matrices, mains and DCAs cannot be read over MIDI, so the driver exposes a fixed default layout. Only mono channels are mapped. Stereo groups, auxes and matrices are not.
- DL5. Faders have only 7 bits, about half a decibel a step. The table lists +5 dB as hex 74 and decimal 117, which disagree. The driver uses 117. Between -45 dB and minus infinity the shape is a guess.
- DL6. For send messages, the leading channel byte and the destination MIDI channel are assumed to be absolute MIDI channels, not offsets. The document is not explicit. Replies to send gets are assumed to use the same form as sets.
- DL7. Whether the console repeats our own sets back is unknown. The driver does not need it.
- DL8. The longest name is a guess (8 characters). The document gives no limit.
- DL9. Not built: colours, preamp gain, pad and 48V, EQ, high pass, main assign, DCA and mute group assignment. Meters are not offered.
- DL10. Scene numbers 1 to 500 use bank and program change as documented, but whether the console reports scene recalls made on its screen to the driver is not used.
- DL11. The Avantis uses a protocol of the same family, but its document could not be downloaded here, so no Avantis driver was built. The Qu document says TCP needs an active connection through Allen and Heath's MIDI Control application or a Bome box, so it is not built either.

## AES70 and generic drivers (2026-12-23)

- A70-1. The OCP.1 wire format (header, command, response, notification and keep alive layouts, big endian numbers, the OcaString character count, the 32 bit message size counting from after the sync byte) was written from the AES70.js reference implementation. Not compared with a device or the standard's own text. The protocol version field is sent as 1.
- A70-2. AES70 has no standard port. The default 65000 is a guess; the device announces its port by DNS-SD (_oca._tcp), which is not used.
- A70-3. Object discovery uses the root block (object 100) and GetActionObjectsRecursive (block method 3.6). Devices that do not implement it need the objects option.
- A70-4. Class IDs for gain (1.1.1.5), mute (1.1.1.2), polarity (1.1.1.3), switch (1.1.1.4), delay (1.1.1.7), the basic actuators (1.1.1.1.n) and sensors (1.1.2.x) are from AES70.js. Get and set are method 1 and 2 at the class's own level (4 or 5), and the main property is index 1.
- A70-5. Subscriptions use AddSubscription2 (subscription manager object 4, method 3.8) and fall back to AddSubscription (3.1) with a made up subscriber object number 1055. Property changes arrive as event 1.1 with the property ID, the new value and a change type, and only change type 1 (current value) is used.
- A70-6. Mute state 1 is muted and 2 is unmuted; polarity 2 is inverted. Delay times are assumed to be seconds on the wire and are shown in milliseconds. Gain is assumed to be decibels. A gain of minus infinity is shown as the bottom of the range.
- A70-7. The driver sends a keep alive of 5 seconds every 2 seconds. Real devices may want something else, or none.
- A70-8. Labels (Worker method 2.8) and roles (1.5) are used as spoken names.
- GN-1. All six generic drivers are tested only against small fake devices written in the tests (a UDP socket, a TCP server, an HTTP server, a WebSocket server and a minimal MQTT broker). Nothing was tried with a real device.
- GN-2. The MQTT client is the rumqttc library, at quality of service 0 (at most once). Retained messages are relied on to show current state at connect.
- GN-3. The HTTP client is hand written, sends one request per connection, and does not support HTTPS, redirects or compressed answers.
- GN-4. The shipped profiles (qlab, resolume, hyperdeck, shelly-gen2-switch, pjlink-projector, ptz-visca-tcp, tasmota-plug, shelly-gen1-relay) were checked against vendor documents and other published sources on 2026-12-23 (each file's notes name the source) but never tried on a device. Unconfirmed items were removed: REAPER (addresses not confirmed, profile deleted) and the Resolume master level. Resolume's port 7000 comes from a forum, not the manual. Every address, command and port must still be checked on the device before a show.
- GN-5. PJLink passwords are built (auth "pjlink": MD5 of the greeting's seed plus the password, put before every command). The digest matches the worked example in a projector manual (seed a572f60c, password "password"). The exact greeting text (PJLINK 0 for none, PJLINK 1 and a seed for a password, PJLINK ERRA for refused) was not read from the PJLink specification itself. Not tried on a projector. Projectors drop the link after about 30 seconds idle; the driver reconnects.
- GN-6. TLS (https, wss, MQTT over TLS) is tested only against home-made certificates on this computer. The device's name must match its certificate: the driver uses the device's address as given in the config as the name, so a device reached by IP needs a certificate for that IP, or a pinned certificate in cert_file. Not tried on a real device or broker. HTTP over an encrypted link that closes without the closing notice is accepted if the answer was complete.

## Open, not used by code yet

- Fastest reliable bulk read, for example /node queries (spec 7.1).
- Maillot's X32 emulator availability (spec 7.5).
- uniffi-bindgen-cs maturity, tvOS Rust target, iPadOS 17 APIs.

## Confirmed

None yet.
22. Channel strip (preamp, high-pass, gate, compressor, EQ), added 2026-12-15. Addresses and scales are from Maillot's unofficial document and have never been tried on a real console: trim /ch/NN/preamp/trim (linear, -18 to +18 dB); polarity /preamp/invert; high-pass /preamp/hpon and /preamp/hpf (log, 20 to 400 Hz); gate /gate/{on,thr,range,attack,hold,release} (thr linear -80 to 0 dB, range 3 to 60 dB, attack 0 to 120 ms, hold log 0.02 to 2000 ms, release log 5 to 4000 ms); compressor /dyn/{on,thr,ratio,knee,mgain,attack,hold,release,mix,auto} (thr -60 to 0 dB, ratio an index 0 to 11, knee 0 to 5, make-up gain 0 to 24 dB, mix 0 to 100 percent); EQ /eq/on and /eq/N/{type,f,g,q} (type an index 0 to 5 from low cut to high cut, f log 20 Hz to 20 kHz, g -15 to +15 dB, q log from 10 down to 0.3). Preamp gain and 48 volt phantom power use /headamp/NNN/gain (-12 to +60 dB) and /headamp/NNN/phantom, and the code assumes the default patch where input channel N reads local input N; with other routing the head amp index is different. Phantom power asks for confirmation. Only input channels have the full set; the code gives aux ins trim, polarity and 4 EQ bands, FX returns 4 EQ bands, and buses, matrices and main a compressor and 6 EQ bands. Whether those non-input strips really have all of these, and the exact wire scales, need a real console. The fake console uses the same assumptions. See sb-driver-x32/src/map.rs.

## Hardware protocol (sb-hardware, draft)

- Every wire detail is a draft with no real device: CBOR field names, four-byte big-endian length, 64 KiB limit, message set (hello, event, alive, feedback, identify, haptic). Revisit when the first block is built.
- Whether the control column keeps MIDI 2.0 Property Exchange as an alternative (spec 11) is still open.
- Heartbeat interval and timeout for blocks are unset; Liveness takes a timeout from the caller.
- Hardware devices pair like apps do: the server shows a 6-digit code, the device sends it back and keeps the token it gets, and sends the token in every later hello. The pairing messages (pair_required, pair, paired, refused) are a draft like the rest of the wire format. Real firmware must store the token safely. The listener still defaults to 127.0.0.1; a column on the network needs the address set, or the wizard answer for computers on the network.
- GN-7. OSC over TCP (osc_framing size or slip) is tested only against this project's own fake. Which framing a given device uses (QLab, X32-family and others) was not confirmed from their documents, so the built-in profiles do not turn it on.
- A70-9. AES70 now closes a connection that has been quiet for twice the timeout (at least 3 seconds) and does not answer a small question, so a hung device shows as lost. Tested against a fake that stops answering. Real devices may send their own keepalives; how a real one behaves was not seen.
- GN-8. On iOS, TLS without a cert_file uses the system's own trust check (rustls-platform-verifier), because iOS has no certificate files for the usual route. The iOS build of this was not compiled or tried; it must be built on the Mac and tried with a public https site.
- GN-9. PJLink with a password asks %1CLSS ? right after sign-in, so a wrong password fails the connection with a spoken reason, and after a later password change the link stays lost (retrying about every 30 seconds) without repeated "Reconnected" messages. Raw TCP links ask the system for keepalive probes (15 s idle, then every 5 s); WebSocket links are pinged every 5 s and dropped after 15 s of silence. The WebSocket silence rule and the keepalive probes were not tested (they take too long to wait for in a test); the PJLink flow was tested against fakes only.
