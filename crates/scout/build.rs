//! Übernimmt die Build-Nummer aus `FY_BUILD` (Default 0) in das Binary.

fn main() {
    println!("cargo:rerun-if-env-changed=FY_BUILD");
    let build = std::env::var("FY_BUILD").unwrap_or_else(|_| "0".to_owned());
    if build.parse::<u32>().is_err() {
        panic!("FY_BUILD muss eine nicht-negative Ganzzahl sein, ist aber {build:?}");
    }
    println!("cargo:rustc-env=FY_BUILD={build}");
    println!(
        "cargo:rustc-env=FY_TARGET={}",
        std::env::var("TARGET").expect("TARGET wird von Cargo gesetzt")
    );
}
