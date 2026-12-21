#!/bin/sh
# Baut alle Release-Artefakte in Docker; braucht nur Docker (mit BuildKit).
#
#   dist/b<N>/fymonitoring-b<N>-linux-<arch>.tar.gz   Basecamp-Archiv mit Installer (x86_64, aarch64)
#   dist/b<N>/basecamp/<target>/fybasecamp             Basecamp-Binaries
#   dist/b<N>/scout/<target>/fyscout                   Scout-Binaries (x86_64, aarch64, armv7)
#   dist/b<N>/SHA256SUMS
#
# Mit --image entsteht zusätzlich das Docker-Image fymonitoring/basecamp:b<N> (und :latest)
# für die Architektur dieses Rechners.
#
# Verwendung: scripts/build-release.sh <build-nummer> [--image]
set -eu
cd "$(dirname "$0")/.."

BUILD=""
IMAGE=0
for arg in "$@"; do
    case "$arg" in
        --image) IMAGE=1 ;;
        -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
        *) BUILD="$arg" ;;
    esac
done
BUILD="${BUILD:-${FY_BUILD:-}}"
case "$BUILD" in
    ''|*[!0-9]*) echo "Fehler: Build-Nummer fehlt oder ist keine Zahl" >&2; exit 2 ;;
esac

OUT="dist/b$BUILD"
rm -rf "$OUT"
DOCKER_BUILDKIT=1 docker build --target artifacts --build-arg FY_BUILD="$BUILD" \
    --output "type=local,dest=$OUT" .

if [ "$IMAGE" -eq 1 ]; then
    DOCKER_BUILDKIT=1 docker build --build-arg FY_BUILD="$BUILD" \
        -t "fymonitoring/basecamp:b$BUILD" -t fymonitoring/basecamp:latest .
fi

echo
ls -l "$OUT"
