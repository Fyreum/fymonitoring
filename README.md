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
```

## Scout einrichten

1. Fingerprint des Basecamps holen: `fybasecamp fingerprint`
2. Auf dem Server installieren und dem Basecamp vertrauen (`--readonly` verbietet Remote-Updates):
   ```sh
   sudo sh install.sh --trust sha256:… --readonly
   ```
   Der Installer gibt den Fingerprint des Scouts aus. Port 7443 muss vom Basecamp aus erreichbar sein.
3. Scout im Basecamp eintragen (der „Scout hinzufügen“-Dialog folgt):
   ```sh
   curl -X POST http://127.0.0.1:8080/api/v1/scouts -H 'content-type: application/json' \
     -d '{"address": "server.example:7443", "fingerprint": "sha256:…", "tags": ["prod"]}'
   ```
   Ohne `fingerprint` übernimmt das Basecamp das Zertifikat beim ersten Kontakt.
