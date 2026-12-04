//! VPN connection state — parity C# `VpnState`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VpnStateKind {
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnState {
    pub kind: VpnStateKind,
    pub message: String,
}

impl VpnState {
    pub fn disconnected() -> Self {
        Self {
            kind: VpnStateKind::Disconnected,
            message: String::new(),
        }
    }

    pub fn connecting() -> Self {
        Self {
            kind: VpnStateKind::Connecting,
            message: String::new(),
        }
    }

    pub fn connected() -> Self {
        Self {
            kind: VpnStateKind::Connected,
            message: String::new(),
        }
    }

    pub fn disconnecting() -> Self {
        Self {
            kind: VpnStateKind::Disconnecting,
            message: String::new(),
        }
    }

    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            kind: VpnStateKind::Error,
            message: msg.into(),
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self.kind,
            VpnStateKind::Connecting | VpnStateKind::Disconnecting
        )
    }
}
