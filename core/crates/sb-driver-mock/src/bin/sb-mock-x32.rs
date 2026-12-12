// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs the fake X32 so you can try sb without a console.

use clap::Parser;
use sb_driver_mock::{MockX32, MockX32Options};

/// A fake Behringer X32 for testing Switchboard. It answers OSC on UDP like the real console.
#[derive(Parser)]
struct Args {
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:10023")]
    bind: std::net::SocketAddr,
    /// Fill the first channels and scenes with demo names.
    #[arg(long)]
    demo_names: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let opts = MockX32Options {
        bind: args.bind,
        demo_names: args.demo_names,
        ..Default::default()
    };
    let mock = MockX32::start(opts).await?;
    println!("Mock X32 listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
