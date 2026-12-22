// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs the fake X Air so you can try sb without a mixer.

use clap::Parser;
use sb_driver_mock::{MockXAir, MockXAirOptions};

/// A fake Behringer X Air (XR18) for testing Switchboard. It answers OSC on UDP.
#[derive(Parser)]
struct Args {
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:10024")]
    bind: std::net::SocketAddr,
    /// Fill the first channels and snapshots with demo names.
    #[arg(long)]
    demo_names: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mock = MockXAir::start(MockXAirOptions {
        bind: args.bind,
        demo_names: args.demo_names,
        ..Default::default()
    })
    .await?;
    println!("Mock X Air listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
