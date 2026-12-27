# Overnight report of 14 December 2026: completed

The report listed seven pieces of work and the questions and problems found on the way. On 26 and 27 December 2026 every item was compared with the code on main. This is the result. The full report can still be read in the closed pull request 9 on GitHub (commit a795ef0934236e6ce745b9a653c64580f7402e91).

## Already done before this check

- All seven pieces of work are on main: the web version, the Nano fixes, the server's own voice, Home Assistant over a secure connection, Stream Deck, Companion button labels, and the iPad pages for devices that are not mixers.
- The clashes the report warned about were settled in the merge.
- The strip details screen no longer cuts off Solo at the largest text size.
- Companion's Button Subscriptions API setting: README.md says what it allows on the network. The driver is used only if you add it.

## Done because of this check

- A Companion button that flashes slowly was announced at every change. It is now announced once, for example "flashing red and black", and again when it stops.
- Two menu values were cut off on the iPad at the largest text sizes. Strip layout and Announcements in Settings now show every choice in full, as rows. Other menus with long choices open a list instead.
- While testing that, one more problem was found and fixed: a control with no value yet offered "unknown" as a choice, and choosing it would have sent that word to the device.
- The server's voice was tried on Linux with espeak-ng. It made sound files for a pairing code, with the text given both ways the README describes. Nobody has listened to it.
- Three items in spec/verify.md shared the number 22. Each now has its own number.
- The old Companion branch m8-companion was deleted, which closed pull request 1. Main already had its work.

## Checked, nothing to change

- token_file and cert_file accept any path. An app cannot change them: an app with admin rights can only edit panels, and only someone who can edit config.json on the server can set these.

## Still needs real equipment

These stay listed in spec/verify.md.

- The Nano: the mute and solo test with Lock off.
- A real Stream Deck, Companion, Home Assistant and mixer.
- VoiceOver with the web version in Safari, and with the iPad app.
