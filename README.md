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

## Alarme

Unter **Alarme** in der Web-UI stehen laufende Alarme, Regeln, Benachrichtigungen und der Verlauf. Laufende Alarme zeigen außerdem ein Banner in der Übersicht, eine Karte auf der Seite des Scouts und eine Zahl am Menüpunkt.

- **Regeln:** Voreingestellt sind „Scout offline“ (5 Min. ohne Kontakt), „Zertifikat des Scouts geändert“, „Disk fast voll“ (über 90 %) sowie CPU und RAM über 90 % seit 10 Min. Eigene Regeln prüfen CPU, RAM, Swap, Disk (alle oder ein Mountpoint), Load je Kern, fehlenden Kontakt oder Abruffehler, wahlweise für alle Scouts, alle mit einem Tag oder einen einzelnen Scout. Eine Regel löst aus, wenn die Bedingung mindestens die eingestellte Dauer anhält, und gilt erst als behoben, wenn der Wert eine Weile deutlich unter der Schwelle liegt.
- **Benachrichtigungen:** Webhook (JSON), [ntfy](https://ntfy.sh), Discord, Slack und Gotify. Die URL kommt aus dem jeweiligen Dienst (ntfy: Topic-URL, Discord/Slack: Webhook-URL, Gotify: Server-URL plus App-Token). „Testnachricht senden“ prüft die Einstellungen sofort. Gesendet wird beim Auslösen und beim Beheben; schlägt die Zustellung fehl, versucht es das Basecamp bis zu dreimal (nach 10 s, 1 Min. und 5 Min.). Wer das Basecamp ohne Internet betreibt, kann einen Webhook im eigenen Netz nutzen.
- **Bestätigen** markiert einen Alarm als „in Arbeit“; Benachrichtigungen laufen trotzdem weiter.
- Der Verlauf beendeter Alarme bleibt 90 Tage erhalten.
