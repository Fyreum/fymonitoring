#!/bin/sh
# FyMonitoring Scout – Installer
#
# Wird vom Basecamp ausgeliefert; den passenden Befehl zeigt der Dialog „Scout hinzufügen“:
#   curl -fsSL https://<basecamp>/install.sh | sudo sh -s -- --base-url https://<basecamp> --trust sha256:<fp> [--readonly]
#
# Mehrfaches Ausführen ist erlaubt (Update des Binaries, zusätzliches Basecamp).
set -eu

BASE_URL="${FY_BASE_URL:-}"
TRUST=""
READONLY=0

INSTALL_DIR=/opt/fyscout
CONFIG_DIR=/etc/fyscout
DATA_DIR=/var/lib/fyscout
SERVICE_USER=fyscout

usage() {
    cat <<'EOF'
Verwendung: install.sh --base-url <url> --trust <fingerprint> [--readonly]

  --base-url <url>      Quelle für Binary und systemd-Unit (Basecamp oder Release-URL)
  --trust <fingerprint> Fingerprint des Basecamps, dem dieser Scout vertraut
  --readonly            Basecamp darf nur lesen, keine Updates einspielen
EOF
}

fail() {
    echo "Fehler: $*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --base-url) [ $# -ge 2 ] || fail "--base-url braucht einen Wert"; BASE_URL="$2"; shift 2 ;;
        --trust)    [ $# -ge 2 ] || fail "--trust braucht einen Wert"; TRUST="$2"; shift 2 ;;
        --readonly) READONLY=1; shift ;;
        -h|--help)  usage; exit 0 ;;
        *)          usage >&2; fail "unbekannte Option: $1" ;;
    esac
done

[ "$(id -u)" -eq 0 ] || fail "bitte mit root-Rechten ausführen (sudo)"
[ -n "$BASE_URL" ] || fail "--base-url fehlt"
[ -n "$TRUST" ] || fail "--trust fehlt"
command -v systemctl >/dev/null 2>&1 || fail "systemd wird benötigt"
command -v runuser >/dev/null 2>&1 || command -v setpriv >/dev/null 2>&1 \
    || fail "runuser oder setpriv (util-linux) wird benötigt"

case "$(uname -m)" in
    x86_64|amd64)  TARGET=x86_64-unknown-linux-musl ;;
    aarch64|arm64) TARGET=aarch64-unknown-linux-musl ;;
    armv7l)        TARGET=armv7-unknown-linux-musleabihf ;;
    *)             fail "Architektur $(uname -m) wird nicht unterstützt" ;;
esac

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$2" "$1"
    else
        fail "curl oder wget wird benötigt"
    fi
}

# $INSTALL_DIR gehört dem Dienstbenutzer, damit Remote-Updates das Binary tauschen können –
# ein kompromittierter Scout könnte es also jederzeit ersetzen. root führt es daher nie aus;
# `trust` und `fingerprint` laufen als Dienstbenutzer und schreiben nur in $DATA_DIR, das ihm
# ohnehin gehört.
as_service_user() {
    if command -v runuser >/dev/null 2>&1; then
        runuser -u "$SERVICE_USER" -- "$@"
    else
        setpriv --reuid="$SERVICE_USER" --regid="$SERVICE_USER" --init-groups -- "$@"
    fi
}

echo "==> Benutzer $SERVICE_USER"
if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
    useradd --system --user-group --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER"
fi

echo "==> Verzeichnisse"
mkdir -p "$INSTALL_DIR" "$CONFIG_DIR" "$DATA_DIR"

echo "==> Scout für $TARGET herunterladen"
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
download "$BASE_URL/scout/$TARGET/fyscout" "$tmp"
# TODO: Signatur (scout/<target>/fyscout.sig) schon hier prüfen. Remote-Updates prüft der
# Scout selbst gegen seinen einkompilierten Schlüssel.
install -m 0755 "$tmp" "$INSTALL_DIR/fyscout.new"
mv -f "$INSTALL_DIR/fyscout.new" "$INSTALL_DIR/fyscout"
# Neu installiert: Stand eines früheren Remote-Updates (Startversuche, Rollback) verwerfen.
rm -f "$INSTALL_DIR/fyscout.pending" "$INSTALL_DIR/fyscout.failed"

if [ ! -f "$CONFIG_DIR/config.toml" ]; then
    echo "==> Standard-Konfiguration"
    download "$BASE_URL/scout/config.toml" "$CONFIG_DIR/config.toml"
fi

chown -R "$SERVICE_USER:$SERVICE_USER" "$INSTALL_DIR" "$DATA_DIR"

echo "==> Basecamp vertrauen"
if [ "$READONLY" -eq 1 ]; then
    as_service_user "$INSTALL_DIR/fyscout" trust "$TRUST" --readonly
else
    as_service_user "$INSTALL_DIR/fyscout" trust "$TRUST"
fi

# Zertifikat jetzt erzeugen, vor dem Dienststart: sonst erzeugen Dienst und
# `fyscout fingerprint` es gleichzeitig, und der angezeigte Fingerprint wäre der falsche.
FINGERPRINT="$(as_service_user "$INSTALL_DIR/fyscout" fingerprint)"

echo "==> systemd-Unit"
download "$BASE_URL/scout/fyscout.service" /etc/systemd/system/fyscout.service
systemctl daemon-reload
systemctl enable fyscout >/dev/null
systemctl restart fyscout

echo
echo "Scout läuft. Fingerprint zum Abgleich im Basecamp:"
echo "$FINGERPRINT"
