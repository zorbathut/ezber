//! `shuhari-server`: serve a data directory, and manage its users. See `server/README.md` for running it behind an HTTPS proxy.

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use shuhari_server::{
    SERVER_LISTEN_DEFAULT, ServerError, ServerLimits, ServerPaths, serve, user_add, user_list,
    user_remove, user_reset,
};

#[derive(Parser)]
#[command(name = "shuhari-server", about = "The Shuhari sync server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct DataDir {
    /// Absolute path of the server's data directory.
    #[arg(long)]
    data_dir: PathBuf,
}

#[derive(Subcommand)]
enum Command {
    /// Serve plain HTTP, for a proxy in front to put HTTPS around. Each start draws new mailbox ids, after which every device exchanges everything once. Never replace the data directory while it runs: stop, restore, start.
    Serve {
        #[command(flatten)]
        data: DataDir,
        /// The address to listen on; one other than this machine's is served unencrypted unless a proxy provides TLS.
        #[arg(long, default_value = SERVER_LISTEN_DEFAULT)]
        listen: String,
    },
    /// Manage the users.
    User {
        #[command(subcommand)]
        command: UserCommand,
    },
}

#[derive(Subcommand)]
enum UserCommand {
    /// Add a user (1 to 32 lowercase letters, digits, - and _), and print the setup code their first device sets the account up with.
    Add {
        #[command(flatten)]
        data: DataDir,
        name: String,
    },
    /// Delete a user's data and print a new setup code: every device is refused until the account is set up again, with a new key, and the devices join it again (for a forgotten password, or a lost device).
    Reset {
        #[command(flatten)]
        data: DataDir,
        name: String,
    },
    /// Remove a user and delete their data.
    Remove {
        #[command(flatten)]
        data: DataDir,
        name: String,
    },
    /// List the users and whether each account is set up.
    List {
        #[command(flatten)]
        data: DataDir,
    },
}

fn paths(data: &DataDir) -> Result<ServerPaths, ServerError> {
    if !data.data_dir.is_absolute() {
        return Err(ServerError::User(format!(
            "--data-dir must be an absolute path, got {}",
            data.data_dir.display()
        )));
    }
    Ok(ServerPaths::new(&data.data_dir))
}

/// What to say when listening on `address`: a warning unless it is this machine's only.
fn listen_warning(address: SocketAddr) -> Option<&'static str> {
    (!address.ip().is_loopback()).then_some(
        "warning: listening beyond this machine; connections are unencrypted unless a proxy in front provides HTTPS (the data is sealed on the devices, but the secret a device signs in with is not)",
    )
}

/// Prints a setup code alone on its first line, for a script to read, and what to do with it.
fn setup_code_print(name: &str, code: &str) {
    println!("{code}");
    println!(
        "Give this setup code to {name}: their first device sets the account up with it and the password they choose there, and it is used up then."
    );
}

fn run(command: &Command) -> Result<(), ServerError> {
    match command {
        Command::Serve { data, listen } => {
            serve(paths(data)?, listen, ServerLimits::DEFAULT, |address| {
                println!("shuhari-server: listening on http://{address}");
                if let Some(warning) = listen_warning(address) {
                    eprintln!("shuhari-server: {warning}");
                }
                // A failed flush loses only this line; the server goes on.
                if let Err(error) = std::io::stdout().flush() {
                    eprintln!("shuhari-server: writing to stdout: {error}");
                }
            })
        }
        Command::User { command } => match command {
            UserCommand::Add { data, name } => {
                setup_code_print(name, &user_add(&paths(data)?, name)?);
                Ok(())
            }
            UserCommand::Reset { data, name } => {
                setup_code_print(name, &user_reset(&paths(data)?, name)?);
                Ok(())
            }
            UserCommand::Remove { data, name } => user_remove(&paths(data)?, name),
            UserCommand::List { data } => {
                for user in user_list(&paths(data)?)? {
                    println!("{} {}", user.name, user.state.word());
                }
                Ok(())
            }
        },
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    shuhari_server::files_private();
    match run(&cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        // The data directory unusable is the machine's state, which the operator can fix.
        Err(error @ (ServerError::User(_) | ServerError::Io { .. })) => {
            eprintln!("shuhari-server: {error}");
            ExitCode::FAILURE
        }
        // Another process (a running server, a backup) holding server.db for longer than a command waits: try again.
        Err(ServerError::Sqlite(rusqlite::Error::SqliteFailure(error, _)))
            if error.code == rusqlite::ErrorCode::DatabaseBusy =>
        {
            eprintln!("shuhari-server: server.db is busy: another process holds it; try again");
            ExitCode::FAILURE
        }
        Err(error) => panic!("internal error: {error:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_beyond_this_machine_is_warned_of() {
        for address in ["127.0.0.1:8470", "[::1]:8470"] {
            assert_eq!(listen_warning(address.parse().unwrap()), None, "{address}");
        }
        for address in ["0.0.0.0:8470", "192.168.1.10:8470", "[::]:8470"] {
            assert!(
                listen_warning(address.parse().unwrap()).is_some(),
                "{address}"
            );
        }
    }
}
