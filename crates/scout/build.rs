//! Übernimmt Build-Nummer (`FY_BUILD`, Default 0), Target und den Public Key für Updates
//! (`FY_UPDATE_PUBKEY`, Base64, Default leer = keine Updates) in das Binary.

fn main() {
    println!("cargo:rerun-if-env-changed=FY_BUILD");
    println!("cargo:rerun-if-env-changed=FY_UPDATE_PUBKEY");
    let build = std::env::var("FY_BUILD").unwrap_or_else(|_| "0".to_owned());
    if build.parse::<u32>().is_err() {
        panic!("FY_BUILD muss eine nicht-negative Ganzzahl sein, ist aber {build:?}");
    }
    println!("cargo:rustc-env=FY_BUILD={build}");
    println!(
        "cargo:rustc-env=FY_TARGET={}",
        std::env::var("TARGET").expect("TARGET wird von Cargo gesetzt")
    );

    let pubkey = std::env::var("FY_UPDATE_PUBKEY").unwrap_or_default();
    let pubkey = pubkey.trim();
    if !pubkey.is_empty() && !is_ed25519_base64(pubkey) {
        panic!(
            "FY_UPDATE_PUBKEY muss ein Ed25519-Public-Key in Base64 sein (44 Zeichen, \
             Ausgabe von `fysign pubkey`), ist aber {pubkey:?}"
        );
    }
    println!("cargo:rustc-env=FY_UPDATE_PUBKEY={pubkey}");
}

/// 32 Bytes in Standard-Base64: 43 Zeichen aus dem Alphabet plus ein `=`.
fn is_ed25519_base64(s: &str) -> bool {
    s.len() == 44
        && s.ends_with('=')
        && s[..43]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}
