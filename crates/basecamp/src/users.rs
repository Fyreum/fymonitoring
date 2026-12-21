//! `fybasecamp user …` – Konten der Web-UI auf dem Server verwalten. Arbeitet direkt auf der
//! Datenbank und geht daher auch, während das Basecamp läuft (SQLite im WAL-Modus).

use std::io::{BufRead, IsTerminal};
use std::path::Path;

use crate::auth::{hash_password, normalize_username, validate_password};
use crate::config::Config;
use crate::now_ms;
use crate::store::Store;

pub enum Command {
    Add(String),
    Passwd(String),
    Remove(String),
    List,
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let name = |verb: &str| match args {
        [_, name] => Ok(name.clone()),
        [_] => Err(format!("user {verb} braucht einen Namen")),
        _ => Err(format!("user {verb}: nur ein Name erwartet")),
    };
    match args.first().map(String::as_str) {
        Some("add") => name("add").map(Command::Add),
        Some("passwd") => name("passwd").map(Command::Passwd),
        Some("remove") => name("remove").map(Command::Remove),
        Some("list") if args.len() == 1 => Ok(Command::List),
        Some("list") => Err("user list erwartet keine Argumente".into()),
        Some(other) => Err(format!("unbekannter Befehl: user {other}")),
        None => Err("user braucht einen Befehl: add, passwd, remove oder list".into()),
    }
}

pub fn run(config_path: &Path, command: Command) -> Result<(), String> {
    let config = Config::load(config_path)?;
    std::fs::create_dir_all(&config.data_dir)
        .map_err(|e| format!("{}: {e}", config.data_dir.display()))?;
    let db_path = config.db_path();
    let store = Store::open(&db_path).map_err(|e| format!("{}: {e}", db_path.display()))?;
    let result = execute(store, command);
    // Erst nach dem Schließen: SQLite räumt dabei -wal/-shm auf.
    crate::align_ownership(&config.data_dir);
    result
}

fn execute(mut store: Store, command: Command) -> Result<(), String> {
    let db_err = |e: rusqlite::Error| e.to_string();

    match command {
        Command::Add(name) => {
            let name = normalize_username(&name)?;
            let hash = hash_password(&read_new_password()?)?;
            match store.create_user(&name, &hash, now_ms()) {
                Ok(_) => println!("Konto {name} angelegt."),
                Err(e)
                    if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) =>
                {
                    return Err(format!("Konto {name} existiert bereits"));
                }
                Err(e) => return Err(db_err(e)),
            }
        }
        Command::Passwd(name) => {
            let user = store
                .user_by_name(&name)
                .map_err(db_err)?
                .ok_or_else(|| format!("Konto {name} gibt es nicht"))?;
            let hash = hash_password(&read_new_password()?)?;
            store
                .set_password(user.id, &hash, None, now_ms())
                .map_err(db_err)?;
            println!(
                "Passwort für {} gesetzt, alle Sitzungen beendet.",
                user.name
            );
        }
        Command::Remove(name) => {
            if !store.delete_user(&name).map_err(db_err)? {
                return Err(format!("Konto {name} gibt es nicht"));
            }
            println!("Konto {name} gelöscht.");
            if store.user_count().map_err(db_err)? == 0 {
                println!(
                    "Es gibt kein Konto mehr; die Web-UI zeigt wieder die Einrichtung \
                     (Einrichtungscode im Log des Basecamps)."
                );
            }
        }
        Command::List => {
            let now = now_ms();
            let users = store.users(now).map_err(db_err)?;
            if users.is_empty() {
                println!("Keine Konten. Anlegen mit: fybasecamp user add <name>");
            }
            for (user, sessions) in users {
                let days = (now - user.created_ms) / 86_400_000;
                let created = match days {
                    0 => "heute".to_owned(),
                    1 => "gestern".to_owned(),
                    n => format!("vor {n} Tagen"),
                };
                let sessions = match sessions {
                    1 => "1 aktive Sitzung".to_owned(),
                    n => format!("{n} aktive Sitzungen"),
                };
                println!("{}\tangelegt {created}, {sessions}", user.name);
            }
        }
    }
    Ok(())
}

/// Im Terminal verdeckt und doppelt abfragen; sonst (Skript, Pipe) die erste Zeile von stdin.
fn read_new_password() -> Result<String, String> {
    let password = if std::io::stdin().is_terminal() {
        let first = rpassword::prompt_password("Neues Passwort: ").map_err(|e| e.to_string())?;
        validate_password(&first)?;
        let again = rpassword::prompt_password("Wiederholen: ").map_err(|e| e.to_string())?;
        if first != again {
            return Err("Die Passwörter stimmen nicht überein".into());
        }
        first
    } else {
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        line.trim_end_matches(['\r', '\n']).to_owned()
    };
    validate_password(&password)?;
    Ok(password)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_commands() {
        assert!(matches!(parse(&args(&["add", "anna"])), Ok(Command::Add(n)) if n == "anna"));
        assert!(matches!(parse(&args(&["list"])), Ok(Command::List)));
        assert!(parse(&args(&["add"])).is_err());
        assert!(parse(&args(&["add", "a", "b"])).is_err());
        assert!(parse(&args(&["list", "x"])).is_err());
        assert!(parse(&args(&["drop", "x"])).is_err());
        assert!(parse(&[]).is_err());
    }
}
