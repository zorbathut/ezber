use std::io::{Read, Write};
use std::process::ExitCode;

use fsrs_driver::{Items, Model, PredictRequest, fit, predict};

const USAGE: &str = "\
Usage:
  fsrs-driver fit --model 6|7 --seed N    reads {cards, prefixes} on stdin, writes {parameters, fallback}
  fsrs-driver predict                     reads {parameters, cards, prefixes} on stdin, writes {p}
";

fn flag_value<'a>(args: &'a [String], flag: &str) -> Result<&'a str, String> {
    let position = args
        .iter()
        .position(|arg| arg == flag)
        .ok_or_else(|| format!("missing {flag}"))?;
    args.get(position + 1)
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn run(args: &[String]) -> Result<String, String> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|error| format!("could not read stdin: {error}"))?;
    match args.first().map(String::as_str) {
        Some("fit") => {
            if args.len() != 5 {
                return Err(USAGE.to_string());
            }
            let model = match flag_value(args, "--model")? {
                "6" => Model::Fsrs6,
                "7" => Model::Fsrs7,
                other => return Err(format!("--model must be 6 or 7, got {other}")),
            };
            let seed = flag_value(args, "--seed")?
                .parse::<u64>()
                .map_err(|error| format!("--seed: {error}"))?;
            let items: Items = serde_json::from_str(&input)
                .map_err(|error| format!("invalid request: {error}"))?;
            serde_json::to_string(&fit(model, seed, &items)?).map_err(|error| error.to_string())
        }
        Some("predict") => {
            if args.len() != 1 {
                return Err(USAGE.to_string());
            }
            let request: PredictRequest = serde_json::from_str(&input)
                .map_err(|error| format!("invalid request: {error}"))?;
            serde_json::to_string(&predict(request)?).map_err(|error| error.to_string())
        }
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(output) => {
            if let Err(error) = writeln!(std::io::stdout(), "{output}") {
                eprintln!("fsrs-driver: could not write output: {error}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("fsrs-driver: {message}");
            ExitCode::FAILURE
        }
    }
}
