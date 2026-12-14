// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The server's own voice (spec 13.1): announcements for the server's audio are spoken by a
//! command such as macOS `say` or Linux `espeak-ng`. One thing is spoken at a time; queueing,
//! priority and interruption are the announcement engine's.

use std::process::Stdio;
use std::time::Duration;

use sb_announce::{Announcement, Target};
use sb_engine::EngineEvent;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::Instant;

/// A command still running after this long is stuck, and is stopped so later speech is heard.
pub const LIMIT: Duration = Duration::from_secs(30);
/// Where the text goes in a command. Without it, the text goes to standard input.
const PLACE: &str = "{}";

/// A command that speaks text. No shell is involved, so names with quotes or dollar signs in
/// them are only ever text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speaker {
    program: String,
    args: Vec<String>,
}

impl Speaker {
    /// Reads a command line. Quotes keep words together, for example `say -v "Zoe (Premium)"`.
    pub fn parse(line: &str) -> Result<Self, String> {
        let mut words = split(line)?.into_iter();
        let program = words.next().ok_or("The speak command is empty.")?;
        Ok(Self {
            program,
            args: words.collect(),
        })
    }

    /// Starts speaking.
    pub async fn speak(&self, text: &str) -> std::io::Result<Child> {
        // Text that starts with a hyphen must not be read as an option.
        let safe = if text.starts_with('-') {
            format!(" {text}")
        } else {
            text.to_string()
        };
        let in_args = self.args.iter().any(|a| a.contains(PLACE));
        let mut child = Command::new(&self.program)
            .args(self.args.iter().map(|a| a.replace(PLACE, &safe)))
            .stdin(if in_args { Stdio::null() } else { Stdio::piped() })
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            // A command that ends without reading has failed in its own way; see its exit.
            let _ = stdin.write_all(format!("{safe}\n").as_bytes()).await;
        }
        Ok(child)
    }
}

/// Speaks every announcement for the server's audio until the engine stops.
pub async fn run(speaker: Speaker, mut events: broadcast::Receiver<EngineEvent>) {
    let mut queue = sb_announce::Engine::default();
    let mut speaking: Option<(Child, Instant)> = None;
    let mut broken = false;
    loop {
        if let Some(u) = queue.poll(sb_sync::now_ms()) {
            if let Some((mut old, _)) = speaking.take() {
                let _ = old.kill().await;
            }
            match speaker.speak(&u.announcement.text).await {
                Ok(c) => speaking = Some((c, Instant::now() + LIMIT)),
                Err(e) => {
                    if !broken {
                        tracing::warn!("Could not run the speak command {:?}: {e}", speaker.program);
                    }
                    broken = true;
                    queue.finished();
                }
            }
            continue;
        }
        tokio::select! {
            e = events.recv() => match e {
                Ok(EngineEvent::Announce(a)) if for_server(&a) => queue.push(a, sb_sync::now_ms()),
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
            ok = finish(&mut speaking) => {
                if !ok && !broken {
                    tracing::warn!("The speak command {:?} failed. Is the voice installed?", speaker.program);
                }
                broken = !ok;
                speaking = None;
                queue.finished();
            }
        }
    }
}

fn for_server(a: &Announcement) -> bool {
    a.target == Target::ServerAudio
}

/// Waits for the running command, if any, and stops it if it is stuck. True if it worked.
async fn finish(speaking: &mut Option<(Child, Instant)>) -> bool {
    let Some((c, deadline)) = speaking else {
        return std::future::pending().await;
    };
    match tokio::time::timeout_at(*deadline, c.wait()).await {
        Ok(status) => status.is_ok_and(|s| s.success()),
        Err(_) => {
            let _ = c.kill().await;
            false
        }
    }
}

/// Splits a command line at spaces, except inside single or double quotes.
fn split(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("The speak command has a quote that is not closed.".into());
    }
    words.extend(word);
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_a_shell_but_runs_none() {
        assert_eq!(
            split(r#"say -v "Zoe (Premium)" -r 250"#).unwrap(),
            ["say", "-v", "Zoe (Premium)", "-r", "250"]
        );
        assert_eq!(split("a '' b").unwrap(), ["a", "", "b"]);
        assert!(split("say 'oops").is_err());
        assert!(Speaker::parse("  ").is_err());
    }
}
