//! `fysign` – Schlüssel erzeugen und Scout-Binaries für Remote-Updates signieren.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fy_protocol::Build;
use fy_sign::{PublicKey, SecretKey, Sha256, SigFile};

const USAGE: &str = "\
fysign – Signaturen für Updates der FyMonitoring-Scouts

Verwendung:
  fysign keygen <schlüsseldatei>
      Neues Ed25519-Schlüsselpaar anlegen (nur für den Besitzer lesbar) und den
      Public Key ausgeben.
  fysign pubkey [--key <schlüsseldatei>]
      Public Key ausgeben, z. B. für FY_UPDATE_PUBKEY beim Bauen des Scouts.
  fysign sign [--key <schlüsseldatei>] --target <triple> --build <n> <binary>
      Signatur nach <binary>.sig schreiben.
  fysign verify [--pubkey <key>] <binary> [<signaturdatei>]
      Signatur, Größe und SHA-256 prüfen; mit --pubkey auch, ob der Schlüssel passt.

Ohne --key gilt $FY_SIGNING_KEY. Den geheimen Schlüssel nie einchecken.
";

struct Args {
    command: String,
    positional: Vec<PathBuf>,
    key: Option<PathBuf>,
    pubkey: Option<String>,
    target: Option<String>,
    build: Option<String>,
}

fn parse_args(raw: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = Args {
        command: String::new(),
        positional: Vec::new(),
        key: std::env::var_os("FY_SIGNING_KEY")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
        pubkey: None,
        target: None,
        build: None,
    };
    let mut raw = raw.into_iter();
    while let Some(arg) = raw.next() {
        let text = arg.to_string_lossy().into_owned();
        let mut value = |name: &str| {
            raw.next()
                .ok_or_else(|| format!("{name} braucht einen Wert"))
        };
        match text.as_str() {
            "--key" => args.key = Some(value("--key")?.into()),
            "--pubkey" => args.pubkey = Some(value("--pubkey")?.to_string_lossy().into_owned()),
            "--target" => args.target = Some(value("--target")?.to_string_lossy().into_owned()),
            "--build" => args.build = Some(value("--build")?.to_string_lossy().into_owned()),
            "-h" | "--help" => args.command = "help".into(),
            _ if text.starts_with('-') => return Err(format!("unbekannte Option: {text}")),
            _ if args.command.is_empty() => args.command = text,
            _ => args.positional.push(arg.into()),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprint!("fehler: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match args.command.as_str() {
        "keygen" => keygen(&args),
        "pubkey" => pubkey(&args),
        "sign" => sign(&args),
        "verify" => verify(&args),
        "help" => {
            print!("{USAGE}");
            Ok(())
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fehler: {e}");
            ExitCode::FAILURE
        }
    }
}

fn one_path(args: &Args, what: &str) -> Result<PathBuf, String> {
    match args.positional.as_slice() {
        [path] => Ok(path.clone()),
        _ => Err(format!("genau ein Pfad erwartet: {what}")),
    }
}

fn load_key(args: &Args) -> Result<SecretKey, String> {
    let path = args
        .key
        .as_deref()
        .ok_or("--key fehlt (oder $FY_SIGNING_KEY setzen)")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    SecretKey::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn keygen(args: &Args) -> Result<(), String> {
    let path = one_path(args, "Schlüsseldatei")?;
    let key = SecretKey::generate().map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => {
            format!(
                "{} existiert bereits – wird nicht überschrieben",
                path.display()
            )
        }
        _ => format!("{}: {e}", path.display()),
    })?;
    file.write_all(key.to_file_text().as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!(
        "Schlüssel in {} angelegt – geheim halten und sichern.",
        path.display()
    );
    eprintln!("Public Key (für FY_UPDATE_PUBKEY):");
    println!("{}", key.public_key());
    Ok(())
}

fn pubkey(args: &Args) -> Result<(), String> {
    if !args.positional.is_empty() {
        return Err("unerwartetes Argument; Schlüsseldatei mit --key angeben".into());
    }
    println!("{}", load_key(args)?.public_key());
    Ok(())
}

fn sig_path_for(binary: &Path) -> PathBuf {
    let mut path = binary.as_os_str().to_owned();
    path.push(".");
    path.push(fy_sign::SIG_EXTENSION);
    path.into()
}

fn sign(args: &Args) -> Result<(), String> {
    let binary = one_path(args, "Binary")?;
    let key = load_key(args)?;
    let target = args.target.as_deref().ok_or("--target fehlt")?;
    let build: u32 = args
        .build
        .as_deref()
        .ok_or("--build fehlt")?
        .parse()
        .map_err(|_| "--build muss eine nicht-negative Ganzzahl sein")?;
    let (size, sha256) = Sha256::file(&binary).map_err(|e| format!("{}: {e}", binary.display()))?;
    let sig = SigFile::sign(&key, target, Build(build), size, sha256).map_err(|e| e.to_string())?;
    let out = sig_path_for(&binary);
    std::fs::write(&out, sig.to_toml()).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "{} signiert: {target} b{build}, {size} Bytes → {}",
        binary.display(),
        out.display()
    );
    Ok(())
}

fn verify(args: &Args) -> Result<(), String> {
    let (binary, sig_path) = match args.positional.as_slice() {
        [binary] => (binary.clone(), sig_path_for(binary)),
        [binary, sig] => (binary.clone(), sig.clone()),
        _ => return Err("Binary und optional die Signaturdatei angeben".into()),
    };
    let text =
        std::fs::read_to_string(&sig_path).map_err(|e| format!("{}: {e}", sig_path.display()))?;
    let sig = SigFile::parse(&text).map_err(|e| format!("{}: {e}", sig_path.display()))?;
    let (size, sha256) = Sha256::file(&binary).map_err(|e| format!("{}: {e}", binary.display()))?;
    sig.verify_binary(size, &sha256)
        .map_err(|e| e.to_string())?;
    if let Some(expected) = &args.pubkey {
        let expected: PublicKey = expected.parse().map_err(|e| format!("--pubkey: {e}"))?;
        if expected != sig.key {
            return Err(format!("signiert mit {}, erwartet war {expected}", sig.key));
        }
    }
    println!(
        "OK: {} b{}, {size} Bytes, signiert mit {}",
        sig.manifest.target, sig.manifest.build.0, sig.key
    );
    if args.pubkey.is_none() {
        println!("Hinweis: Ohne --pubkey ist nur geprüft, dass Datei und Signatur zusammenpassen.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sig_path_appends_extension() {
        assert_eq!(
            sig_path_for(Path::new("dist/scout/x/fyscout")),
            PathBuf::from("dist/scout/x/fyscout.sig")
        );
        assert_eq!(sig_path_for(Path::new("a.bin")), PathBuf::from("a.bin.sig"));
    }

    #[test]
    fn parses_options() {
        let a = parse_args(
            ["sign", "--target", "t", "--build", "5", "--key", "k", "bin"].map(OsString::from),
        )
        .unwrap();
        assert_eq!(a.command, "sign");
        assert_eq!(a.positional, [PathBuf::from("bin")]);
        assert_eq!(a.key, Some(PathBuf::from("k")));
        assert!(parse_args(["sign", "--build"].map(OsString::from)).is_err());
    }
}
