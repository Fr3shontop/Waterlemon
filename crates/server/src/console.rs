//! Commands that the administrator types while the server runs.

use std::io::{self, ErrorKind};
use std::thread;

use tokio::sync::mpsc::Sender;
use tracing::warn;

/// Passes every line of the standard input on to the game until the input or the
/// game ends.
///
/// Nobody waits for the end of the thread: reading cannot be interrupted, and the
/// administrator may never type anything again.
pub fn read_commands(game: Sender<String>) -> io::Result<()> {
    let read = move || {
        for line in io::stdin().lines() {
            match line {
                Ok(line) => {
                    if game.blocking_send(line).is_err() {
                        return;
                    }
                }
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    warn!("a line from the console is ignored, because it is not valid text");
                }
                Err(error) => {
                    warn!(%error, "cannot read any more commands from the console");
                    return;
                }
            }
        }
    };
    thread::Builder::new().name("console".into()).spawn(read)?;
    Ok(())
}
