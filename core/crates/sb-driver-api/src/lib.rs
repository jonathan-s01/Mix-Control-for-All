// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Driver interface (spec section 6).
//!
//! Differences from the illustrative trait in spec 6.2, recorded in the decision log:
//! `tree()` returns an `Arc<ParamTree>` snapshot because the tree can change at runtime
//! (channel renames), and drivers expose `value()` so a client can read the current model
//! without keeping its own copy.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sb_model::{ParamTree, Value};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

/// What a driver can do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Can discover devices on the network.
    pub discovery: bool,
    /// Can stream meters.
    pub meters: bool,
    /// Has scenes.
    pub scenes: bool,
}

/// Per-device configuration given to `connect`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceConfig {
    /// Device slug, for example `x32-main`.
    pub device_id: String,
    /// Network address of the device.
    pub address: SocketAddr,
    /// Maximum outgoing messages per second. `None` uses the driver default.
    pub max_messages_per_second: Option<u32>,
}

/// Where a value change came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A set from this app (optimistic update).
    Local,
    /// Reported by the device: its own surface or another app.
    Device,
}

/// Connection health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Connected and responding.
    Connected,
    /// Responding but with problems.
    Degraded,
    /// Not responding; the driver is retrying.
    Lost,
}

/// Log level for driver log events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    /// Debug detail.
    Debug,
    /// Normal information.
    Info,
    /// Something unexpected.
    Warn,
    /// Something failed.
    Error,
}

/// Events a driver sends to the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum DriverEvent {
    /// A parameter value changed.
    ValueChanged {
        /// Parameter path.
        path: String,
        /// New value.
        value: Value,
        /// Where it came from.
        source: Source,
    },
    /// The tree changed (for example a channel name changed, so spoken names changed).
    TreeChanged,
    /// A meter frame: strip group paths and levels in dBFS (None is silence).
    MeterFrame(Vec<(String, Option<f64>)>),
    /// Connection health changed.
    Health(Health),
    /// A log line.
    Log(LogLevel, String),
}

/// Channel on which a driver publishes events.
pub type EventSink = mpsc::UnboundedSender<DriverEvent>;

/// How much to re-read from the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshScope {
    /// Everything.
    All,
    /// Parameters under a path prefix, for example `ch/01`.
    Prefix(String),
}

/// Meter streaming request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeterRequest {
    /// Start streaming meters for parameters under these prefixes.
    Start(Vec<String>),
    /// Stop all meters.
    Stop,
}

/// Driver errors. Messages are written to be spoken.
#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    /// The device did not answer.
    #[error("The device at {0} did not answer.")]
    NoResponse(SocketAddr),
    /// The path is not a parameter of this device.
    #[error("There is no parameter called {0}.")]
    UnknownParam(String),
    /// The value is the wrong type or out of range.
    #[error("{0}")]
    BadValue(String),
    /// The parameter is read only.
    #[error("{0} is read only.")]
    ReadOnly(String),
    /// Not connected.
    #[error("Not connected.")]
    NotConnected,
    /// The driver does not support this.
    #[error("This device does not support {0}.")]
    Unsupported(&'static str),
    /// Network error.
    #[error("Network error: {0}")]
    Io(#[from] std::io::Error),
}

/// Result type for drivers.
pub type Result<T> = std::result::Result<T, DriverError>;

/// A device driver (spec 6.2).
#[async_trait]
pub trait Driver: Send + Sync {
    /// Driver kind, for example `x32`.
    fn kind(&self) -> &'static str;
    /// What this driver can do.
    fn capabilities(&self) -> Capabilities;
    /// Connects, starts keep-alive and reconnect handling, and loads initial values.
    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()>;
    /// Disconnects and stops background tasks.
    async fn disconnect(&mut self) -> Result<()>;
    /// Current parameter tree.
    fn tree(&self) -> Arc<ParamTree>;
    /// Current value of a parameter, if known.
    fn value(&self, path: &str) -> Option<Value>;
    /// Sets a value (optimistic: emits `ValueChanged` with `Source::Local` straight away).
    async fn set(&self, path: &str, value: Value) -> Result<()>;
    /// Fires a trigger parameter.
    async fn trigger(&self, path: &str) -> Result<()>;
    /// Re-reads values from the device.
    async fn refresh(&self, scope: RefreshScope) -> Result<()>;
    /// Starts or stops meters.
    async fn meters(&self, req: MeterRequest) -> Result<()>;
}

/// A device found on the network.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    /// Driver kind.
    pub kind: String,
    /// Address to connect to.
    pub address: SocketAddr,
    /// Name the device reports.
    pub name: String,
    /// Model.
    pub model: String,
    /// Firmware version.
    pub firmware: String,
}

/// Network discovery.
#[async_trait]
pub trait DiscoveryProvider: Send + Sync {
    /// Looks for devices for up to `timeout`.
    async fn discover(&self, timeout: Duration) -> Vec<DiscoveredDevice>;
}
