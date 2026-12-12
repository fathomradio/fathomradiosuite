// SPDX-License-Identifier: GPL-2.0-or-later

//! Command-line entry point for the modem, the simulator, and the host interface.
//!
//! `sim`, `tx-file`, `rx`, and `serve` are accepted and do not run the modem yet.

#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "thalweg",
    version,
    about = "HF data modem and broadcast file transfer",
    subcommand_required = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the channel simulator.
    Sim,
    /// Send a file as a broadcast.
    TxFile,
    /// Receive.
    Rx,
    /// Serve the host interface.
    Serve,
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Sim | Command::TxFile | Command::Rx | Command::Serve => {
            println!("not implemented yet");
        }
    }
}
