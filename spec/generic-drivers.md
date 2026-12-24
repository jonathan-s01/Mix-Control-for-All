# AES70 and the generic drivers

This file describes the drivers that reach devices Switchboard has no special code for. Written 2026-12-23. None of them has been tried against a real device: see spec/verify.md, items A70 and GN.

## AES70 (driver name aes70)

AES70, also called OCA, is the open standard for controlling networked audio devices. Crate: sb-driver-aes70.

A device is a tree of numbered objects. The driver asks the device's root block (object 100) for everything inside it, and turns the objects it knows into controls. It knows these kinds: gain (a level in decibels), mute, polarity, switch (one of several named positions), delay (shown in milliseconds), the basic float, boolean, integer and text actuators, and level and float sensors (read only). Objects of other classes are left out, and the log says how many.

Names come from the object's label, or its role if there is no label. Blocks become groups, so a device with an "Inputs" block shows an Inputs group.

The driver subscribes to each object, so changes made on the device appear at once. It tries the newer subscription call first and the older one if the device refuses. Anything it cannot subscribe to, and every sensor, is read by polling.

Config entry: driver aes70, host, and port. AES70 has no fixed port: the device announces its own over DNS-SD (service type _oca._tcp). Automatic discovery is not built, so find the port in the device's own settings or with a service browser. Options, all optional:

- discover: true by default. Set false for a device that cannot list its objects, and name the objects in objects.
- objects: a list of objects to add by hand. Each has ono (the object number), class (gain, mute, polarity, switch, delay, float, bool, int, text, level_sensor or float_sensor) and an optional name.
- root: the object number to start from, 100 by default.
- poll_ms: how often sensors are read, 1000 by default.
- timeout_ms: how long to wait for a reply, 3000 by default.

Try it without a device: run sb-mock-aes70 and point a device entry at the address it prints.

Not built: AES70 over UDP or WebSocket, security (TLS), meters as strip meters, level or gain objects inside matrix or grouping classes, the block's own signal paths, and discovery.

## The generic drivers (osc, udp, tcp, http, mqtt, websocket)

Crate: sb-driver-generic. One driver with six ways to reach a device. You describe the device in the config as a list of controls. Each control says what to send, and optionally how to ask for the value and how to find it in the answer. No code is needed.

OSC is a transport, not a vocabulary: every device has its own addresses. That is why a device's controls can be put in a profile file and shared. A profile is a JSON text file with a name, the driver, a note on how far it was tried, the usual port, options and controls. In the config, a device entry says profile and names the file, relative to the data folder, or builtin: and one of the names below.

Built-in profiles, checked against vendor documents on 2026-12-23 (each file's notes say where) and never tried with the real thing: qlab, resolume (all OSC), pjlink-projector and ptz-visca-tcp (TCP), hyperdeck (TCP, Blackmagic recorders), tasmota-plug (MQTT), shelly-gen1-relay and shelly-gen2-switch (HTTP). Their files are in templates/profiles. Anything written in the device entry itself is added to the profile, and a control with the same ID replaces the profile's.

### Settings for the whole device (options)

- poll_ms: how often controls with a request are asked for, 1000 by default, at least 100.
- timeout_ms: how long to wait to connect or for an answer, 3000 by default.
- delimiter: for TCP and WebSocket, what ends an incoming message. A newline by default. Empty means each chunk that arrives is one message.
- binary: for TCP and UDP. Messages are written as hexadecimal bytes, for example "81 01 04 3F 02 {value:hex} FF", and incoming bytes are shown to patterns as hexadecimal text without spaces.
- listen_port: for OSC and UDP, the local port to listen on, for devices that answer to a fixed port.
- keepalive: something to send now and then, with send and every_ms. For OSC it is an address, for example /xremote.
- path: for WebSocket the path to connect to. For HTTP it goes in front of every request path.
- headers and auth: for HTTP. auth bearer sends the contents of the device's token file as a bearer token.
- username and client_id: for MQTT. The password is the contents of the token file. Passwords never go in the config, because clients can read the config.

### A control

Every control has an id (lowercase letters, digits and hyphens), a name that is spoken, and a kind: level, number, toggle, enum, text or trigger. Numbers take min, max, step and unit (db, percent, hz, ms, pan or none). Enums take a list of options, each with a key, a name, and optionally a value and a send. Mistyped words are errors, not ignored.

What to send:

- send is where and what. For OSC it is the address. For HTTP it is a method and a path, such as POST /api/volume. For MQTT it is the topic. For UDP, TCP and WebSocket it is the message text.
- Wherever the text has {value}, the value goes in. {value:int} rounds to a whole number, {value:2} gives two decimals, {value:hex} gives two hexadecimal digits and {value:hex4} four. Other braces are left alone, so JSON can be written as it is.
- body is the HTTP body or MQTT payload. MQTT sends the value alone if there is no body.
- A toggle can have send_on and send_off instead of send. An enum option can have its own send. Then those messages are used as they are.
- on and off are the device's words for the two states of a toggle, 1 and 0 by default. scale and offset convert between the number shown and the device's number: the device's number is the shown number times scale, plus offset.
- OSC arguments follow the kind: a level or number is a float, a toggle is an integer 1 or 0, text is a string, and an action has none. osc_type changes that: f, i, s or T. args gives fixed arguments instead.

How to read the value back:

- OSC listens for the same address it sends to, or for read. MQTT subscribes to read, the state topic, and retained messages arrive at once.
- request asks for the current value now and then (an OSC address, an HTTP request, or a message). At connect and at every refresh too.
- pattern finds the value in what comes back. A regular expression with one group in brackets, such as ^VOL=(\d+), or a JSON pointer such as /audio/volume. Without a pattern, MQTT and OSC take the whole payload or first argument. TCP, UDP and WebSocket messages without a matching pattern are ignored.
- read_hex says the number found is hexadecimal.

Other settings: readonly, confirm (ask before using), retain (MQTT), log (a logarithmic scale).

### What happens when things go wrong

TCP, WebSocket and MQTT report the device as lost when the connection drops, and reconnect by themselves, waiting 1, 2, 5, 10 and then 30 seconds. A set while the connection is down fails with a spoken error rather than being queued. OSC and UDP have no connection, so there is no way to know a device is gone. HTTP is checked only by its polling. A device that is not there at connect time is an error.

Messages that arrive from an address other than the device's are ignored for OSC and UDP.

### Encryption and passwords

- tls: true turns on encryption for http (https), websocket (wss) and mqtt. The certificate is checked against the system's trusted list. cert_file names a certificate file (PEM, in the data folder) to trust instead, for devices with a home-made certificate. tls on tcp or udp is refused.
- auth: for http, "bearer" or "basic" (basic also needs username). For tcp, "pjlink" signs in with the projector password. The password or token is never in the config; it comes from token_file.
- A control on an mqtt device may have request: a topic that gets an empty message, which Tasmota answers with its state.

### OSC over TCP

Set osc_framing on an osc device to use a TCP connection instead of UDP: "size" is OSC 1.0 (a four-byte length in front of each packet) and "slip" is OSC 1.1 (packets wrapped in SLIP). The device's manual says which it uses. Everything else (controls, templates, listening for answers) works the same. The link reconnects like a tcp device. Without osc_framing, OSC is UDP.

### Not built

UDP multicast, serial and USB ports (not generally available on iPadOS), authentication handshakes (OBS WebSocket, for example), binary replies with lengths and checksums beyond what a pattern can read, and Modbus, KNX, SNMP, BACnet and Art-Net style protocols that need their own framing. Art-Net and sACN have their own driver already. Several of these could be added as more transports.

## Ideas for sending binary messages without a driver

Wake on LAN is a UDP message to port 9 holding six bytes of FF and then the device's six byte address sixteen times. Write it as a trigger on the udp driver with binary set, and put the whole 102 bytes in send.
