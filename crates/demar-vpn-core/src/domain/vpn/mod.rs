//! VPN domain — profiles, reachability, connect timeouts.

mod profile;
mod reach;
mod timeouts;

pub use profile::{
    ApiBypassRuleSet, ProxyProfile, ServerProfile, ServerProtocol, ServerTier,
};
pub use reach::{ServerReachState, ServerReachStatus};
pub use timeouts::{ConnectTimeouts, SingBoxDiag};
