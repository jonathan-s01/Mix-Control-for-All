// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! sb command tests against the mock X32 (milestone M1: list, get, set, mute, watch).

use std::time::Duration;

use sb_cli::{Flow, Session};
use sb_driver_api::RefreshScope;
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Options;
use tokio::time::timeout;

fn fast() -> X32Options {
    X32Options {
        max_messages_per_second: 5000,
        ..Default::default()
    }
}

async fn session(mock: &MockX32) -> Session {
    let mut s = Session::new("x32-main").with_driver_options(fast());
    let out = s.connect(mock.addr(), Some(RefreshScope::All)).await;
    assert!(out[0].starts_with("Connected to Mock X32"), "{out:?}");
    s
}

async fn run(s: &mut Session, line: &str) -> Vec<String> {
    s.run(line).await.1
}

#[tokio::test]
async fn list_get_set_mute() {
    let mock = MockX32::start(MockX32Options {
        demo_names: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let mut s = session(&mock).await;

    let top = run(&mut s, "ls").await;
    assert!(top.contains(&"ch: Input channels".to_string()));
    assert!(top.iter().all(|l| !l.contains('|')), "no drawn tables");
    let ch = run(&mut s, "ls ch").await;
    assert_eq!(ch.len(), 32);
    assert_eq!(ch[0], "ch/01: Vocal 1");

    assert_eq!(run(&mut s, "get ch/01/fader").await, vec!["Vocal 1 fader: 0 dB"]);
    assert_eq!(
        run(&mut s, "sb get x32-main:ch/01/fader").await,
        vec!["Vocal 1 fader: 0 dB"]
    );
    assert_eq!(
        run(&mut s, "set x32-main:ch/01/fader -6").await,
        vec!["Vocal 1 fader: minus 6 dB"]
    );
    assert_eq!(run(&mut s, "set ch/01/fader off").await, vec!["Vocal 1 fader: off"]);
    assert_eq!(run(&mut s, "up ch/01").await, vec!["Vocal 1 fader: minus 60 dB"]);
    assert_eq!(run(&mut s, "set ch/01 -10").await, vec!["Vocal 1 fader: minus 10 dB"]);
    assert_eq!(
        run(&mut s, "down ch/01 2 coarse").await,
        vec!["Vocal 1 fader: minus 16 dB"]
    );
    assert_eq!(
        run(&mut s, "set ch/01/pan right 25").await,
        vec!["Vocal 1 pan: right 25"]
    );
    assert_eq!(run(&mut s, "mute x32-main:ch/01").await, vec!["Vocal 1 mute: muted"]);
    assert_eq!(run(&mut s, "unmute ch/01").await, vec!["Vocal 1 mute: unmuted"]);
    assert_eq!(
        run(&mut s, "set ch/01/fader 20").await,
        vec!["Enter a level from off to plus 10 dB."]
    );
    assert_eq!(
        run(&mut s, "get other:ch/01/fader").await,
        vec!["There is no device called other. The device is x32-main."]
    );

    let strip = run(&mut s, "get ch/01").await;
    assert!(strip.contains(&"Vocal 1 mute: unmuted".to_string()), "{strip:?}");
    assert_eq!(
        run(&mut s, "scenes").await,
        vec!["Scene 0: Soundcheck", "Scene 1: Service"]
    );
    assert_eq!(s.run("quit").await.0, Flow::Quit);
}

#[tokio::test]
async fn dangerous_actions_need_confirmation() {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    let mut s = session(&mock).await;
    let first = run(&mut s, "mute main/st").await;
    assert_eq!(
        first,
        vec!["Main stereo mute needs confirmation. Repeat the command within 3 seconds to confirm."]
    );
    assert_eq!(run(&mut s, "mute main/st").await, vec!["Main stereo mute: muted"]);
    assert!(run(&mut s, "recall 4").await[0].contains("needs confirmation"));
    assert_eq!(run(&mut s, "recall 4").await, vec!["Recall scene 4: done."]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(mock.recalled_scenes(), vec![4]);
}

#[tokio::test]
async fn two_clients_see_each_others_changes() {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    let mut a = session(&mock).await;
    let mut b = session(&mock).await;
    run(&mut b, "watch ch/07").await;
    run(&mut a, "set ch/07/fader -12.5").await;
    run(&mut a, "set ch/08/fader -3").await; // not watched by b
    run(&mut a, "mute ch/07").await;
    let mut seen = Vec::new();
    while seen.len() < 2 {
        let e = timeout(Duration::from_secs(2), b.next_event())
            .await
            .expect("event in time")
            .unwrap();
        seen.extend(b.describe_event(&e));
    }
    assert_eq!(seen, vec!["Channel 7 fader: minus 12.5 dB", "Channel 7 mute: muted"]);
}

#[tokio::test]
async fn meters_are_spoken_on_demand() {
    let mock = MockX32::start(MockX32Options {
        demo_names: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let mut s = session(&mock).await;
    assert_eq!(run(&mut s, "meter ch/01").await, vec!["Vocal 1, peak minus 18"]);
    assert_eq!(run(&mut s, "meter ch/01/fader").await, vec!["Vocal 1, peak minus 18"]);
    let silent = run(&mut s, "meter ch/05").await;
    assert!(silent[0].ends_with(", no signal"), "{silent:?}");
    mock.set_meter(70, 0.99);
    assert_eq!(
        run(&mut s, "meter main/st").await,
        vec!["Main stereo, peak 0, clipping"]
    );
}

#[tokio::test]
async fn setup_surface_asks_questions_and_prints_a_mapping() {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    let mut s = session(&mock).await;
    let out = run(&mut s, "setup surface").await;
    assert!(out.iter().any(|l| l.contains("called")), "{out:?}");
    // While it runs, lines are answers, not commands.
    let out = run(&mut s, "Desk").await;
    assert!(
        out.iter().any(|l| l.starts_with("1: A Mackie Control surface")),
        "{out:?}"
    );
    let out = run(&mut s, "9").await;
    assert_eq!(out[0], "Answer with a number from 1 to 3.");
    for line in ["1", "8", "yes", "no", "1", "1"] {
        run(&mut s, line).await;
    }
    let out = run(&mut s, "yes").await;
    assert!(out[0].starts_with("Done."), "{out:?}");
    assert!(out.contains(&"surface desk".to_string()), "{out:?}");
    // Back to normal commands.
    let out = run(&mut s, "help").await;
    assert!(out.len() > 5);
    assert_eq!(run(&mut s, "setup surface").await.len() > 1, true);
    assert_eq!(run(&mut s, "cancel").await, vec!["Setup cancelled.".to_string()]);
}
