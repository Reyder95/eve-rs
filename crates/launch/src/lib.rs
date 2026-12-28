//! Starting the client safely: check it's set up for this server and can't reach anywhere else,
//! then start it pointed at this server's side servers.
//!
//! The start tool uses this now, and the launcher's Play button will later.

pub mod client;
pub mod firewall;
pub mod server;
pub mod start;
pub mod window;
