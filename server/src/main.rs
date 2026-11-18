//! `ezber-server`: serve a data directory, and manage its users. See `server/README.md` for running it behind an HTTPS proxy.

use std::io::{IsTerminal as _, Read as _, Write as _};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Parser, Subcommand};
use ezber_server::{
    SERVER_LISTEN_DEFAULT, ServerError, ServerLimits, ServerPaths, ServerStats,
    USER_PASSWORD_LEN_MIN, serve, user_add, user_names, user_password, user_remove,
};
use ezber_sync::protocol::protocol_password_from_file;

#[derive(Parser)]
#[command(name = "ezber-server", about = "The Ezber sync server")]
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

/// Where a password comes from: never the command line, where it would stay in the shell's history and show in the process list.
#[derive(Args)]
struct PasswordFrom {
    /// A file holding the password (one line); without it, the password is read from standard input.
    #[arg(long)]
    password_file: Option<PathBuf>,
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
    /// Add a user: 1 to 32 lowercase letters, digits, - and _.
    Add {
        #[command(flatten)]
        data: DataDir,
        name: String,
        #[command(flatten)]
        password: PasswordFrom,
    },
    /// Give a user a new password; the old one is refused at once, on every device.
    Password {
        #[command(flatten)]
        data: DataDir,
        name: String,
        #[command(flatten)]
        password: PasswordFrom,
    },
    /// Remove a user; their data stays in the data directory.
    Remove {
        #[command(flatten)]
        data: DataDir,
        name: String,
    },
    /// List the users.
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

fn password_read(from: &PasswordFrom) -> Result<String, ServerError> {
    let text = match &from.password_file {
        Some(path) => std::fs::read_to_string(path).map_err(|source| ServerError::Io {
            path: path.clone(),
            source,
        })?,
        None => {
            let mut text = String::new();
            // Asked for when a person is at the terminal; it shows as it is typed (hiding it would need a terminal library).
            if std::io::stdin().is_terminal() {
                eprint!(
                    "password (shown as you type; at least {USER_PASSWORD_LEN_MIN} characters): "
                );
                std::io::stdin()
                    .read_line(&mut text)
                    .map_err(|source| ServerError::Io {
                        path: Path::new("standard input").to_path_buf(),
                        source,
                    })?;
                return protocol_password_from_file(&text)
                    .ok_or_else(|| ServerError::User("the password is empty".to_string()));
            }
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|source| ServerError::Io {
                    path: Path::new("standard input").to_path_buf(),
                    source,
                })?;
            text
        }
    };
    protocol_password_from_file(&text)
        .ok_or_else(|| ServerError::User("the password is empty".to_string()))
}

/// What to say when listening on `address`: a warning unless it is this machine's only.
fn listen_warning(address: SocketAddr) -> Option<&'static str> {
    (!address.ip().is_loopback()).then_some(
        "warning: listening beyond this machine; connections are unencrypted, passwords and data included, unless a proxy in front provides HTTPS",
    )
}

fn run(command: &Command) -> Result<(), ServerError> {
    match command {
        Command::Serve { data, listen } => serve(
            paths(data)?,
            listen,
            ServerLimits::DEFAULT,
            Arc::new(ServerStats::default()),
            |address| {
                println!("ezber-server: listening on http://{address}");
                if let Some(warning) = listen_warning(address) {
                    eprintln!("ezber-server: {warning}");
                }
                // A failed flush loses only this line; the server goes on.
                if let Err(error) = std::io::stdout().flush() {
                    eprintln!("ezber-server: writing to stdout: {error}");
                }
            },
        ),
        Command::User { command } => match command {
            UserCommand::Add {
                data,
                name,
                password,
            } => user_add(&paths(data)?, name, &password_read(password)?),
            UserCommand::Password {
                data,
                name,
                password,
            } => user_password(&paths(data)?, name, &password_read(password)?),
            UserCommand::Remove { data, name } => {
                let paths = paths(data)?;
                user_remove(&paths, name)?;
                println!(
                    "removed {name}; their data is kept in {} (adding {name} again gives it back; delete that directory, with the server stopped, to delete it)",
                    paths.user(name).dir.display()
                );
                Ok(())
            }
            UserCommand::List { data } => {
                for name in user_names(&paths(data)?)? {
                    println!("{name}");
                }
                Ok(())
            }
        },
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    ezber_server::files_private();
    match run(&cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        // The data directory unusable is the machine's state, which the operator can fix.
        Err(error @ (ServerError::User(_) | ServerError::Io { .. })) => {
            eprintln!("ezber-server: {error}");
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
