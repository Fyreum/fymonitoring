#!/bin/sh
# Baut alle Release-Artefakte in Docker; braucht nur Docker (mit BuildKit).
#
#   dist/b<N>/fymonitoring-b<N>-linux-<arch>.tar.gz   Basecamp-Archiv mit Installer (x86_64, aarch64)
#   dist/b<N>/basecamp/<target>/fybasecamp             Basecamp-Binaries
#   dist/b<N>/scout/<target>/fyscout                   Scout-Binaries (x86_64, aarch64, armv7)
#   dist/b<N>/scout/<target>/fyscout.sig               Signatur für Remote-Updates (mit Schlüssel)
#   dist/b<N>/SHA256SUMS
#
# Mit --image entsteht zusätzlich das Docker-Image fymonitoring/basecamp:b<N> (und :latest)
# für die Architektur dieses Rechners.
#
# Signieren: FY_SIGNING_KEY zeigt auf die Schlüsseldatei von `fysign keygen`. Ihr Public Key
# wird in die Scouts einkompiliert, die Binaries werden signiert; der geheime Schlüssel gelangt
# nur als BuildKit-Secret in den Build. Ohne FY_SIGNING_KEY: Scouts ohne Remote-Updates.
#
# Verwendung: [FY_SIGNING_KEY=<schlüsseldatei>] scripts/build-release.sh <build-nummer> [--image]
set -eu
cd "$(dirname "$0")/.."

BUILD=""
IMAGE=0
for arg in "$@"; do
    case "$arg" in
        --image) IMAGE=1 ;;
        -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
        *) BUILD="$arg" ;;
    esac
done
BUILD="${BUILD:-${FY_BUILD:-}}"
case "$BUILD" in
    ''|*[!0-9]*) echo "Fehler: Build-Nummer fehlt oder ist keine Zahl" >&2; exit 2 ;;
esac

# Signaturschlüssel: Public Key aus der Datei lesen (Zeile "public-key:"), die Datei selbst
# nur als Secret übergeben.
set --
PUBKEY=""
if [ -n "${FY_SIGNING_KEY:-}" ]; then
    [ -f "$FY_SIGNING_KEY" ] || { echo "Fehler: FY_SIGNING_KEY=$FY_SIGNING_KEY existiert nicht" >&2; exit 2; }
    PUBKEY="$(sed -n 's/^public-key:[[:space:]]*//p' "$FY_SIGNING_KEY" | tr -d '\r')"
    [ -n "$PUBKEY" ] || { echo "Fehler: $FY_SIGNING_KEY ist keine Schlüsseldatei von fysign" >&2; exit 2; }
    KEY_SRC="$FY_SIGNING_KEY"
    # Git Bash: docker.exe braucht einen Windows-Pfad.
    if command -v cygpath >/dev/null 2>&1; then KEY_SRC="$(cygpath -w "$FY_SIGNING_KEY")"; fi
    set -- --build-arg "FY_UPDATE_PUBKEY=$PUBKEY" --secret "id=fy_signing_key,src=$KEY_SRC"
    echo "==> Scouts werden signiert, Public Key $PUBKEY"
else
    echo "WARNUNG: FY_SIGNING_KEY nicht gesetzt – die Scouts nehmen keine Remote-Updates an." >&2
fi

OUT="dist/b$BUILD"
rm -rf "$OUT"
DOCKER_BUILDKIT=1 docker build --target artifacts --build-arg FY_BUILD="$BUILD" "$@" \
    --output "type=local,dest=$OUT" .

if [ "$IMAGE" -eq 1 ]; then
    DOCKER_BUILDKIT=1 docker build --build-arg FY_BUILD="$BUILD" "$@" \
        -t "fymonitoring/basecamp:b$BUILD" -t fymonitoring/basecamp:latest .
fi

echo
ls -l "$OUT"
if [ -n "$PUBKEY" ]; then
    echo "Scouts signiert (scout/<target>/fyscout.sig), Public Key: $PUBKEY"
else
    echo "Scouts NICHT signiert – Remote-Updates sind mit diesem Build nicht möglich."
fi
