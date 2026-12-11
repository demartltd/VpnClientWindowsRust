//! Named-pipe RPC frames — GUI server, daemon client (Throne-style).

mod frame;
pub mod protocol;

pub use frame::{read_req, read_rsp, write_req, write_rsp, FrameError, MAX_BODY};
pub use protocol::*;
