use std::io::{self, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exit = fathomdigital_cli::command(&args);
    let _ = write!(io::stdout(), "{}", exit.stdout);
    let _ = write!(io::stderr(), "{}", exit.stderr);
    std::process::exit(exit.code);
}
