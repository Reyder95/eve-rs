//! Opening the ports the server listens on.

use std::io;
use std::net::SocketAddr;
use std::process;

use tokio::net::TcpListener;

/// Stops the server if the port can't be used. `setting` says where to pick another port, if that's
/// possible.
pub async fn listen(address: SocketAddr, what: &str, setting: Option<&str>) -> TcpListener {
    match TcpListener::bind(address).await {
        Ok(listener) => {
            println!("Listening for {what} on {address}");
            listener
        }
        Err(error) => {
            if error.kind() == io::ErrorKind::AddrInUse {
                println!(
                    "Couldn't listen for {what} on {address}: something else is already using it."
                );

                match setting {
                    Some(setting) => println!("Stop the other server, or pick another {setting}."),
                    None => println!("Stop the other server. The client can't use another port."),
                }
            } else {
                println!("Couldn't listen for {what} on {address}: {error}");
            }

            process::exit(1);
        }
    }
}
