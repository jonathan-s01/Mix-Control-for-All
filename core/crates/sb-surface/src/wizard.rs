// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A guided setup for a surface: plain questions, one at a time, that end in a
//! [`SurfaceConfig`]. It is the third way to configure, beside the JSON file and the text
//! mapping file (modular AV concept, section 7), and needs no syntax knowledge.
//!
//! Every question is a sentence with numbered options, so it reads well aloud. A wrong answer
//! gets a spoken reason and the same question again. The wizard holds no I/O: the app asks
//! [`Wizard::question`], shows or speaks it, and passes the reply to [`Wizard::answer`].

use crate::config::{Announcer, BankConfig, ProfileConfig, SurfaceConfig};
use crate::profile::Profile;

/// A question to put to the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The sentence to speak.
    pub text: String,
    /// Numbered answers, or empty if the answer is free text.
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Name,
    Kind,
    Strips,
    Touch,
    Master,
    Address,
    Device,
    Announcer,
    Preview,
    Confirm,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mackie,
    Deck,
    Hardware,
}

/// The setup in progress.
#[derive(Debug, Clone)]
pub struct Wizard {
    devices: Vec<(String, String)>,
    clients: Vec<(String, String)>,
    history: Vec<Step>,
    step: Step,
    name: String,
    kind: Kind,
    strips: u8,
    touch: bool,
    master: bool,
    address: Option<String>,
    device: String,
    announcer: Announcer,
    preview: Option<String>,
}

impl Wizard {
    /// Starts a setup. `devices` and `clients` are (ID, spoken name) pairs to choose from.
    pub fn new(devices: Vec<(String, String)>, clients: Vec<(String, String)>) -> Self {
        Self {
            devices,
            clients,
            history: Vec::new(),
            step: Step::Name,
            name: String::new(),
            kind: Kind::Mackie,
            strips: 8,
            touch: true,
            master: false,
            address: None,
            device: String::new(),
            announcer: Announcer::All,
            preview: None,
        }
    }

    /// The question now, or None once the setup is finished.
    pub fn question(&self) -> Option<Question> {
        let ask = |text: &str, options: &[&str]| Question {
            text: text.into(),
            options: options.iter().map(|s| s.to_string()).collect(),
        };
        Some(match self.step {
            Step::Name => ask("What should this surface be called?", &[]),
            Step::Kind => ask(
                "What kind of surface is it?",
                &[
                    "A Mackie Control surface, with faders and buttons",
                    "An Elgato Stream Deck",
                    "A modular control column that connects over the network",
                ],
            ),
            Step::Strips => ask("How many faders does it have? Give a number from 1 to 32.", &[]),
            Step::Touch => ask(
                "Do its faders sense touch, so a light touch can speak without moving anything?",
                &["Yes", "No"],
            ),
            Step::Master => ask("Does it have a master fader?", &["Yes", "No"]),
            Step::Address => ask(
                "Which computers may connect this column?",
                &["Only this computer", "Computers on my network"],
            ),
            Step::Device => Question {
                text: "Which device should it control?".into(),
                options: self.devices.iter().map(|(_, n)| n.clone()).collect(),
            },
            Step::Announcer => {
                let mut options = vec!["Every device that is connected".to_string(), "The server's speaker".into()];
                options.extend(self.clients.iter().map(|(_, n)| format!("Only {n}")));
                Question {
                    text: "Where should it speak?".into(),
                    options,
                }
            }
            Step::Preview => Question {
                text: "This surface cannot sense touch. Which button should you hold to hear what another button does, without pressing it? Give a button ID, for example shift.".into(),
                options: vec![],
            },
            Step::Confirm => Question {
                text: format!("{} Is that right?", self.summary()),
                options: vec!["Yes, create it".into(), "No, start again".into()],
            },
            Step::Done => return None,
        })
    }

    /// Gives an answer: the option number, or the text for a free answer. Returns a spoken
    /// problem if it cannot be used. The question stays the same then.
    pub fn answer(&mut self, reply: &str) -> Result<(), String> {
        let reply = reply.trim();
        let next = match self.step {
            Step::Name => {
                if reply.is_empty() {
                    return Err("Give the surface a name.".into());
                }
                self.name = reply.into();
                Step::Kind
            }
            Step::Kind => {
                self.kind = match self.pick(reply, 3)? {
                    1 => Kind::Mackie,
                    2 => Kind::Deck,
                    _ => Kind::Hardware,
                };
                match self.kind {
                    Kind::Mackie => Step::Strips,
                    Kind::Deck => Step::Device,
                    Kind::Hardware => Step::Address,
                }
            }
            Step::Strips => {
                self.strips = match reply.parse::<u8>() {
                    Ok(n) if (1..=32).contains(&n) => n,
                    _ => return Err("Give a number of faders from 1 to 32.".into()),
                };
                Step::Touch
            }
            Step::Touch => {
                self.touch = self.pick(reply, 2)? == 1;
                Step::Master
            }
            Step::Master => {
                self.master = self.pick(reply, 2)? == 1;
                Step::Device
            }
            Step::Address => {
                self.address = (self.pick(reply, 2)? == 2).then(|| "0.0.0.0:7340".to_string());
                Step::Device
            }
            Step::Device => {
                if self.devices.is_empty() {
                    return Err("There are no devices to control yet. Add one first.".into());
                }
                let n = self.pick(reply, self.devices.len())?;
                self.device = self.devices[n - 1].0.clone();
                Step::Announcer
            }
            Step::Announcer => {
                let n = self.pick(reply, 2 + self.clients.len())?;
                self.announcer = match n {
                    1 => Announcer::All,
                    2 => Announcer::Server,
                    n => Announcer::Client(self.clients[n - 3].0.clone()),
                };
                self.preview = None;
                if self.lacks_touch() {
                    Step::Preview
                } else {
                    Step::Confirm
                }
            }
            Step::Preview => {
                let known = Profile::new(self.profile()).controls().iter().any(|c| c.id == reply);
                if !known {
                    return Err(format!("This surface has no button called {reply}."));
                }
                self.preview = Some(reply.into());
                Step::Confirm
            }
            Step::Confirm => {
                if self.pick(reply, 2)? == 1 {
                    Step::Done
                } else {
                    self.history.clear();
                    self.step = Step::Name;
                    return Ok(());
                }
            }
            Step::Done => return Err("The setup is finished.".into()),
        };
        self.history.push(self.step);
        self.step = next;
        Ok(())
    }

    /// Goes back one question. False at the start.
    pub fn back(&mut self) -> bool {
        match self.history.pop() {
            Some(s) => {
                self.step = s;
                true
            }
            None => false,
        }
    }

    /// The finished surface, once every question is answered.
    pub fn finish(&self) -> Option<SurfaceConfig> {
        if self.step != Step::Done {
            return None;
        }
        Some(SurfaceConfig {
            id: slug(&self.name),
            name: self.name.clone(),
            profile: self.profile(),
            port: self.address.clone(),
            device: self.device.clone(),
            announcer: self.announcer.clone(),
            bank: BankConfig::default(),
            layers: Vec::new(),
            preview_modifier: self.preview.clone(),
            publish: None,
            follow: None,
            feedback: Vec::new(),
        })
    }

    fn pick(&self, reply: &str, count: usize) -> Result<usize, String> {
        let words: &[&str] = if count == 2 && matches!(self.step, Step::Touch | Step::Master | Step::Confirm) {
            &["yes", "no"]
        } else {
            &[]
        };
        if let Some(i) = words.iter().position(|w| reply.eq_ignore_ascii_case(w)) {
            return Ok(i + 1);
        }
        match reply.parse::<usize>() {
            Ok(n) if (1..=count).contains(&n) => Ok(n),
            _ => Err(format!("Answer with a number from 1 to {count}.")),
        }
    }

    fn profile(&self) -> ProfileConfig {
        match self.kind {
            Kind::Mackie => ProfileConfig::MackieControl {
                strips: self.strips,
                touch: self.touch,
                master: self.master,
            },
            Kind::Deck => ProfileConfig::StreamDeck {
                columns: 5,
                rows: 3,
                knobs: 0,
            },
            Kind::Hardware => ProfileConfig::Hardware { controls: Vec::new() },
        }
    }

    /// Mackie surfaces without touch, and Stream Decks (buttons only), cannot preview by touch.
    fn lacks_touch(&self) -> bool {
        match self.kind {
            Kind::Mackie => !self.touch,
            Kind::Deck => true,
            Kind::Hardware => false,
        }
    }

    fn summary(&self) -> String {
        let kind = match self.kind {
            Kind::Mackie => format!(
                "a Mackie Control surface with {} fader{}{}, {}",
                self.strips,
                if self.strips == 1 { "" } else { "s" },
                if self.master { " and a master fader" } else { "" },
                if self.touch { "with touch" } else { "without touch" }
            ),
            Kind::Deck => "a Stream Deck".into(),
            Kind::Hardware => format!(
                "a modular control column, open to {}",
                if self.address.is_some() {
                    "your network"
                } else {
                    "this computer only"
                }
            ),
        };
        let device = self
            .devices
            .iter()
            .find(|(i, _)| *i == self.device)
            .map_or(self.device.as_str(), |(_, n)| n);
        let who = match &self.announcer {
            Announcer::All => "every connected device".to_string(),
            Announcer::Server => "the server's speaker".into(),
            Announcer::Client(c) => self
                .clients
                .iter()
                .find(|(i, _)| i == c)
                .map_or(c.clone(), |(_, n)| n.clone()),
            Announcer::User(u) => u.clone(),
        };
        let preview = self
            .preview
            .as_ref()
            .map(|p| format!(" Hold {p} to hear a button without pressing it."))
            .unwrap_or_default();
        format!(
            "{} is {kind}. It controls {device} and speaks on {who}.{preview}",
            self.name
        )
    }
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "surface".into() } else { s }
}
