// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs the fake WING so you can try sb without a console.

use clap::Parser;
use sb_driver_mock::{MockWing, MockWingOptions};

/// A fake Behringer WING for testing Switchboard. It answers OSC on UDP.
#[derive(Parser)]
struct Args {
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:2223")]
    bind: std::net::SocketAddr,
    /// Fill the first channels with demo names.
    #[arg(long)]
    demo_names: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mock = MockWing::start(MockWingOptions {
        bind: args.bind,
        demo_names: args.demo_names,
        ..Default::default()
    })
    .await?;
    println!("Mock WING listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
