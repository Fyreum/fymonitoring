#!/bin/sh
# FyMonitoring Basecamp – Installer
#
# Liegt im Release-Archiv (scripts/build-release.sh) neben Binary, systemd-Unit,
# Konfiguration und den Scout-Binaries; braucht keine Internetverbindung:
#   tar xzf fymonitoring-b57-linux-x86_64.tar.gz
#   sudo ./fymonitoring-b57-linux-x86_64/install.sh
#
# Erneut ausführen aktualisiert Binary, Unit und Scout-Binaries; Konfiguration und Daten
# bleiben. Entfernen: install.sh --uninstall [--purge]
set -eu

HERE="$(cd "$(dirname "$0")" && pwd)"

INSTALL_DIR=/opt/fybasecamp
CONFIG_DIR=/etc/fybasecamp
CONFIG="$CONFIG_DIR/basecamp.toml"
DATA_DIR=/var/lib/fybasecamp
SERVICE=fybasecamp
SERVICE_USER=fybasecamp
UNIT=/etc/systemd/system/fybasecamp.service
LINK=/usr/local/bin/fybasecamp

ACTION=install
PURGE=0
NEW_LISTEN=""

usage() {
    cat <<'EOF'
Verwendung: install.sh [--listen <ip>:<port>] | --uninstall [--purge]

  (ohne Option)  Basecamp installieren oder aktualisieren und als systemd-Dienst starten
  --listen       Adresse der Web-UI, z. B. 0.0.0.0:8080 fürs LAN (Default 127.0.0.1:8080);
                 gilt nur bei der ersten Installation, danach zählt die Konfiguration
  --uninstall    Dienst und Programmdateien entfernen; Konfiguration und Daten bleiben
  --purge        mit --uninstall: auch Konfiguration, Daten und den Benutzer entfernen
EOF
}

fail() {
    echo "Fehler: $*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --listen)    [ $# -ge 2 ] || fail "--listen braucht einen Wert"; NEW_LISTEN="$2"; shift 2 ;;
        --uninstall) ACTION=uninstall; shift ;;
        --purge)     PURGE=1; shift ;;
        -h|--help)   usage; exit 0 ;;
        *)           usage >&2; fail "unbekannte Option: $1" ;;
    esac
done

[ "$(id -u)" -eq 0 ] || fail "bitte mit root-Rechten ausführen (sudo)"
command -v systemctl >/dev/null 2>&1 || fail "systemd wird benötigt"
[ "$PURGE" -eq 0 ] || [ "$ACTION" = uninstall ] || fail "--purge nur zusammen mit --uninstall"
case "$NEW_LISTEN" in
    '') ;;
    *[!0-9a-fA-F.:\[\]]*) fail "--listen erwartet <ip>:<port>, z. B. 0.0.0.0:8080" ;;
    *:*[0-9]) ;;
    *) fail "--listen erwartet <ip>:<port>, z. B. 0.0.0.0:8080" ;;
esac

uninstall() {
    echo "==> Dienst stoppen"
    systemctl disable --now "$SERVICE" >/dev/null 2>&1 || true
    rm -f "$UNIT" "$LINK"
    systemctl daemon-reload
    rm -rf "$INSTALL_DIR"
    if [ "$PURGE" -eq 1 ]; then
        echo "==> Konfiguration, Daten und Benutzer entfernen"
        rm -rf "$CONFIG_DIR" "$DATA_DIR"
        if id -u "$SERVICE_USER" >/dev/null 2>&1; then
            userdel "$SERVICE_USER" 2>/dev/null || true
        fi
        echo "Basecamp vollständig entfernt."
    else
        echo "Basecamp entfernt. Konfiguration ($CONFIG_DIR) und Daten ($DATA_DIR) bleiben;"
        echo "mit --uninstall --purge auch diese löschen."
    fi
}

if [ "$ACTION" = uninstall ]; then
    uninstall
    exit 0
fi

for f in fybasecamp fybasecamp.service basecamp.toml TARGET; do
    [ -f "$HERE/$f" ] || fail "$f fehlt neben install.sh – bitte das vollständige Release-Archiv entpacken"
done

case "$(uname -m)" in
    x86_64|amd64)  EXPECTED=x86_64-unknown-linux-musl ;;
    aarch64|arm64) EXPECTED=aarch64-unknown-linux-musl ;;
    *)             fail "Architektur $(uname -m) wird für das Basecamp nicht unterstützt" ;;
esac
TARGET="$(cat "$HERE/TARGET")"
[ "$TARGET" = "$EXPECTED" ] || fail "Archiv ist für $TARGET, dieser Server braucht $EXPECTED"

NEW_VERSION="$("$HERE/fybasecamp" version)"
OLD_VERSION=""
if [ -x "$INSTALL_DIR/fybasecamp" ]; then
    OLD_VERSION="$("$INSTALL_DIR/fybasecamp" version 2>/dev/null || true)"
fi

echo "==> Benutzer $SERVICE_USER"
if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
    useradd --system --user-group --no-create-home --home-dir "$DATA_DIR" \
        --shell /usr/sbin/nologin "$SERVICE_USER"
fi

echo "==> Programm nach $INSTALL_DIR"
mkdir -p "$INSTALL_DIR"
# Erst daneben kopieren, dann umbenennen: ersetzt das Binary auch, während der Dienst läuft.
install -m 0755 "$HERE/fybasecamp" "$INSTALL_DIR/fybasecamp.new"
mv -f "$INSTALL_DIR/fybasecamp.new" "$INSTALL_DIR/fybasecamp"
ln -sf "$INSTALL_DIR/fybasecamp" "$LINK"

if [ -d "$HERE/scout" ]; then
    echo "==> Scout-Binaries für den Scout-Installer"
    rm -rf "$INSTALL_DIR/scout.new"
    cp -R "$HERE/scout" "$INSTALL_DIR/scout.new"
    chown -R root:root "$INSTALL_DIR/scout.new"
    chmod -R u=rwX,go=rX "$INSTALL_DIR/scout.new"
    rm -rf "$INSTALL_DIR/scout"
    mv "$INSTALL_DIR/scout.new" "$INSTALL_DIR/scout"
    for d in "$INSTALL_DIR"/scout/*/; do
        echo "    $(basename "$d")"
    done
fi

echo "==> Konfiguration"
mkdir -p "$CONFIG_DIR"
if [ -f "$CONFIG" ]; then
    echo "    $CONFIG bleibt unverändert"
    if [ -n "$NEW_LISTEN" ] && ! grep -Fq "listen = \"$NEW_LISTEN\"" "$CONFIG"; then
        echo "    Hinweis: --listen $NEW_LISTEN gilt nur bei der ersten Installation; zum Ändern"
        echo "    'listen' in $CONFIG anpassen und 'systemctl restart $SERVICE' ausführen."
    fi
else
    install -m 0640 -o root -g "$SERVICE_USER" "$HERE/basecamp.toml" "$CONFIG"
    if [ -n "$NEW_LISTEN" ]; then
        sed -i "s/^listen = .*/listen = \"$NEW_LISTEN\"/" "$CONFIG"
    fi
    echo "    $CONFIG angelegt"
fi
# Der Dienst muss die Konfiguration lesen können, ändern darf sie nur root.
chgrp "$SERVICE_USER" "$CONFIG"
chmod 0640 "$CONFIG"

echo "==> systemd-Dienst"
install -m 0644 "$HERE/fybasecamp.service" "$UNIT"
systemctl daemon-reload
systemctl enable "$SERVICE" >/dev/null 2>&1
SINCE="$(date '+%Y-%m-%d %H:%M:%S')"
systemctl restart "$SERVICE"

printf "==> Warte auf das Basecamp "
ready=0
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if "$INSTALL_DIR/fybasecamp" healthcheck --config "$CONFIG" >/dev/null 2>&1; then
        ready=1
        break
    fi
    printf "."
    sleep 1
done
echo
if [ "$ready" -ne 1 ]; then
    echo "Das Basecamp antwortet nicht. Letzte Log-Zeilen:" >&2
    journalctl -u "$SERVICE" -n 30 --no-pager >&2 || true
    exit 1
fi

LISTEN="$(sed -n 's/^[[:space:]]*listen[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$CONFIG" | head -n 1)"
LISTEN="${LISTEN:-127.0.0.1:8080}"
# Eingebautes HTTPS: tls_cert oder tls_self_signed = true (nicht auskommentiert)
SCHEME=http
if grep -Eq '^[[:space:]]*(tls_cert[[:space:]]*=|tls_self_signed[[:space:]]*=[[:space:]]*true)' "$CONFIG"; then
    SCHEME=https
fi
# Lauscht es auf allen Adressen, statt 0.0.0.0 die eigene IPv4-Adresse anzeigen (im Heimnetz
# löst der Rechnername oft nicht auf), mit HTTPS den Rechnernamen wie im Zertifikat.
case "$LISTEN" in
    0.0.0.0:*|\[::\]:*)
        HOST_NAME="$(hostname -f 2>/dev/null || hostname)"
        if [ "$SCHEME" = http ]; then
            ADDRESS="$(hostname -I 2>/dev/null | tr ' ' '\n' | grep -E '^[0-9]+(\.[0-9]+){3}$' | head -n 1 || true)"
            HOST_NAME="${ADDRESS:-$HOST_NAME}"
        fi
        URL_HOST="$HOST_NAME:${LISTEN##*:}"
        ;;
    *)                  URL_HOST="$LISTEN" ;;
esac
FINGERPRINT="$("$INSTALL_DIR/fybasecamp" fingerprint --config "$CONFIG")"
LOG="$(journalctl -u "$SERVICE" --since "$SINCE" -o cat --no-pager 2>/dev/null || true)"
CODE="$(printf '%s\n' "$LOG" \
    | sed -n 's/.*Einrichtungscode für die Web-UI: \([A-Z0-9]*-[A-Z0-9]*\).*/\1/p' | tail -n 1)"
WEB_FINGERPRINT="$(printf '%s\n' "$LOG" \
    | sed -n 's/.*selbstsigniertem Zertifikat.*Fingerprint zum Abgleich: \(sha256:[0-9a-f]*\).*/\1/p' | tail -n 1)"

echo
if [ -n "$OLD_VERSION" ] && [ "$OLD_VERSION" != "$NEW_VERSION" ]; then
    echo "Basecamp aktualisiert: $OLD_VERSION → $NEW_VERSION"
else
    echo "Basecamp läuft: $NEW_VERSION"
fi
echo "  Web-UI:       $SCHEME://$URL_HOST"
echo "  Fingerprint:  $FINGERPRINT"
if [ -n "$WEB_FINGERPRINT" ]; then
    echo
    echo "Die Web-UI nutzt ein selbstsigniertes Zertifikat; der Browser warnt beim ersten"
    echo "Aufruf. Vor dem Fortfahren den Fingerprint in den Zertifikatsdetails abgleichen:"
    echo "  Web-Zertifikat: $WEB_FINGERPRINT"
fi
if [ -n "$CODE" ]; then
    echo
    echo "Noch kein Konto. In der Web-UI mit diesem Einrichtungscode das erste Konto anlegen:"
    echo
    echo "    $CODE"
    echo
    echo "oder hier auf dem Server: sudo fybasecamp user add <name>"
fi
case "$LISTEN" in
    127.*|localhost:*|\[::1\]:*)
        echo
        echo "Das Basecamp lauscht nur lokal. Für Zugriff von außen einen Reverse-Proxy mit"
        echo "HTTPS davorsetzen oder in $CONFIG eingebautes HTTPS (tls_cert/tls_key oder"
        echo "tls_self_signed) einschalten und 'listen' ändern (siehe README)."
        ;;
    *)
        if [ "$SCHEME" = http ]; then
            echo
            echo "Achtung: Die Web-UI ist ohne HTTPS von außen erreichbar – Passwörter gehen"
            echo "unverschlüsselt übers Netz. In $CONFIG tls_cert/tls_key oder tls_self_signed"
            echo "setzen oder einen Reverse-Proxy mit HTTPS davorsetzen (siehe README)."
        fi
        ;;
esac
