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
| `packaging/` | Installer, systemd-Unit, Default-Configs für Scout und Basecamp |
| `scripts/` | Build-Hilfen |

## Entwicklung

```sh
# Rust
cargo test --workspace
FY_BUILD=57 cargo run -p fyscout -- version     # Build-Nummer setzen (Default 0)
scripts/build-scout.sh 57                       # statisches Linux-Binary nach dist/fyscout (braucht Docker)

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

## Anmelden

Beim ersten Aufruf zeigt die Web-UI die Einrichtung des ersten Kontos. Sie verlangt einen Einrichtungscode, den das Basecamp beim Start ins Log schreibt (`journalctl -u fybasecamp | grep Einrichtungscode`). Alternativ das Konto auf dem Server anlegen:

```sh
fybasecamp user add <name>      # Passwort wird abgefragt
fybasecamp user passwd <name>   # neues Passwort, beendet alle Sitzungen des Kontos
fybasecamp user list
fybasecamp user remove <name>
```

Das Basecamp spricht selbst kein HTTPS und lauscht standardmäßig nur auf `127.0.0.1:8080`. Für Zugriff von außen einen Reverse-Proxy mit HTTPS davorsetzen, z. B. Caddy (holt das Zertifikat selbst):

```
basecamp.example {
    reverse_proxy 127.0.0.1:8080
}
```

Der Proxy muss `X-Forwarded-Proto` setzen (Caddy und Traefik tun das von sich aus), damit das Sitzungs-Cookie als `Secure` markiert wird.

## Scout einrichten

1. Scout-Binary im Basecamp hinterlegen, z. B. `data/scout/x86_64-unknown-linux-musl/fyscout` (gebaut mit `scripts/build-scout.sh`).
2. In der Web-UI **Scout hinzufügen** öffnen, die Adresse eintragen, unter der Server das Basecamp erreichen, und den angezeigten Befehl auf dem Server als root ausführen. Port 7443 muss vom Basecamp aus erreichbar sein.
3. Im selben Dialog die Adresse des Servers eintragen. Der Dialog zeigt den ersten Kontakt samt Fingerprint zum Abgleich mit der Ausgabe des Installers.

Ohne Web-UI geht es auch per API, nach einer Anmeldung mit Cookie-Datei:
```sh
curl -c fy.cookies http://127.0.0.1:8080/api/v1/auth/login -H 'content-type: application/json' \
  -d '{"username": "admin", "password": "…"}'
curl -b fy.cookies -X POST http://127.0.0.1:8080/api/v1/scouts -H 'content-type: application/json' \
  -d '{"address": "server.example:7443", "fingerprint": "sha256:…", "tags": ["prod"]}'
```
