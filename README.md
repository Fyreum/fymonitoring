<img src="assets/app-icon.svg" width="64" height="64" alt="">

# FyMonitoring

Leichtgewichtiges System-Monitoring: **Scouts** sammeln auf Servern CPU-, RAM-, Disk- und Netzwerk-Metriken und puffern sie, bis jedes verbundene **Basecamp** sie abgeholt hat. Das Basecamp speichert die Daten und visualisiert sie in einer Web-UI.

**Funktionen**

- **Scout:** ein statisches Binary (x86_64, aarch64, armv7), wenige MB RAM, Installation per Einzeiler vom Basecamp. Puffert Messwerte, bis jedes verbundene Basecamp sie abgeholt hat (höchstens `retention_hours`, Default 24 h). Verbindung per mTLS mit Fingerprint-Pinning; Remote-Updates lassen sich beim Einrichten abschalten (`--readonly`).
- **Basecamp:** Web-UI für Desktop und Handy (hell/dunkel, als App installierbar) mit Übersicht, allen Scouts in der Seitenleiste, Detailseiten mit Verläufen von 15 Minuten bis zu einem Jahr, Alarmen mit Benachrichtigungen und Einstellungen. Konten mit Login, eingebautes HTTPS, signierte Remote-Updates der Scouts mit automatischem Rollback.
- **Versionen:** fortlaufende Build-Nummern (`b57`), gesetzt beim Bauen über `FY_BUILD`.

- Architektur und Tech Stack: [docs/TECHSTACK.md](docs/TECHSTACK.md)
- Design-System der Web-UI: [DESIGN.md](DESIGN.md)

## Struktur

| Pfad | Inhalt |
|---|---|
| `crates/protocol` | `fy-protocol` – gemeinsame Typen, Build-Nummern, Protokollversion |
| `crates/tls` | `fy-tls` – Zertifikate, Fingerprints, rustls-Provider |
| `crates/sign` | `fy-sign` – Ed25519-Signaturen für Scout-Updates, Werkzeug `fysign` |
| `crates/scout` | `fyscout` – der Agent auf den Servern |
| `crates/basecamp` | `fybasecamp` – Server mit Web-UI |
| `web/` | Web-UI (React, Vite, Tailwind, uPlot) |
| `packaging/` | Installer, systemd-Units, Default-Configs für Scout und Basecamp |
| `scripts/` | Build-Hilfen |
| `Dockerfile`, `compose.yaml` | Release-Build für alle Architekturen und Basecamp-Image |

## Entwicklung

```sh
# Rust
cargo test --workspace
FY_BUILD=57 cargo run -p fyscout -- version     # Build-Nummer setzen (Default 0)
scripts/build-scout.sh 57                       # schnell: nur Scout x86_64 nach dist/fyscout (braucht Docker)
scripts/build-release.sh 57 [--image]           # alles nach dist/b57/, optional Docker-Image (braucht Docker)
FY_SIGNING_KEY=release.key scripts/build-release.sh 57   # dasselbe mit signierten Scouts (Remote-Updates)

# Signaturen für Scout-Updates
cargo run -p fy-sign -- keygen release.key      # Schlüsselpaar anlegen – nie einchecken (*.key ist ignoriert)
cargo run -p fy-sign -- verify --pubkey <key> dist/b57/scout/x86_64-unknown-linux-musl/fyscout

# Web-UI
cd web
npm install
npm run dev      # Vite leitet /api an 127.0.0.1:8080 weiter; ohne Basecamp gibt es Demo-Daten
npm run build    # nach web/dist, wird beim Bauen ins Basecamp eingebettet

# Basecamp (vorher die Web-UI bauen)
cargo run -p fybasecamp -- serve                # liest ./basecamp.toml, sonst Defaults; UI auf http://127.0.0.1:8080
cargo run -p fybasecamp -- fingerprint          # Fingerprint für `fyscout trust`
cargo run -p fybasecamp -- user add admin       # Konto für die Web-UI anlegen
```

## Basecamp installieren

`scripts/build-release.sh <build>` erzeugt in `dist/b<build>/` je Architektur (x86_64, aarch64) ein Archiv mit Basecamp, Installer, systemd-Unit, Konfiguration und den Scout-Binaries für alle unterstützten Server. Die Installation braucht kein Internet. Für einen Tag `b<build>` legt die CI (`.github/workflows/ci.yml`) dieselben Archive samt `SHA256SUMS` als GitHub-Release ab und pusht das Image nach `ghcr.io/<owner>/fymonitoring-basecamp`.

Damit das Basecamp Scouts später remote aktualisieren kann, das Release mit dem Signaturschlüssel bauen: `FY_SIGNING_KEY=release.key scripts/build-release.sh 57` (Schlüssel einmalig mit `fysign keygen` anlegen und sicher aufbewahren, siehe [Scouts aktualisieren](#scouts-aktualisieren)). Ohne Schlüssel entstehen Scouts, die keine Remote-Updates annehmen.

### Mit einem Befehl

Auf einem Server mit systemd (Debian, Ubuntu …), auch in einem Proxmox-LXC (unprivilegiert, mit `nesting=1`), als root:

```sh
apt-get update && apt-get install -y curl ca-certificates && curl -fsSL https://github.com/Fyreum/fymonitoring/releases/latest/download/get-basecamp.sh | sh -s -- --listen 0.0.0.0:8080
```

`packaging/get-basecamp.sh` lädt das neueste GitHub-Release für die Architektur des Servers, prüft es gegen `SHA256SUMS` und startet den Installer daraus. Derselbe Befehl aktualisiert später; Konfiguration und Daten bleiben. Voraussetzung ist ein öffentliches Repository mit mindestens einem Release (Tag `b<build>`).

`--listen 0.0.0.0:8080` macht die Web-UI ohne HTTPS im ganzen Netz erreichbar – nur fürs Heimnetz gedacht. Ohne die Option lauscht das Basecamp nur lokal (siehe [Zugriff von außen](#zugriff-von-außen)). `--version b57` als erste Option installiert ein bestimmtes Release, `--uninstall [--purge]` entfernt das Basecamp.

### Aus dem Archiv

```sh
scp dist/b57/fymonitoring-b57-linux-x86_64.tar.gz server:
ssh server
tar xzf fymonitoring-b57-linux-x86_64.tar.gz
sudo ./fymonitoring-b57-linux-x86_64/install.sh
```

Der Installer legt den Benutzer `fybasecamp` an, installiert nach `/opt/fybasecamp` (Programm und Scout-Binaries, Link `/usr/local/bin/fybasecamp`), `/etc/fybasecamp/basecamp.toml` (nur beim ersten Mal) und `/var/lib/fybasecamp` (Daten), startet den Dienst und zeigt Adresse, Fingerprint und den Einrichtungscode für das erste Konto. Erneut ausführen aktualisiert das Basecamp; Konfiguration und Daten bleiben. `install.sh --uninstall` entfernt den Dienst, `--uninstall --purge` zusätzlich Konfiguration und Daten.

```sh
systemctl status fybasecamp
journalctl -u fybasecamp -f
sudo fybasecamp user add admin    # findet /etc/fybasecamp/basecamp.toml selbst
```

### Mit Docker

```sh
docker compose up -d --build                          # oder: scripts/build-release.sh 57 --image
docker compose logs basecamp | grep Einrichtungscode
docker compose exec basecamp fybasecamp user add admin
```

Das Image (distroless, läuft als `nonroot`) enthält die Scout-Binaries, hält die Daten im Volume `/data` und prüft sich selbst per `fybasecamp healthcheck`. Eigene Einstellungen: eine Konfiguration nach `/etc/fybasecamp/basecamp.toml` mounten (Vorlage `packaging/basecamp.docker.toml`). Bei einem Bind-Mount statt Volume muss das Verzeichnis dem Benutzer 65532 gehören.

## Anmelden

Beim ersten Aufruf zeigt die Web-UI die Einrichtung des ersten Kontos. Sie verlangt einen Einrichtungscode, den das Basecamp beim Start ins Log schreibt – der Installer zeigt ihn direkt an, sonst `journalctl -u fybasecamp | grep Einrichtungscode` bzw. `docker compose logs`. Alternativ das Konto auf dem Server anlegen:

```sh
fybasecamp user add <name>      # Passwort wird abgefragt
fybasecamp user passwd <name>   # neues Passwort, beendet alle Sitzungen des Kontos
fybasecamp user list
fybasecamp user remove <name>
```

In der Web-UI unter **Einstellungen** (Zahnrad unten in der Seitenleiste) lassen sich weitere Konten anlegen, löschen und deren Passwörter neu setzen (jeweils bestätigt mit dem eigenen Passwort), die eigenen Sitzungen einzeln oder alle anderen abmelden und die Werte aus `basecamp.toml` samt Fingerprint nachlesen. Geändert wird die Konfiguration in der Datei; sie gilt nach einem Neustart.

Ohne `--config` sucht `fybasecamp` die Konfiguration in `$FYBASECAMP_CONFIG`, `./basecamp.toml` und `/etc/fybasecamp/basecamp.toml`. Als root angelegte Dateien übergibt es dem Besitzer des Datenverzeichnisses.

### Zugriff von außen

Standardmäßig lauscht das Basecamp nur auf `127.0.0.1:8080` und spricht HTTP. Für Zugriff von außen gehört HTTPS davor – eingebaut oder über einen Reverse-Proxy. Lauscht das Basecamp ohne HTTPS auf einer anderen Adresse, warnt es beim Start.

**Eingebautes HTTPS mit eigenem Zertifikat**, z. B. von Let's Encrypt (certbot). In `/etc/fybasecamp/basecamp.toml`:

```toml
listen = "0.0.0.0:8443"
tls_cert = "/etc/fybasecamp/tls/fullchain.pem"   # Zertifikat inkl. Zwischenzertifikaten
tls_key = "/etc/fybasecamp/tls/privkey.pem"
```

Der Dienst läuft als Benutzer `fybasecamp` und darf `/etc/letsencrypt` nicht lesen. Ein Deploy-Hook kopiert Zertifikat und Schlüssel nach jeder Erneuerung an eine lesbare Stelle. Geänderte Dateien übernimmt das Basecamp innerhalb von 30 Sekunden ohne Neustart (sofort mit `systemctl kill -s HUP fybasecamp`); passt der Schlüssel noch nicht zum Zertifikat, bleibt das bisherige aktiv.

```sh
sudo install -d -m 0750 -g fybasecamp /etc/fybasecamp/tls
sudo tee /etc/letsencrypt/renewal-hooks/deploy/fybasecamp >/dev/null <<'HOOK'
#!/bin/sh
case "$RENEWED_LINEAGE" in */basecamp.example) ;; *) exit 0 ;; esac
install -m 0640 -g fybasecamp "$RENEWED_LINEAGE/fullchain.pem" /etc/fybasecamp/tls/fullchain.pem
install -m 0640 -g fybasecamp "$RENEWED_LINEAGE/privkey.pem" /etc/fybasecamp/tls/privkey.pem
HOOK
sudo chmod +x /etc/letsencrypt/renewal-hooks/deploy/fybasecamp
sudo certbot certonly --standalone -d basecamp.example    # oder --webroot / DNS-Challenge
sudo RENEWED_LINEAGE=/etc/letsencrypt/live/basecamp.example /etc/letsencrypt/renewal-hooks/deploy/fybasecamp
sudo systemctl restart fybasecamp
```

Für Port 443 braucht der Dienst `CAP_NET_BIND_SERVICE` (Hinweis in `fybasecamp.service`). Im Docker-Image die Dateien nach `/etc/fybasecamp/tls` mounten (für Benutzer 65532 lesbar) und eine eigene Konfiguration mit `tls_cert`/`tls_key` verwenden (Vorlage `packaging/basecamp.docker.toml`, Beispiel in `compose.yaml`).

**Selbstsigniert fürs LAN:** `tls_self_signed = true` erzeugt beim ersten Start `web-cert.pem` und `web-key.pem` im Datenverzeichnis, ausgestellt auf `localhost`, den Rechnernamen und die `listen`-Adresse. Da keine Zertifizierungsstelle dafür bürgt, warnen Browser beim ersten Aufruf („Verbindung ist nicht privat“). Vor dem Fortfahren den Fingerprint in den Zertifikatsdetails des Browsers mit dem aus Log bzw. Installer-Ausgabe („Fingerprint zum Abgleich“) vergleichen. Ganz ohne Warnung geht es nur, wenn `web-cert.pem` auf den Geräten als vertrauenswürdig importiert wird. Ein neues Zertifikat (z. B. für einen geänderten Rechnernamen) entsteht, wenn beide Dateien gelöscht werden und das Basecamp neu startet. Zum Installieren als App auf dem Handy verlangen die meisten Browser ein gültiges Zertifikat.

Mit eingebautem HTTPS ist das Sitzungs-Cookie immer `Secure`, alle Antworten tragen `Strict-Transport-Security` (ein Jahr – Browser, denen das Zertifikat vertraut, rufen den Namen in dieser Zeit nur noch per HTTPS auf), und Aufrufe per `http://` auf denselben Port werden auf `https://` umgeleitet. `fybasecamp healthcheck` prüft dann per TLS.

**Reverse-Proxy**, z. B. Caddy (holt das Zertifikat selbst), vor dem nur lokal lauschenden Basecamp:

```
basecamp.example {
    reverse_proxy 127.0.0.1:8080
}
```

Der Proxy muss `X-Forwarded-Proto` setzen (Caddy und Traefik tun das von sich aus), damit das Sitzungs-Cookie als `Secure` markiert wird.

## Scout einrichten

1. Die Scout-Binaries bringen Release-Archiv und Docker-Image mit. Nur in der Entwicklung selbst ablegen, z. B. `data/scout/x86_64-unknown-linux-musl/fyscout` (gebaut mit `scripts/build-scout.sh`).
2. In der Web-UI **Scout hinzufügen** öffnen, die Adresse eintragen, unter der Server das Basecamp erreichen, und den angezeigten Befehl auf dem Server als root ausführen. Port 7443 muss vom Basecamp aus erreichbar sein.
3. Im selben Dialog die Adresse des Servers eintragen. Der Dialog zeigt den ersten Kontakt samt Fingerprint zum Abgleich mit der Ausgabe des Installers.

Ohne Web-UI geht es auch per API, nach einer Anmeldung mit Cookie-Datei:
```sh
curl -c fy.cookies http://127.0.0.1:8080/api/v1/auth/login -H 'content-type: application/json' \
  -d '{"username": "admin", "password": "…"}'
curl -b fy.cookies -X POST http://127.0.0.1:8080/api/v1/scouts -H 'content-type: application/json' \
  -d '{"address": "server.example:7443", "fingerprint": "sha256:…", "tags": ["prod"]}'
```

## Scouts aktualisieren

Das Basecamp verteilt die Scout-Builds aus seinem Scout-Verzeichnis (`scout_dir`, beim Release-Archiv `/opt/fybasecamp/scout`). Die Scouts prüfen jedes Update gegen den Public Key, der beim Bauen in sie einkompiliert wurde – selbst ein kompromittiertes Basecamp kann so nur offizielle und keine älteren Builds verteilen.

1. **Schlüssel** einmalig anlegen und gut aufbewahren: `fysign keygen release.key` (`cargo run -p fy-sign -- keygen release.key`). Wer ihn verliert, muss alle Scouts einmal neu installieren.
2. **Release mit Signatur bauen:** `FY_SIGNING_KEY=release.key scripts/build-release.sh 58`. Neben jedem Scout liegt dann `scout/<target>/fyscout.sig`.
3. **Neue Scout-Builds ins Basecamp:** das Release-Archiv wie oben installieren – oder nur `scout/<target>/fyscout` und `fyscout.sig` nach `scout_dir` kopieren. Das Basecamp erkennt sie ohne Neustart.
4. **Einspielen:** In der Seitenleiste tragen veraltete Scouts ein Update-Symbol. Auf der Detailseite „Jetzt aktualisieren“: Der Scout prüft Signatur, Target und Build, tauscht das Binary und startet neu; die nächste Abfrage zeigt den neuen Build. Mit `auto_update_scouts = true` in `basecamp.toml` geschieht das automatisch.

Nicht möglich ist ein Update, wenn der Scout beim Einrichten nur Lesen erlaubt hat (`--readonly`, ändern mit `sudo -u fyscout /opt/fyscout/fyscout trust <fingerprint>`), `allow_updates = false` in `/etc/fyscout/config.toml` steht oder der Scout ohne bzw. mit anderem Schlüssel gebaut wurde – die Web-UI nennt jeweils den Grund.

Kommt ein neuer Build nicht hoch, stellt der Scout nach drei gescheiterten Starts den vorherigen wieder her (`ExecStartPre` in `fyscout.service`, Details in [docs/TECHSTACK.md](docs/TECHSTACK.md#updates)); die Web-UI zeigt das Update dann als zurückgerollt. Auf dem Server:

```sh
journalctl -u fyscout | grep -i update
ls /opt/fyscout        # fyscout, fyscout.prev, ggf. fyscout.pending (unbestätigt) / fyscout.failed
```

## Alarme

Laufende Alarme zeigt die Glocke unten in der Seitenleiste (mit Anzahl), dazu die Übersicht und die Seite des betroffenen Scouts. Regeln, Benachrichtigungen und der Verlauf stehen in den **Einstellungen** unter „Alarme“.

- **Regeln:** Voreingestellt sind „Scout offline“ (5 Min. ohne Kontakt), „Zertifikat des Scouts geändert“, „Disk fast voll“ (über 90 %) sowie CPU und RAM über 90 % seit 10 Min. Eigene Regeln prüfen CPU, RAM, Swap, Disk (alle oder ein Mountpoint), Load je Kern, fehlenden Kontakt oder Abruffehler, wahlweise für alle Scouts, alle mit einem Tag oder einen einzelnen Scout. Eine Regel löst aus, wenn die Bedingung mindestens die eingestellte Dauer anhält, und gilt erst als behoben, wenn der Wert eine Weile deutlich unter der Schwelle liegt.
- **Benachrichtigungen:** Webhook (JSON), [ntfy](https://ntfy.sh), Discord, Slack und Gotify. Die URL kommt aus dem jeweiligen Dienst (ntfy: Topic-URL, Discord/Slack: Webhook-URL, Gotify: Server-URL plus App-Token). „Testnachricht senden“ prüft die Einstellungen sofort. Gesendet wird beim Auslösen und beim Beheben; schlägt die Zustellung fehl, versucht es das Basecamp bis zu dreimal (nach 10 s, 1 Min. und 5 Min.); „Behoben“ kommt dabei nie vor „Ausgelöst“ an. Wer das Basecamp ohne Internet betreibt, kann einen Webhook im eigenen Netz nutzen.
- **Bestätigen** markiert einen Alarm als „in Arbeit“; Benachrichtigungen laufen trotzdem weiter.
- Der Verlauf beendeter Alarme bleibt 90 Tage erhalten.
