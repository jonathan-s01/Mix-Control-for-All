// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The sb command.

use clap::Parser;
use sb_cli::{Flow, Session, parse_host};
use sb_driver_api::RefreshScope;
use tokio::io::{AsyncBufReadExt, BufReader};

/// Switchboard text client. Run with no command for an interactive session, or give one
/// command to run it and exit, for example: sb --x32 192.168.1.50 get ch/01/fader
#[derive(Parser)]
#[command(version)]
struct Args {
    /// X32 address, optionally with :PORT. Can also be set with the SB_X32 environment variable.
    #[arg(long, env = "SB_X32")]
    x32: Option<String>,
    /// Start a built-in fake X32 and connect to it.
    #[arg(long, conflicts_with = "x32")]
    mock: bool,
    /// Device ID used in parameter IDs.
    #[arg(long, default_value = "x32-main")]
    device_id: String,
    /// Do not ask for confirmation of dangerous actions such as main mute or scene recall.
    #[arg(long)]
    yes: bool,
    /// Do not print a prompt in interactive mode.
    #[arg(long)]
    no_prompt: bool,
    /// Command to run once, for example: get ch/01/fader
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<String>,
}

fn print(lines: &[String]) {
    for l in lines {
        println!("{l}");
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mut s = Session::new(args.device_id.clone());
    s.assume_yes = args.yes;
    let one_shot = !args.command.is_empty();
    // One-shot commands load only what they need; interactive sessions load everything.
    let load = if one_shot { None } else { Some(RefreshScope::All) };
    let addr = if args.mock {
        Some(s.start_mock().await.map_err(anyhow::Error::msg)?)
    } else if let Some(h) = &args.x32 {
        Some(parse_host(h).map_err(anyhow::Error::msg)?)
    } else {
        None
    };
    if let Some(a) = addr {
        let lines = s.connect(a, load).await;
        if !one_shot || !s.connected() {
            print(&lines);
        }
        if !s.connected() {
            std::process::exit(1);
        }
    }

    if one_shot {
        let line = args.command.join(" ");
        let watching = line.trim_start().starts_with("watch");
        let (_, out) = s.run(&line).await;
        print(&out);
        if watching {
            loop {
                tokio::select! {
                    e = s.next_event() => match e {
                        Some(e) => print(&s.describe_event(&e)),
                        None => break,
                    },
                    _ = tokio::signal::ctrl_c() => break,
                }
            }
        }
        return Ok(());
    }

    if !s.connected() {
        println!("Not connected. Type connect HOST, or connect mock to try a fake console. Type help for commands.");
    } else {
        println!("Type help for commands.");
    }
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let prompt = || {
        if !args.no_prompt {
            use std::io::Write;
            print!("sb> ");
            let _ = std::io::stdout().flush();
        }
    };
    prompt();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { break };
                let (flow, out) = s.run(&line).await;
                print(&out);
                if flow == Flow::Quit {
                    break;
                }
                prompt();
            }
            e = s.next_event() => {
                if let Some(e) = e {
                    let out = s.describe_event(&e);
                    if !out.is_empty() {
                        println!();
                        print(&out);
                        prompt();
                    }
                }
            }
        }
    }
    Ok(())
}
