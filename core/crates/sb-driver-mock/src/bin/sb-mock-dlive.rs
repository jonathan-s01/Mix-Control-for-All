// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs the fake dLive so you can try sb without a console.

use clap::Parser;
use sb_driver_mock::{MockDlive, MockDliveOptions};

/// A fake Allen and Heath dLive for testing Switchboard. It speaks MIDI over TCP.
#[derive(Parser)]
struct Args {
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:51325")]
    bind: std::net::SocketAddr,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mock = MockDlive::start(MockDliveOptions { bind: args.bind }).await?;
    println!("Mock dLive listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
