//! Minimales Logging auf stderr. Unter systemd ergänzt journald Zeitstempel; die
//! `<n>`-Präfixe (syslog-Level) werden nur dann geschrieben, damit journald sie auswertet.

use std::fmt::Arguments;
use std::sync::OnceLock;

fn journald() -> bool {
    static JOURNALD: OnceLock<bool> = OnceLock::new();
    *JOURNALD.get_or_init(|| std::env::var_os("JOURNAL_STREAM").is_some())
}

fn write(level: u8, label: &str, args: Arguments<'_>) {
    if journald() {
        eprintln!("<{level}>{args}");
    } else {
        eprintln!("{label} {args}");
    }
}

pub fn info(args: Arguments<'_>) {
    write(6, "info:", args);
}

pub fn warn(args: Arguments<'_>) {
    write(4, "warnung:", args);
}

pub fn error(args: Arguments<'_>) {
    write(3, "fehler:", args);
}
