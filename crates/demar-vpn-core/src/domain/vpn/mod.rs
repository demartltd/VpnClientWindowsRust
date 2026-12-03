//! VPN domain — profiles, reachability, connect timeouts, TUN routing.

mod profile;
mod reach;
mod timeouts;
pub mod tun;

pub use profile::{
    ApiBypassRuleSet, ProxyProfile, ServerProfile, ServerProtocol, ServerTier,
};
pub use reach::{ServerReachState, ServerReachStatus};
pub use timeouts::{ConnectTimeouts, SingBoxDiag};
