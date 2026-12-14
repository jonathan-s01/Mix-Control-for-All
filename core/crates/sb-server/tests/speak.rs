// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The server's own voice, with a script that writes down what it is told to say.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sb_announce::{Announcement, Category, Priority, Target};
use sb_engine::Engine;
use sb_server::speak::{Speaker, run};

/// A fake voice: notes when it starts, takes `seconds`, then notes that it finished.
fn voice(dir: &Path, body: &str) -> PathBuf {
    let script = dir.join("voice");
    let log = dir.join("log");
    std::fs::write(&script, format!("#!/bin/sh\nlog='{}'\n{body}\n", log.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn say(engine: &Engine, text: &str, priority: Priority, target: Target) {
    let mut a = Announcement::new(text, priority, Category::Action);
    a.target = target;
    engine.announce(a);
}

async fn log_has(dir: &Path, lines: &[&str]) {
    let mut have = String::new();
    for _ in 0..200 {
        have = std::fs::read_to_string(dir.join("log")).unwrap_or_default();
        if have.lines().count() >= lines.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(have.lines().collect::<Vec<_>>(), lines);
}

const READ_STDIN: &str = "read -r text\necho \"$text\" >> \"$log\"";

#[tokio::test]
async fn speaks_only_what_is_for_the_server_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let script = voice(dir.path(), READ_STDIN);
    let engine = Engine::new();
    tokio::spawn(run(
        Speaker::parse(&script.to_string_lossy()).unwrap(),
        engine.subscribe(),
    ));
    say(&engine, "for apps", Priority::Normal, Target::All);
    say(&engine, "Vocal 1, minus 6 dB", Priority::Normal, Target::ServerAudio);
    say(
        &engine,
        "$(whoami) `id` \"x\"; -v",
        Priority::Normal,
        Target::ServerAudio,
    );
    log_has(dir.path(), &["Vocal 1, minus 6 dB", "$(whoami) `id` \"x\"; -v"]).await;
}

#[tokio::test]
async fn the_text_can_be_an_argument_but_never_an_option() {
    let dir = tempfile::tempdir().unwrap();
    let script = voice(dir.path(), "printf '%s|' \"$@\" >> \"$log\"; echo >> \"$log\"");
    let engine = Engine::new();
    let line = format!("{} -v 'A Voice' {{}}", script.display());
    tokio::spawn(run(Speaker::parse(&line).unwrap(), engine.subscribe()));
    say(&engine, "-o /tmp/file", Priority::Normal, Target::ServerAudio);
    log_has(dir.path(), &["-v|A Voice| -o /tmp/file|"]).await;
}

#[tokio::test]
async fn something_urgent_cuts_off_what_is_being_said() {
    let dir = tempfile::tempdir().unwrap();
    let script = voice(
        dir.path(),
        "read -r text\necho \"start $text\" >> \"$log\"\ncase $text in long*) exec sleep 20;; esac\necho \"end $text\" >> \"$log\"",
    );
    let engine = Engine::new();
    tokio::spawn(run(
        Speaker::parse(&script.to_string_lossy()).unwrap(),
        engine.subscribe(),
    ));
    say(&engine, "long list", Priority::Normal, Target::ServerAudio);
    log_has(dir.path(), &["start long list"]).await;
    say(&engine, "Lost contact", Priority::Critical, Target::ServerAudio);
    log_has(
        dir.path(),
        &["start long list", "start Lost contact", "end Lost contact"],
    )
    .await;
}

#[tokio::test]
async fn a_command_that_fails_does_not_stop_later_speech() {
    let dir = tempfile::tempdir().unwrap();
    let script = voice(
        dir.path(),
        "read -r text\necho \"$text\" >> \"$log\"\n[ \"$text\" = one ] && exit 1\nexit 0",
    );
    let engine = Engine::new();
    tokio::spawn(run(
        Speaker::parse(&script.to_string_lossy()).unwrap(),
        engine.subscribe(),
    ));
    say(&engine, "one", Priority::Normal, Target::ServerAudio);
    say(&engine, "two", Priority::Normal, Target::ServerAudio);
    log_has(dir.path(), &["one", "two"]).await;
    // A command that does not exist ends nothing either.
    let missing = tokio::spawn(run(Speaker::parse("/no/such/voice").unwrap(), engine.subscribe()));
    say(&engine, "three", Priority::Normal, Target::ServerAudio);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!missing.is_finished());
}
