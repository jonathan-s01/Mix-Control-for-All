# Which mixers Switchboard can support

This is the research and ranking behind the mixer drivers after the X32. It was written on 2026-12-22 from the protocol documents named below. No real mixer of any kind except the owner's X32 target has been available, so every driver below is tested only against a fake mixer in sb-driver-mock, and every guess is listed in spec/verify.md. Read the ranking as a plan, not as a promise that a mixer works.

The ranking uses three questions. How open and how well documented is the control protocol? How much of the existing X32 driver carries over? How common is the mixer in the places Switchboard is meant for, such as churches, schools, small venues and touring rigs?

## The ranking

1. Behringer X Air and Midas MR (XR12, XR16, XR18, X18, MR12, MR18). Built. The protocol is the X32's OSC dialect on UDP port 10024. Behringer publishes a short remote control document (X AIR Remote Control Protocol) that covers transport, subscription, meters and snapshots; the full address list comes from Patrick-Gilles Maillot's community document. Almost all of the X32 driver carries over: the same keep-alive, rate limiting and fader law, with a different address map and /xinfo in place of /info. These are among the most common small mixers in the world. Driver: sb-driver-x32 module xair, with a fake in sb-driver-mock. Missing: meters (the published document gives a different blob format and does not list the bank layouts), channel strip sections and solo.

2. Behringer WING (WING, WING Compact, WING Rack). Built. The protocol is the best documented of the group: Behringer's WING Remote Protocols document (version 3.0.5, written by Patrick-Gilles Maillot) has a full OSC chapter on UDP port 2223, and the libwing project ships a machine readable list of about 78000 properties. Values come in real units, which makes the driver simpler than the X32 one. The transport carries over (UDP, subscription renewal, no echo of sets, coalesced sends); the address map is new. Driver: sb-driver-wing. Missing: meters (a separate native UDP channel), head amp gain and phantom (depend on routing), channel strip sections, solo, and scene names.

3. Allen and Heath SQ, Qu, Avantis, dLive, GLD and CQ. SQ is built; the others are next. Allen and Heath publish official MIDI protocol documents for every one of these (SQ MIDI Protocol Issue 5, Qu MIDI Protocol, dLive MIDI Over TCP Protocol V1.9, Avantis, GLD, CQ). The transport is MIDI over a plain TCP connection to port 51325. Messages are NRPN control changes with a published parameter number table and a "get" request, so reading state back works. The protocol has no names or colours, so spoken names are positions such as "Input 7" until names can come from the config file. Nothing from the X32 driver carries over except the sync layer; this is a new transport and a new map. The SQ is very common in churches, schools and touring. Driver: sb-driver-allenheath (SQ map). Missing: Qu, dLive, Avantis, GLD and CQ maps (the tables differ per family), meters, names, assignments and channel strip sections.

4. Soundcraft Ui12, Ui16 and Ui24R. Built if time allowed; see the status section at the end. The mixers serve a web page and the page talks to the mixer over a WebSocket carrying short text lines such as SETD^i.0.mix^0.5. The protocol is not published by Soundcraft as a specification, but Soundcraft support has supplied documentation to community authors, and two open source libraries (soundcraft-ui-connection and DigiMixer) describe it. It is very simple, and very common in small venues because the mixer needs no screen. The WebSocket client in the workspace (used for Home Assistant) carries over; the rest is new.

5. Yamaha TF, CL, QL, DM3, DM7 and RIVAGE. Planned, then built if time allowed; see the status section. Yamaha mixers take text commands over a plain TCP connection (known as RCP, port 49280 in community reports) such as get MIXER:Current/InCh/Fader/Level 0 0 and answer with OK and NOTIFY lines. Yamaha does not publish the TF and CL command list as a manual that could be found; the community has documented it (the yamaha-rcp-docs project) and Yamaha does publish OSC specifications for the DM3. The TF series is very common in churches and schools. New transport, new map.

6. PreSonus StudioLive Series III. Not planned. The UCNet protocol is binary, unofficial and only partly documented. A driver would be mostly guesswork. Revisit if PreSonus publishes a specification.

7. Midas M32, M32R and M32C. Already covered by the X32 driver, which is the same OSC dialect. No new work.

8. Mackie DL series and RCF M-18. Not planned. No official documentation was found, and the community material is thin.

## How the drivers share code

All drivers use the same Driver interface from sb-driver-api, so the engine, server, sync layer and every client work with them unchanged. The OSC mixers (X32, X Air, WING) each keep their own small send and receive loops because the details differ: the X32 renews /xremote, the WING renews /*S, and the X Air has no meters yet. Each mixer family has its own fake in sb-driver-mock that stores values, answers queries, does not echo a set to its sender, can inject changes made "on the console", and can simulate an unplugged mixer.

## What every driver has in common right now

Every driver is mock-tested only. Meters are not offered for X Air, WING or SQ yet; the capability flag says so and the app hides the meter controls. Channel strip sections (gate, compressor, EQ) exist only on the X32. Scene recall works on the X32, X Air, SQ; on the WING it steps to the next or previous scene.

## Status at the end of this pass

Built, each with a fake mixer for tests and a runnable fake program. None has been tried on a real mixer. Every protocol detail that could not be confirmed is listed in spec/verify.md.

- Behringer X Air and Midas MR (XR12, XR16, XR18): a variant of the X32 driver. Driver name xair. Verify items XA1 to XA11.
- Behringer WING: its own driver, from the official remote protocol document. Driver name wing. Verify items WG1 to WG9.
- Allen and Heath SQ: its own driver, from the official MIDI protocol document. Driver name sq. Verify items SQ1 to SQ9.
- Allen and Heath dLive: its own driver, from the official MIDI over TCP document (V1.9). Driver name dlive. Verify items DL1 to DL11. Mono channels only, fixed default counts.
- Soundcraft Ui12, Ui16 and Ui24R: its own driver, from an open source library because Soundcraft publishes nothing. Driver name soundcraft. Verify items SC1 to SC9.

Not built: Avantis (its document could not be downloaded), Qu (its document says TCP needs the MIDI Control application or a Bome box), and Yamaha (the protocol is only documented by the community and details could not be confirmed), PreSonus, Mackie DL and RCF. The Midas M32 uses the X32 driver as is.
