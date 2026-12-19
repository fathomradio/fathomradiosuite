use std::io::{self, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The packet monitor prints frames as they arrive.
    if args.first().map(String::as_str) == Some("packet") {
        let mut stdout = io::stdout();
        if let Err(e) = fathomdigital_cli::packet::run(&args[1..], &mut stdout) {
            let _ = writeln!(io::stderr(), "{e}");
            std::process::exit(1);
        }
        return;
    }
    let exit = fathomdigital_cli::command(&args);
    let _ = write!(io::stdout(), "{}", exit.stdout);
    let _ = write!(io::stderr(), "{}", exit.stderr);
    std::process::exit(exit.code);
}
