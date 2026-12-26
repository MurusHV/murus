// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! `murus-config` command-line entry point.
//!
//! Subcommands:
//! * `validate <config.toml> [--stub <raw-stub.bin>] [--shim <raw-shim.bin>]` — validate only.
//! * `generate <config.toml> --out-dir <dir> --stub <raw-stub.bin>` —
//!   validate, wrap guest images, and write `murus_config.rs`.

use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!(
        "usage:\n  murus-config validate <config.toml> [--stub <raw-stub.bin>] [--shim <raw-shim.bin>]\n  murus-config generate <config.toml> --out-dir <dir> --stub <raw-stub.bin>"
    );
    std::process::exit(2);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        usage();
    };
    match cmd.as_str() {
        "validate" => {
            let Some(config) = args.get(1) else {
                usage();
            };
            let stub = find_opt(&args, "--stub").map(PathBuf::from);
            let shim = find_opt(&args, "--shim").map(PathBuf::from);
            match murus_config::load_with_shim(
                PathBuf::from(config).as_path(),
                stub.as_deref(),
                shim.as_deref(),
            ) {
                Ok(loaded) => {
                    println!(
                        "OK hash=0x{:016x} vms={}",
                        loaded.hash,
                        loaded.config.vms.len()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    println!("CONFIG ERROR {}: {}", e.code_string(), e);
                    ExitCode::from(1)
                }
            }
        }
        "generate" => {
            let Some(config) = args.get(1) else {
                usage();
            };
            let Some(out_dir) = find_opt(&args, "--out-dir").map(PathBuf::from) else {
                usage();
            };
            let Some(stub) = find_opt(&args, "--stub").map(PathBuf::from) else {
                usage();
            };
            match murus_config::generate(PathBuf::from(config).as_path(), &stub, &out_dir) {
                Ok(summary) => {
                    eprintln!(
                        "generated {} VMs, hash=0x{:016x}",
                        summary.vms, summary.hash
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("CONFIG ERROR {}: {}", e.code_string(), e);
                    ExitCode::from(1)
                }
            }
        }
        _ => usage(),
    }
}

fn find_opt(args: &[String], name: &str) -> Option<String> {
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == name {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}
