# Writing Switchboard device profiles with an AI

A profile describes the controls of a device that Switchboard has no special driver for, so a person can control it over OSC, UDP, TCP, HTTP, MQTT or WebSocket. It is a JSON file. This guide is for an AI assistant that has been given a device's published command list, such as a manual or protocol document, and asked to turn it into a profile. The full reference is spec/generic-drivers.md. Give the AI that file too.

## What to give the AI

1. This guide, spec/generic-drivers.md, and the example in examples. The files in templates/profiles are real, checked examples.
2. The device's command documentation, as text or a link the AI can read.
3. How the device is reached: which transport, and any port, password or token.

## Rules for the AI

- Output one JSON object and nothing else.
- Write only commands that appear in the documentation the person gave you. Never invent an address, command or topic. If something is unclear, leave it out and say so in your reply.
- The "notes" field is required in spirit. Say where each command came from (the document and the date), and say plainly that the profile was not tried with a real device unless the person says it was.
- Never put a password, token or key in the file. The person's password or token goes in the token file of the device entry.
- Name controls by function, in plain words a person can hear: "Master volume", not an address.
- Use these fields. Top level: name, driver (osc, udp, tcp, http, mqtt or websocket), notes, port, options, controls. For a control: id (lowercase letters, digits and hyphens), name, kind (level, number, toggle, enum, text or trigger), send, and where needed min, max, step, unit (db, percent, hz, ms, pan or none), on and off, options for an enum (each with key and name), read or request and pattern for reading values back, and confirm for anything that could be disruptive, such as a stop or a power off.
- Put {value} in send where the value goes. See spec/generic-drivers.md for formats such as {value:int}.
- Use confirm: true for destructive or disruptive actions.
- Unknown fields are errors, so do not add fields that are not described in spec/generic-drivers.md.

## Checking and fixing

Check a file with: sb check-profile FILE. It does what the app does when it loads a profile and reports the first problem in a plain sentence. Paste the report back to the AI and ask for the whole corrected file. Warnings, such as empty notes, do not stop the file from loading.

## Using the file

On a server, put the file in the data folder and name it in the device entry as profile. On the iPad, the controls of a generic device can be edited in the app. There is no import step for profile files on the iPad yet.

## The example

examples/simple-osc-player.json is an invented device that shows a level, a toggle, an action and a confirm. The profiles in templates/profiles are written from vendor documents.
