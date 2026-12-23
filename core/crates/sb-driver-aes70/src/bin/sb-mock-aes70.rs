// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Runs a fake AES70 device so you can try Switchboard without one.

use clap::Parser;
use sb_driver_aes70::Kind;
use sb_driver_aes70::fake::{FakeAes70, FakeObject};

/// A fake AES70 device with a few channels, for testing Switchboard.
#[derive(Parser)]
struct Args {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = Args::parse();
    let mut objects = Vec::new();
    for n in 1..=4u32 {
        let mut g = FakeObject::new(1000 + n * 10, Kind::Gain, &format!("Channel {n} gain"));
        g.container = 110;
        let mut m = FakeObject::new(1001 + n * 10, Kind::Mute, &format!("Channel {n} mute"));
        m.container = 110;
        objects.push(g);
        objects.push(m);
    }
    objects.push(FakeObject::new(2000, Kind::LevelSensor, "Main output level"));
    let mock = FakeAes70::start(objects, vec![(110, 100, "Inputs".into())]).await?;
    println!("Mock AES70 device listening on {}", mock.addr());
    println!("Press Control C to stop.");
    tokio::signal::ctrl_c().await?;
    println!("Stopped.");
    Ok(())
}
