// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The guided surface setup over the sync protocol. Each connection has its own setup in
//! progress; the questions come from the wizard in sb-surface, so every client asks the same.

use sb_surface::wizard::Wizard;
use sb_sync::Message;

use crate::{ClientSession, Role};

impl ClientSession {
    pub(crate) fn wizard_cmd(&mut self, req: u64, action: &str, text: &str) -> Message {
        let reply = |ok: bool, message: String, w: Option<&Wizard>, mapping: String| {
            let q = w.and_then(Wizard::question);
            Message::WizardReply {
                req,
                ok,
                message,
                question: q.as_ref().map(|q| q.text.clone()).unwrap_or_default(),
                options: q.map(|q| q.options).unwrap_or_default(),
                done: !mapping.is_empty(),
                mapping,
            }
        };
        match action {
            "start" => {
                let devices: Vec<_> = self
                    .server
                    .engine
                    .devices()
                    .into_iter()
                    .map(|d| (d.id, d.name))
                    .collect();
                let clients: Vec<_> = self
                    .server
                    .clients
                    .lock()
                    .unwrap()
                    .list()
                    .iter()
                    .map(|c| (c.client_id.clone(), c.name.clone()))
                    .collect();
                self.wizard = Some(Wizard::new(devices, clients));
                reply(true, String::new(), self.wizard.as_ref(), String::new())
            }
            "cancel" => {
                self.wizard = None;
                reply(true, "Setup cancelled.".into(), None, String::new())
            }
            "back" | "answer" => {
                let Some(w) = &mut self.wizard else {
                    return reply(
                        false,
                        "No setup is running. Start one first.".into(),
                        None,
                        String::new(),
                    );
                };
                let problem = if action == "back" {
                    (!w.back()).then(|| "This is the first question.".to_string())
                } else {
                    w.answer(text).err()
                };
                if let Some(p) = problem {
                    return reply(false, p, self.wizard.as_ref(), String::new());
                }
                match self.wizard.as_ref().and_then(Wizard::finish) {
                    Some(config) => {
                        let (mapping, note) = self.finish_surface(&config);
                        self.wizard = None;
                        reply(true, note, None, mapping)
                    }
                    None => reply(true, String::new(), self.wizard.as_ref(), String::new()),
                }
            }
            other => reply(false, format!("Unknown setup action {other}."), None, String::new()),
        }
    }

    /// The finished surface as text, and a sentence on what happened to it. An admin's setup
    /// is also saved beside the server config, ready to name as a mapping file.
    fn finish_surface(&self, config: &sb_surface::SurfaceConfig) -> (String, String) {
        let (text, ext) = match sb_surface::text::to_text(config) {
            Ok(t) => (t, "map"),
            Err(_) => (serde_json::to_string_pretty(config).unwrap_or_default(), "json"),
        };
        if self.role != Role::Admin {
            return (text, "Done. Ask an admin to add this to the server.".into());
        }
        let Some(dir) = self.server.surfaces_dir() else {
            return (
                text,
                "Done. The server has no config folder, so copy this and add it to the config yourself.".into(),
            );
        };
        let path = dir.join(format!("{}.{ext}", config.id));
        let saved = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &text));
        let note = match saved {
            Ok(()) if ext == "map" => format!(
                "Done. Saved as {}. Add {{\"mapping_file\": \"{}\"}} to the surfaces list in the server config, then restart the server.",
                path.display(),
                path.display()
            ),
            Ok(()) => format!(
                "Done. Saved as {}. Copy its contents into the surfaces list in the server config, then restart the server.",
                path.display()
            ),
            Err(e) => format!("Done, but the file could not be saved: {e}. Copy the text instead."),
        };
        (text, note)
    }
}
