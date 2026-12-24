#!/bin/sh
# FyMonitoring Basecamp – Installation mit einem Befehl
#
# Lädt das neueste Release von GitHub, prüft die Prüfsumme und startet den Installer daraus
# (packaging/install-basecamp.sh). Erneut ausführen aktualisiert; Konfiguration und Daten bleiben.
#
#   curl -fsSL https://github.com/Fyreum/fymonitoring/releases/latest/download/get-basecamp.sh \
#     | sudo sh -s -- --listen 0.0.0.0:8080
set -eu

# Überschreibbar für Forks und Tests.
RELEASES="${FY_RELEASES_URL:-https://github.com/Fyreum/fymonitoring/releases}"

usage() {
    cat <<'USAGE'
Verwendung: get-basecamp.sh [--version b<N>] [Optionen für install.sh]

  --version b<N>         bestimmtes Release statt des neuesten
  --listen <ip>:<port>   Adresse der Web-UI bei der ersten Installation (Default 127.0.0.1:8080);
                         0.0.0.0:8080 macht sie im ganzen Netz erreichbar – ohne HTTPS nur fürs LAN
  --uninstall [--purge]  Basecamp entfernen, mit --purge samt Konfiguration und Daten
USAGE
}

fail() {
    echo "Fehler: $*" >&2
    exit 1
}

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$2" "$1"
    else
        fail "curl oder wget wird benötigt"
    fi || fail "Download fehlgeschlagen: $1"
}

# Als Funktion, damit ein abgebrochener Download (curl | sh) nichts halb ausführt.
main() {
    VERSION=""
    case "${1:-}" in
        -h|--help) usage; exit 0 ;;
        --version)
            [ $# -ge 2 ] || fail "--version braucht einen Wert"
            VERSION="b${2#b}"
            case "${VERSION#b}" in ''|*[!0-9]*) fail "ungültige Version: $2" ;; esac
            shift 2
            ;;
    esac

    [ "$(id -u)" -eq 0 ] || fail "bitte mit root-Rechten ausführen (sudo)"
    command -v systemctl >/dev/null 2>&1 || fail "systemd wird benötigt"
    case "$(uname -m)" in
        x86_64|amd64)  arch=x86_64 ;;
        aarch64|arm64) arch=aarch64 ;;
        *)             fail "Architektur $(uname -m) wird für das Basecamp nicht unterstützt" ;;
    esac

    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM

    if [ -n "$VERSION" ]; then
        download "$RELEASES/download/$VERSION/SHA256SUMS" "$tmp/SHA256SUMS"
    else
        download "$RELEASES/latest/download/SHA256SUMS" "$tmp/SHA256SUMS"
    fi
    # Der Dateiname in SHA256SUMS verrät die Build-Nummer des neuesten Releases.
    line="$(grep -E "^[0-9a-f]{64} [ *](\./)?fymonitoring-b[0-9]+-linux-$arch\.tar\.gz\$" "$tmp/SHA256SUMS" | head -n 1)" \
        || true
    [ -n "$line" ] || fail "im Release fehlt das Archiv für $arch"
    sum="${line%% *}"
    name="fymonitoring-${line##*fymonitoring-}"
    tag="${name#fymonitoring-}"
    tag="${tag%%-*}"

    echo "==> FyMonitoring $tag für $arch herunterladen"
    # Mit festem Tag laden, falls währenddessen ein neues Release erscheint.
    download "$RELEASES/download/$tag/$name" "$tmp/$name"
    echo "$sum  $tmp/$name" | sha256sum -c - >/dev/null 2>&1 || fail "Prüfsumme von $name stimmt nicht"

    tar -xzf "$tmp/$name" -C "$tmp"
    "$tmp/${name%.tar.gz}/install.sh" "$@"
}

main "$@"
