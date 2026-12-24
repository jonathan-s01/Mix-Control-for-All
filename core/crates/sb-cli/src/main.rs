// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The sb command.

use clap::Parser;
use sb_cli::state::StateFile;
use sb_cli::{Flow, Session, parse_host, server_url};
use sb_driver_api::RefreshScope;
use tokio::io::{AsyncBufReadExt, BufReader};

/// Switchboard text client. Run with no command for an interactive session, or give one
/// command to run it and exit, for example: sb --x32 192.168.1.50 get ch/01/fader
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Connect straight to an X32 at this address, optionally with :PORT. Also SB_X32.
    #[arg(long, env = "SB_X32", conflicts_with = "server")]
    x32: Option<String>,
    /// Connect to a Switchboard server at this address, optionally with :PORT. Also SB_SERVER.
    #[arg(long, env = "SB_SERVER")]
    server: Option<String>,
    /// Start a built-in fake X32 and connect straight to it.
    #[arg(long, conflicts_with_all = ["x32", "server"])]
    mock: bool,
    /// Device ID used in parameter IDs.
    #[arg(long, default_value = "x32-main")]
    device_id: String,
    /// Do not ask for confirmation of dangerous actions when connected straight to a console.
    /// A server always asks.
    #[arg(long)]
    yes: bool,
    /// Do not print a prompt in interactive mode.
    #[arg(long)]
    no_prompt: bool,
    /// Where to keep pairing tokens. Defaults to ~/.config/switchboard/sb-cli.json.
    #[arg(long)]
    state_file: Option<std::path::PathBuf>,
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
    // `sb check-layout FILE`, `sb check-mapping FILE` and `sb check-profile FILE` need no
    // connection: they check a file and print a report that can be pasted back to an AI.
    if let Some(which) = args
        .command
        .first()
        .map(String::as_str)
        .filter(|c| matches!(*c, "check-layout" | "check-mapping" | "check-profile"))
    {
        let Some(path) = args.command.get(1) else {
            eprintln!("Usage: sb {which} FILE");
            std::process::exit(2);
        };
        let text = std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("Could not read {path}: {e}"))?;
        let r = match which {
            "check-layout" => sb_ui::layout_report(&text),
            "check-mapping" => sb_surface::mapping_report(&text, &[]),
            _ => sb_driver_generic::profile_report(&text),
        };
        println!("{}", r.text);
        std::process::exit(if r.ok { 0 } else { 1 });
    }
    let state = match args.state_file.clone().or_else(StateFile::default_path) {
        Some(p) => StateFile::open(&p),
        None => StateFile::in_memory(),
    };
    let mut s = Session::with_state(args.device_id.clone(), state);
    s.assume_yes = args.yes;
    let one_shot = !args.command.is_empty();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();

    if let Some(server) = &args.server {
        let url = server_url(server).map_err(anyhow::Error::msg)?;
        let out = s.connect_server(&url).await;
        if !one_shot || !s.connected() {
            print(&out);
        }
        while s.awaiting_pairing() {
            let Some(code) = lines.next_line().await? else { break };
            let out = s.pair(code.trim()).await;
            if !one_shot || !s.connected() {
                print(&out);
            }
        }
        if !s.connected() {
            std::process::exit(1);
        }
    } else {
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
            let out = s.connect(a, load).await;
            if !one_shot || !s.connected() {
                print(&out);
            }
            if !s.connected() {
                std::process::exit(1);
            }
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
        println!(
            "Not connected. Type connect server HOST, connect HOST for a console, or connect mock to try a fake console. Type help for commands."
        );
    } else {
        println!("Type help for commands.");
    }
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
