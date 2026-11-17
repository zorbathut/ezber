//! `ezber-server`: serve a data directory, and manage its tokens and mailbox. See `server/README.md` for running it behind a reverse proxy.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use ezber_server::{
    SERVER_LISTEN_DEFAULT, ServerError, ServerPaths, mailbox_renew, serve, token_add, token_labels,
    token_revoke,
};

#[derive(Parser)]
#[command(name = "ezber-server", about = "The Ezber sync server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct DataDir {
    /// Absolute path of the server's data directory (one user's).
    #[arg(long)]
    data_dir: PathBuf,
}

#[derive(Subcommand)]
enum Command {
    /// Serve plain HTTP on this machine, for a reverse proxy to put TLS in front of.
    Serve {
        #[command(flatten)]
        data: DataDir,
        /// The address to listen on.
        #[arg(long, default_value = SERVER_LISTEN_DEFAULT)]
        listen: String,
    },
    /// Manage the devices' tokens.
    Token {
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// Give the mailbox a new id, keeping its events: every device starts again from its first event and sends every event it holds. Run it after restoring the data directory from a backup.
    MailboxRenew {
        #[command(flatten)]
        data: DataDir,
    },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Add a token for a device and print it, this once.
    Add {
        #[command(flatten)]
        data: DataDir,
        label: String,
    },
    /// Revoke a device's token; its next request is refused.
    Revoke {
        #[command(flatten)]
        data: DataDir,
        label: String,
    },
    /// List the tokens' labels.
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

fn run(command: &Command) -> Result<(), ServerError> {
    match command {
        Command::Serve { data, listen } => serve(paths(data)?, listen, |address| {
            println!("ezber-server: listening on http://{address}");
            // A failed flush loses only this line; the server goes on.
            if let Err(error) = std::io::stdout().flush() {
                eprintln!("ezber-server: writing to stdout: {error}");
            }
        }),
        Command::Token { command } => match command {
            TokenCommand::Add { data, label } => {
                let token = token_add(&paths(data)?, label)?;
                println!("{token}");
                eprintln!(
                    "the token for {label:?}; it is shown only now. Put it in a file on the device and give the file to `ezber-cli sync-setup --token-file`."
                );
                Ok(())
            }
            TokenCommand::Revoke { data, label } => token_revoke(&paths(data)?, label),
            TokenCommand::List { data } => {
                for label in token_labels(&paths(data)?)? {
                    println!("{label}");
                }
                Ok(())
            }
        },
        Command::MailboxRenew { data } => {
            let id = mailbox_renew(&paths(data)?)?;
            println!(
                "the mailbox is now {id}; every device starts again from its first event at its next sync"
            );
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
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
