//! `ours-basecheck <Resource>`: checks a Resource folder against the VS22 table and prints the table rows of
//! that folder (to regenerate `VS22_KEY_FILES` for a new base).

// CLI output is this program's job.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use ours_basecheck::{VS22_KEY_FILES, check, find_ci, sha256_hex};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(resource) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: ours-basecheck <Resource folder>");
        return ExitCode::from(2);
    };
    let report = check(&resource, VS22_KEY_FILES);
    for (path, outcome) in &report.files {
        println!("{path}: {outcome:?}");
    }
    println!();
    println!("Table rows for this folder:");
    for k in VS22_KEY_FILES {
        match find_ci(&resource, k.path)
            .map(|p| (std::fs::metadata(&p).map(|m| m.len()), sha256_hex(&p)))
        {
            Some((Ok(size), Ok(hash))) => {
                println!(
                    "    KeyFile {{ path: \"{}\", size: {size}, sha256: \"{hash}\" }},",
                    k.path
                )
            }
            _ => println!("    // {}: missing or unreadable", k.path),
        }
    }
    if report.is_match() {
        println!("\nVS22: all {} key files match", report.files.len());
        ExitCode::SUCCESS
    } else {
        println!(
            "\nNOT VS22: {} of {} key files differ",
            report.mismatches().count(),
            report.files.len()
        );
        ExitCode::from(1)
    }
}
