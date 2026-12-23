# Templates

Panel templates shipped with Switchboard (spec 9.5). They are licensed CC BY-SA 4.0, like the other project assets (see LICENSE-ASSETS).

A template names groups by category, not fixed addresses, so it adapts to the connected device. In text, ${x} is a group path such as bus/03, ${x.name} its name such as "Bus 3", and ${x.n} its last part such as 03. Here x is one of the template's args, or item inside a section with foreach. Controls whose target does not exist on the device are left out.

To try one from the command line, connect sb to a server and type templates, then for example template monitor-mix bus/03.

## Device profiles

The profiles folder holds profiles for the generic OSC, UDP, TCP, HTTP and MQTT drivers (see spec/generic-drivers.md). A device entry in the config uses one with "profile" set to builtin: and the file's name without .json, or to a copy of the file in the data folder. They are built into the app too. Each one says in its notes how far it was tried; none has been tried with the real device yet.
