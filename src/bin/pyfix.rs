//! Standalone CLI for `alloy-pyfix`: fix Python syntax errors from the terminal.
//!
//! Usage:
//!   pyfix <file.py>           # Print fixed source to stdout
//!   pyfix <file.py> --write   # Rewrite file in-place
//!   pyfix <file.py> --check   # Exit 1 if syntax fixes or suggestions are found

use std::env;
use std::fs;
use std::process;

use alloy_pyfix::{Confidence, fix_source};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("Usage: pyfix <file.py> [--write | --check]");
        process::exit(0);
    }

    let write_in_place = args.iter().any(|a| a == "--write" || a == "-w");
    let check_only = args.iter().any(|a| a == "--check" || a == "-c");
    let Some(path) = args.iter().find(|a| !a.starts_with('-')) else {
        eprintln!("Error: missing input file path");
        process::exit(2);
    };

    let input = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Error reading '{path}': {err}");
            process::exit(2);
        }
    };

    let res = fix_source(&input);

    if check_only {
        for rec in &res.records {
            let tag = match rec.confidence {
                Confidence::High => "FIX",
                Confidence::Suggested => "HINT",
            };
            eprintln!("{path}:{}: [{tag} {}] {}", rec.line, rec.rule, rec.message);
        }
        if res.changed() || !res.suggestions().is_empty() {
            process::exit(1);
        }
        return;
    }

    if write_in_place {
        if res.changed() {
            if let Err(err) = fs::write(path, &res.source) {
                eprintln!("Error writing '{path}': {err}");
                process::exit(2);
            }
        }
        eprintln!("{}", res.summary());
    } else {
        print!("{}", res.source);
    }
}
