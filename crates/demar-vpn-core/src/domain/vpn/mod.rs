//! VPN domain — profiles, reachability, connect timeouts, TUN routing.

pub mod plan;
mod profile;
mod reach;
pub mod tags;
mod timeouts;
pub mod tun;

pub use plan::{is_hostname, is_literal_ipv4, SingBoxConnectPlan, SingBoxTunOptions};
pub use profile::{
    ApiBypassRuleSet, ProxyProfile, ServerProfile, ServerProtocol, ServerTier,
};
pub use reach::{ServerReachState, ServerReachStatus};
pub use tags::{SingBoxTags, TunInterface};
pub use timeouts::{ConnectTimeouts, SingBoxDiag};
