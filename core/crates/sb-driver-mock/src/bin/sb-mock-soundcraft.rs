// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs the fake Soundcraft Ui24R so you can try sb without a mixer.

use clap::Parser;
use sb_driver_mock::{MockSoundcraft, MockSoundcraftOptions};

/// A fake Soundcraft Ui24R for testing Switchboard. It speaks the mixer's WebSocket.
#[derive(Parser)]
struct Args {
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:8080")]
    bind: std::net::SocketAddr,
    /// Fill the first inputs with demo names.
    #[arg(long)]
    demo_names: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mock = MockSoundcraft::start(MockSoundcraftOptions {
        bind: args.bind,
        demo_names: args.demo_names,
        ..Default::default()
    })
    .await?;
    println!("Mock Soundcraft Ui24R listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
