//! `paseka-plugin-side-hustle`: reads one C12 `Request` line on stdin and writes one `Response`
//! line on stdout; `--version` prints the build identity.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("paseka-plugin-side-hustle {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).is_err() {
        return ExitCode::from(1);
    }
    let response = paseka_plugin_side_hustle::handle_line(&line);
    let Ok(mut bytes) = serde_json::to_vec(&response) else {
        return ExitCode::from(1);
    };
    bytes.push(b'\n');
    let mut out = io::stdout().lock();
    match out.write_all(&bytes).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}
