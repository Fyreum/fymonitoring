use std::process::ExitCode;

use fy_protocol::{Build, PROTOCOL_VERSION};

/// Build-Nummer dieses Binaries, gesetzt über `FY_BUILD` beim Kompilieren.
pub const BUILD: Build = Build::parse_const(env!("FY_BUILD"));
/// Target-Triple, für das dieses Binary gebaut wurde.
pub const TARGET: &str = env!("FY_TARGET");

const USAGE: &str = "\
fyscout – FyMonitoring Scout

Verwendung:
  fyscout run [--config <pfad>]              Scout starten
  fyscout trust <fingerprint> [--readonly]   Einem Basecamp vertrauen
  fyscout untrust <fingerprint>              Ein Basecamp entfernen
  fyscout fingerprint                        Eigenen Zertifikats-Fingerprint anzeigen
  fyscout version                            Version anzeigen
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("version" | "--version" | "-V") => {
            println!("fyscout {BUILD} (protocol {PROTOCOL_VERSION}, {TARGET})");
            ExitCode::SUCCESS
        }
        Some(cmd @ ("run" | "trust" | "untrust" | "fingerprint")) => {
            eprintln!("fyscout {cmd}: noch nicht implementiert");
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
