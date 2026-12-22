// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs the fake SQ so you can try sb without a console.

use clap::Parser;
use sb_driver_mock::{MockSq, MockSqOptions};

/// A fake Allen and Heath SQ for testing Switchboard. It speaks MIDI over TCP.
#[derive(Parser)]
struct Args {
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:51325")]
    bind: std::net::SocketAddr,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mock = MockSq::start(MockSqOptions { bind: args.bind }).await?;
    println!("Mock SQ listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
