<img src="assets/icon.svg" width="64" height="64" alt="">

# FyMonitoring

Leichtgewichtiges System-Monitoring: **Scouts** sammeln auf Servern CPU-, RAM-, Disk- und Netzwerk-Metriken und puffern sie, bis jedes verbundene **Basecamp** sie abgeholt hat. Das Basecamp speichert die Daten und visualisiert sie in einer Web-UI.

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

`scripts/build-release.sh <build>` erzeugt in `dist/b<build>/` je Architektur (x86_64, aarch64) ein Archiv mit Basecamp, Installer, systemd-Unit, Konfiguration und den Scout-Binaries für alle unterstützten Server. Die Installation braucht kein Internet.

Damit das Basecamp Scouts später remote aktualisieren kann, das Release mit dem Signaturschlüssel bauen: `FY_SIGNING_KEY=release.key scripts/build-release.sh 57` (Schlüssel einmalig mit `fysign keygen` anlegen und sicher aufbewahren, siehe [Scouts aktualisieren](#scouts-aktualisieren)). Ohne Schlüssel entstehen Scouts, die keine Remote-Updates annehmen.

### Als systemd-Dienst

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

Ohne `--config` sucht `fybasecamp` die Konfiguration in `$FYBASECAMP_CONFIG`, `./basecamp.toml` und `/etc/fybasecamp/basecamp.toml`. Als root angelegte Dateien übergibt es dem Besitzer des Datenverzeichnisses.

### Zugriff von außen

Das Basecamp spricht selbst kein HTTPS und lauscht standardmäßig nur auf `127.0.0.1:8080`. Für Zugriff von außen einen Reverse-Proxy mit HTTPS davorsetzen, z. B. Caddy (holt das Zertifikat selbst):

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
4. **Einspielen:** In der Übersicht tragen veraltete Scouts „Update verfügbar“. Auf der Detailseite „Jetzt aktualisieren“: Der Scout prüft Signatur, Target und Build, tauscht das Binary und startet neu; die nächste Abfrage zeigt den neuen Build. Mit `auto_update_scouts = true` in `basecamp.toml` geschieht das automatisch.

Nicht möglich ist ein Update, wenn der Scout beim Einrichten nur Lesen erlaubt hat (`--readonly`, ändern mit `sudo /opt/fyscout/fyscout trust <fingerprint>`), `allow_updates = false` in `/etc/fyscout/config.toml` steht oder der Scout ohne bzw. mit anderem Schlüssel gebaut wurde – die Web-UI nennt jeweils den Grund.

Kommt ein neuer Build nicht hoch, stellt der Scout nach drei gescheiterten Starts den vorherigen wieder her (`ExecStartPre` in `fyscout.service`, Details in [docs/TECHSTACK.md](docs/TECHSTACK.md#updates)); die Web-UI zeigt das Update dann als zurückgerollt. Auf dem Server:

```sh
journalctl -u fyscout | grep -i update
ls /opt/fyscout        # fyscout, fyscout.prev, ggf. fyscout.pending (unbestätigt) / fyscout.failed
```
