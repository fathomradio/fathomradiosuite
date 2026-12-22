use std::io::{self, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // These print as they go.
    if let Some(run) = args
        .first()
        .and_then(|name| fathomdigital_cli::printing(name))
    {
        let mut stdout = io::stdout();
        if let Err(e) = run(&args[1..], &mut stdout) {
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
