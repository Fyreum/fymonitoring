#!/bin/sh
# Baut fyscout als statisches musl-Binary (x86_64) in einem Alpine-Container → dist/fyscout.
# Funktioniert unter Linux und in Git Bash unter Windows; braucht nur Docker.
#
# Mit FY_UPDATE_PUBKEY (Ausgabe von `fysign pubkey`) nimmt der Scout signierte Remote-Updates an.
#
# Verwendung: [FY_UPDATE_PUBKEY=<key>] scripts/build-scout.sh [build-nummer]
set -eu
cd "$(dirname "$0")/.."

BUILD="${1:-${FY_BUILD:-0}}"
# Git Bash: Windows-Pfad für das Volume, sonst normaler Pfad.
SRC="$(pwd -W 2>/dev/null || pwd)"

mkdir -p dist
MSYS_NO_PATHCONV=1 docker run --rm \
    -v "$SRC:/src" \
    -v fy-cargo-registry:/usr/local/cargo/registry \
    -v fy-target:/target \
    -w /src \
    -e CARGO_TARGET_DIR=/target \
    -e FY_BUILD="$BUILD" \
    -e FY_UPDATE_PUBKEY="${FY_UPDATE_PUBKEY:-}" \
    rust:1-alpine \
    sh -c 'apk add --no-cache musl-dev >/dev/null \
        && cargo build --release --locked -p fyscout \
        && install -m 0755 /target/release/fyscout dist/fyscout'

ls -l dist/fyscout
