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
17. Mackie Control messages (spec 10.6), all taken from the commonly published Mackie Control Universal layout and not yet checked on any device: faders as pitch bend on channels 1 to 8 (master on 9), full scale 0 to 16383; fader touch as notes 104 to 111 (master 112); V-pots as controllers 16 to 23, bit 6 for direction; V-pot rings as controllers 48 to 55, single-dot values 1 to 11; strip buttons as notes 0 to 7 (record), 8 to 15 (solo), 16 to 23 (mute), 24 to 31 (select), 32 to 39 (V-pot press); bank 46 and 47, channel 48 and 49, flip 50, global view 51, shift 70; jog as controller 60; LEDs as note-on with velocity 127 or 0; LCD text as sysex F0 00 00 66 14 12, offset, ASCII, F7, seven characters per strip. Check each on the iCON Platform Nano with a MIDI monitor, in its Mackie Control mode, especially which buttons it has, whether its one fader is strip 1, and how its LCD maps. See sb-surface/src/profile.rs.
18. midir on Linux (ALSA), macOS (CoreMIDI) and Windows: port names, and that unplugging a surface ends the connection so it is found again when plugged back in. Tested only in CI builds, never with a device.

## Open, not used by code yet

- Fastest reliable bulk read, for example /node queries (spec 7.1).
- Maillot's X32 emulator availability (spec 7.5).
- uniffi-bindgen-cs maturity, tvOS Rust target, iPadOS 17 APIs, Companion APIs.

## Confirmed

None yet.
