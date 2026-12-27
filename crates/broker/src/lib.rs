//! The reference broker. It speaks the protocol and knows no client app and no adapter.
mod broker;
pub use em_peer as peer;
pub mod server;
pub use broker::*;
