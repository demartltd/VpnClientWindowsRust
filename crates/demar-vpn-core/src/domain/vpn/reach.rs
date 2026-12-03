//! Server reachability — parity C# `ServerReachState`.

use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerReachStatus {
    Checking,
    Online,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerReachState {
    pub status: ServerReachStatus,
    pub latency_ms: Option<i32>,
    pub tls_ms: Option<i32>,
}

impl ServerReachState {
    pub const fn checking() -> Self {
        Self {
            status: ServerReachStatus::Checking,
            latency_ms: None,
            tls_ms: None,
        }
    }

    pub const fn offline() -> Self {
        Self {
            status: ServerReachStatus::Offline,
            latency_ms: None,
            tls_ms: None,
        }
    }

    pub fn format_ms(ms: Option<i32>) -> String {
        match ms {
            Some(v) => format!("~{v}ms"),
            None => "n/a".into(),
        }
    }

    pub fn from_probes(tcp_ms: i32, ping_ms: i32) -> Self {
        let tcp_ok = tcp_ms >= 0;
        let ping_ok = ping_ms >= 0;
        if !tcp_ok && !ping_ok {
            return Self::offline();
        }
        Self {
            status: ServerReachStatus::Online,
            latency_ms: tcp_ok.then_some(tcp_ms),
            tls_ms: ping_ok.then_some(ping_ms),
        }
    }

    pub fn to_cache_json(&self) -> Option<Value> {
        if self.status == ServerReachStatus::Checking
            && self.latency_ms.is_none()
            && self.tls_ms.is_none()
        {
            return None;
        }
        let mut obj = Map::new();
        obj.insert(
            "status".into(),
            Value::String(
                if self.status == ServerReachStatus::Offline {
                    "Offline"
                } else {
                    "Online"
                }
                .into(),
            ),
        );
        if let Some(tcp) = self.latency_ms {
            obj.insert("latencyMs".into(), json!(tcp));
        }
        if let Some(tls) = self.tls_ms {
            obj.insert("tlsMs".into(), json!(tls));
        }
        Some(Value::Object(obj))
    }

    pub fn from_cache_json(obj: &Map<String, Value>) -> Option<Self> {
        let status = match obj.get("status").and_then(|v| v.as_str())? {
            "Offline" => ServerReachStatus::Offline,
            "Online" => ServerReachStatus::Online,
            _ => return None,
        };
        Some(Self {
            status,
            latency_ms: opt_ms(obj, "latencyMs"),
            tls_ms: opt_ms(obj, "tlsMs"),
        })
    }

    pub fn encode_cache(map: &[(String, ServerReachState)]) -> String {
        let mut root = Map::new();
        for (id, state) in map {
            if let Some(json) = state.to_cache_json() {
                root.insert(id.clone(), json);
            }
        }
        Value::Object(root).to_string()
    }

    pub fn decode_cache(json: &str) -> Vec<(String, ServerReachState)> {
        let mut out = Vec::new();
        let Ok(Value::Object(root)) = serde_json::from_str(json) else {
            return out;
        };
        for (key, node) in root {
            let Value::Object(obj) = node else { continue };
            if let Some(state) = Self::from_cache_json(&obj) {
                out.push((key, state));
            }
        }
        out
    }
}

fn opt_ms(obj: &Map<String, Value>, key: &str) -> Option<i32> {
    match obj.get(key)? {
        Value::Number(n) => n.as_i64().map(|v| v as i32).filter(|&v| v >= 0),
        Value::String(s) => s.parse().ok().filter(|&v: &i32| v >= 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_cache() {
        let state = ServerReachState::from_probes(40, 55);
        let enc = ServerReachState::encode_cache(&[("a".into(), state.clone())]);
        let dec = ServerReachState::decode_cache(&enc);
        assert_eq!(dec.len(), 1);
        assert_eq!(dec[0].0, "a");
        assert_eq!(dec[0].1, state);
    }
}
