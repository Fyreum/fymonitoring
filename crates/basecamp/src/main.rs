use std::process::ExitCode;

use fy_protocol::{Build, PROTOCOL_VERSION};

/// Build-Nummer dieses Binaries, gesetzt über `FY_BUILD` beim Kompilieren.
pub const BUILD: Build = Build::parse_const(env!("FY_BUILD"));

const USAGE: &str = "\
fybasecamp – FyMonitoring Basecamp

Verwendung:
  fybasecamp serve [--config <pfad>]   Basecamp mit Web-UI starten
  fybasecamp fingerprint               Eigenen Zertifikats-Fingerprint anzeigen
  fybasecamp version                   Version anzeigen
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("version" | "--version" | "-V") => {
            println!("fybasecamp {BUILD} (protocol {PROTOCOL_VERSION})");
            ExitCode::SUCCESS
        }
        Some(cmd @ ("serve" | "fingerprint")) => {
            eprintln!("fybasecamp {cmd}: noch nicht implementiert");
            ExitCode::FAILURE
        }
        Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
