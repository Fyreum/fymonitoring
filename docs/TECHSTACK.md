# Tech Stack — FyMonitoring

FyMonitoring besteht aus zwei Teilen:

- **Scout** — läuft auf jedem überwachten Server (typischerweise Linux), sammelt CPU-, RAM-, Disk- und Netzwerk-Metriken und puffert sie, bis alle verbundenen Basecamps sie abgeholt haben.
- **Basecamp** — fragt beliebig viele Scouts ab, speichert die Daten dauerhaft und stellt sie in einer Web-UI (Desktop und mobil, Hell/Dunkel) als filterbare Graphen dar.

## Überblick

| Bereich | Wahl |
|---|---|
| Scout | Rust, statisches musl-Binary, tokio (single-threaded), axum/hyper + rustls, SQLite (`rusqlite`, bundled), Metriken direkt aus `/proc` |
| Basecamp-Backend | Rust (axum, tokio, reqwest + rustls), SQLite (WAL) mit Rollups, ein Binary mit eingebetteter Web-UI |
| Web-UI | React + TypeScript + Vite, Tailwind CSS v4, Lucide-Icons, uPlot für Zeitreihen; später TanStack Query/Router/Table |
| Protokoll | HTTPS mit mTLS und Zertifikats-Pinning, JSON, Pull + Ack |
| Versionierung | Ganzzahlige Build-Nummer je Komponente + separate Protokollversion |
| Updates | Ed25519-signierte Scout-Binaries, vom Basecamp verteilt |
| Repo | Cargo-Workspace (`crates/`) + npm-Projekt (`web/`), gemeinsames Crate `fy-protocol` |

## Warum Rust für beide Teile

- **Scout:** Kein Garbage Collector, keine schwere Runtime → realistisch 3–8 MB RSS (Go: eher 10–20 MB, Node/Python: ein Vielfaches). Statisch gegen musl gelinkt läuft dasselbe Binary auf jeder Distribution ohne Abhängigkeiten — Voraussetzung für die Installation mit einem Befehl.
- **Basecamp:** Die Protokolltypen liegen im gemeinsamen Crate `fy-protocol`. Inkompatible Änderungen fallen dem Compiler auf, nicht erst in Produktion. Eine Toolchain für beide Teile.
- **Tradeoff:** Steilere Lernkurve und längere Compilezeiten. Go wäre die pragmatische Alternative und kostet ca. 10 MB mehr RAM pro Scout.

## Scout

### Metriken
Direkt aus dem Kernel gelesen, ohne Zusatzbibliothek (`sysinfo` lädt deutlich mehr als nötig):

| Quelle | Metrik |
|---|---|
| `/proc/stat` | CPU-Auslastung (Delta zwischen zwei Messungen), Kerne |
| `/proc/meminfo` | RAM gesamt/belegt/verfügbar, Swap |
| `/proc/loadavg` | Load 1/5/15 |
| `statvfs()` + `/proc/self/mounts` | Belegung je Mount (Pseudo-FS wie tmpfs/overlay/proc gefiltert) |
| `/proc/diskstats` | Disk-I/O (später) |
| `/proc/net/dev` | Netzwerk rx/tx pro Interface (Rate) |

Default-Intervall 10 s, konfigurierbar.

### Puffer
SQLite (`/var/lib/fyscout/scout.db`) mit einer streng monoton steigenden Sequenznummer `seq` je Messung und dem Abruf-Stand pro Basecamp (Schema in `crates/scout/src/store.rs`):

```sql
CREATE TABLE samples   (seq INTEGER PRIMARY KEY AUTOINCREMENT, ts_ms INTEGER NOT NULL, body TEXT NOT NULL);
CREATE TABLE basecamps (fingerprint TEXT PRIMARY KEY, scope TEXT NOT NULL,
                        acked_seq INTEGER NOT NULL DEFAULT 0, added_ms INTEGER NOT NULL, last_ack_ms INTEGER);

-- Aufräumen (jede Minute):
DELETE FROM samples
 WHERE seq <= (SELECT MIN(acked_seq) FROM basecamps)   -- alle Basecamps haben bestätigt
    OR ts_ms < :now_ms - :retention_ms;                 -- oder zu alt
```

- `AUTOINCREMENT` garantiert, dass eine `seq` nie wiederverwendet wird – auch wenn der Puffer zwischenzeitlich leer war.
- `body` ist der JSON-Snapshot ohne `seq`; `GET /v1/samples` setzt die Antwort direkt aus diesen Texten zusammen, ohne sie zu parsen.
- Ein Ack kann nur wachsen und nie über die zuletzt vergebene `seq` hinaus.
- Holt ein Basecamp nie ab, greift das Zeitlimit (`retention_hours`). Ein neu hinzugefügtes Basecamp startet bei `acked_seq = 0` und bekommt alles, was noch gepuffert ist.
- `PRAGMA cache_size` = 256 KiB, `journal_mode = WAL`.

### Gemessen (Build b1, WSL2, x86_64-musl)

| | |
|---|---|
| Binary (statisch, gestrippt) | 3,0 MB |
| RSS im Leerlauf | ≈ 3,0 MB |
| RSS-Spitze bei 400 Abrufen à 2 000 Messwerte, 16 parallel | ≈ 3,5 MB |
| Threads | 1 |

### Konfiguration
`/etc/fyscout/config.toml` (siehe `packaging/config.toml`): Listen-Adresse, Intervall, `retention_hours`, `allow_updates` (globaler Schalter — überstimmt jeden Pairing-Scope).

### Betrieb
systemd-Unit (`packaging/fyscout.service`): eigener Systembenutzer, `MemoryMax=32M` als Obergrenze, `Restart=always`, Hardening (`ProtectSystem=strict`, `NoNewPrivileges`, …).

### API (Basecamp → Scout)
```
GET  /v1/info                         → ScoutInfo (id, hostname, build, protocol, scope, …)
GET  /v1/samples?after=<seq>&limit=N  → SamplesPage
POST /v1/ack   {"seq": N}             → Cursor des aufrufenden Basecamps setzen
POST /v1/update                       → signiertes Binary (nur mit Scope "update")
```
Die Typen stehen in `crates/protocol`.

## Verbindung und Pairing

Keine eigene CA nötig — beide Seiten pinnen den Zertifikats-Fingerprint der Gegenseite. Format: `sha256:` + 64 Hex-Zeichen über die DER-Kodierung des Zertifikats (`fy_protocol::Fingerprint`); beim Eingeben werden auch Großbuchstaben und die Doppelpunkt-Schreibweise von `openssl x509 -fingerprint -sha256` akzeptiert.

Der Scout akzeptiert im TLS-1.3-Handshake jedes Client-Zertifikat, dessen Schlüssel der Client besitzt, und prüft danach den Fingerprint gegen die Tabelle `basecamps` (unbekannt → `403`). Ohne Client-Zertifikat scheitert schon der Handshake.

1. Das Basecamp erzeugt beim ersten Start ein selbstsigniertes Client-Zertifikat.
2. In der UI: **„Scout hinzufügen“** → Option „Remote-Updates erlauben“ → die UI erzeugt einen Einzeiler:
   ```sh
   curl -fsSL https://basecamp.example/install.sh | sudo sh -s -- --trust sha256:AB12… --readonly
   ```
3. Der Installer (`packaging/install.sh`) lädt das Binary für die Architektur, legt Benutzer und Unit an; der Scout erzeugt sein eigenes Zertifikat, speichert Fingerprint + Scope des Basecamps und gibt seinen eigenen Fingerprint aus.
4. Im Basecamp wird die Adresse des Scouts eingetragen; das Basecamp pinnt dessen Fingerprint (Anzeige zum Abgleich).

- Der Scope (`read_only` / `update`) wird **auf dem Scout** durchgesetzt — ein kompromittiertes Basecamp kann sich nicht selbst hochstufen.
- Weitere Basecamps: `fyscout trust <fp> [--readonly]`, entfernen mit `fyscout untrust <fp>`.
- Ist das Basecamp vom Server aus nicht erreichbar, kann der Installer auch von GitHub Releases geladen werden (`--base-url`).

**Annahme:** Da das Basecamp abfragt, braucht jeder Server einen erreichbaren Port (Default 7443). Falls das nicht überall geht, kann das Protokoll um einen Reverse-Modus (Scout baut die Verbindung auf) erweitert werden.

## Basecamp

- **Poller:** ein Task pro Scout; holt Seiten ab `last_seq`, schreibt sie in einer Transaktion und ackt erst danach (at-least-once). Der Primärschlüssel `(scout_id, seq)` macht doppelt gelieferte Daten harmlos.
- **Speicher:** SQLite (WAL) mit breiten Tabellen — eine Zeile pro Messzeitpunkt (`samples`), dazu `disk_samples` (pro Mount) und `net_samples` (pro Interface). Rollup-Tabellen für 1 min und 1 h (min/avg/max) mit eigener Aufbewahrung; Abfragen wählen die Auflösung passend zum Zeitraum.
  - Größenordnung: 100 Scouts × 10 s ≈ 860 000 Zeilen/Tag — unkritisch für SQLite.
  - Storage hinter einem Trait; bei mehreren hundert Scouts ist TimescaleDB der Upgrade-Pfad.
- **Metadaten je Scout:** Anzeigename (Default: Hostname, umbenennbar), Tags, Update-Richtlinie, gepinnter Fingerprint.
- **Web-Server:** axum liefert REST-API und Server-Sent Events für Live-Ansichten; die gebaute Web-UI wird per `rust-embed` ins Binary eingebettet. Login zunächst als einzelner Admin (argon2 + Session-Cookie), OIDC später. TLS eingebaut (`rustls-acme`) oder hinter einem Reverse-Proxy wie Caddy.
- **Auslieferung:** einzelnes Binary und Docker-Image.

## Web-UI

- React + TypeScript + Vite als SPA (kein SSR nötig — sie liegt hinter einem Login und wird vom Basecamp ausgeliefert).
- Tailwind CSS v4; alle Farben als CSS-Variablen mit Hell- und Dunkel-Wert (siehe `DESIGN.md`, Quelle `web/src/styles.css`). Theme: Auto/Hell/Dunkel.
- **uPlot** für Zeitreihen (~50 KB, flüssig bei 100 000+ Punkten); Sparklines ebenfalls uPlot, Gauges/Balken als eigenes SVG/CSS statt großer Chart-Bibliothek.
- Mit der echten API kommen dazu: TanStack Query (Caching, Polling), TanStack Router (Filterzustand in der URL → teilbare Ansichten), TanStack Table (Sortieren/Filtern), Radix Primitives für Dialoge/Dropdowns.
- Schriften selbst gehostet (`@fontsource-variable/inter`, `…/jetbrains-mono`), da das Basecamp evtl. ohne Internet läuft.
- PWA-Manifest, damit sich das Basecamp auf dem Handy installieren lässt.

## Versionierung

- **Build-Nummer** je Komponente als einzige Quelle der Wahrheit, z. B. `fyscout b57`, `fybasecamp b132`. Gesetzt über die Umgebungsvariable `FY_BUILD` beim Build (CI zählt hoch, lokal Default `0`), per `build.rs` als Konstante einkompiliert (`fy_protocol::Build`). Update-Entscheidung = einfacher Vergleich „größer als“.
- **Protokollversion** `fy_protocol::PROTOCOL_VERSION` — steigt nur bei inkompatiblen API-Änderungen. Das Basecamp unterstützt einen Bereich; Scouts außerhalb davon werden als „Update nötig“ angezeigt.
- **Warum kein SemVer:** Für Auto-Updates zählt nur „neuer?“ — eine ganze Zahl ist dafür eindeutig; die Kompatibilität steckt in der Protokollversion statt im Versionsstring.
- Release-Tags: `scout/b57`, `basecamp/b132`.

## Updates

**Scout (vom Basecamp verteilt):**
1. Jedes Basecamp-Release enthält die passenden Scout-Binaries (`x86_64`, `aarch64`, `armv7`, jeweils musl) samt Ed25519-Signatur.
2. Meldet ein Scout eine niedrigere Build-Nummer und hat das Basecamp den Scope `update`, sendet es das Binary per `POST /v1/update`.
3. Der Scout prüft die Signatur gegen den einkompilierten Public Key und lehnt Downgrades ab.
4. Er schreibt `fyscout.new`, benennt atomar um, behält `fyscout.prev` und beendet sich; systemd startet ihn neu.
5. Stürzt der neue Build wiederholt ab, stellt ein `ExecStartPre`-Schritt `fyscout.prev` wieder her.

Durch die Signatur kann selbst ein kompromittiertes Basecamp nur offizielle Builds verteilen.

**Basecamp:** prüft GitHub Releases auf eine höhere Build-Nummer und zeigt einen Hinweis; Update per `docker pull` oder Austausch des Binaries.

## Repo-Struktur

```
fymonitoring/
├─ crates/
│  ├─ protocol/    # fy-protocol: gemeinsame Typen, Build, PROTOCOL_VERSION
│  ├─ scout/       # fyscout
│  └─ basecamp/    # fybasecamp
├─ web/            # React-App (npm)
├─ packaging/      # install.sh, systemd-Unit, Default-Config
├─ docs/           # dieses Dokument
└─ DESIGN.md       # Design-System der Web-UI
```

Lokal baut `scripts/build-scout.sh` den Scout per Docker (Alpine) als statisches musl-Binary nach `dist/fyscout`. In CI später `cargo-zigbuild` für alle musl-Targets.

rustls läuft mit dem `ring`-Backend, damit kein cmake/nasm nötig ist. Seit rustls 0.23.48 ist `ring` als „ohne Post-Quanten-Schlüsselaustausch“ markiert. Für Monitoring-Daten ist das vertretbar; ein späterer Wechsel auf `aws-lc-rs` ist nur eine Feature-Änderung und lohnt sich, sobald die CI ohnehin per zig/Alpine baut.

## Bewusst verworfen

- **node_exporter + Prometheus + Grafana:** fertig, aber ohne Puffer bis zur Bestätigung, ohne Remote-Updates, ohne Readonly-Pairing und ohne eigenes Design.
- **Go für den Scout:** solide, aber etwa das 2–3-Fache an RAM.
- **Desktop-App fürs Basecamp:** unnötig, die Web-UI ist gefordert.

## Stand und nächste Schritte

- [x] Workspace, `fy-protocol` mit Typen und Versionierung, CLI-Gerüste für Scout und Basecamp
- [x] Web-UI-Gerüst mit Theme (Auto/Hell/Dunkel), Übersicht mit Demo-Daten
- [x] Installer-, systemd- und Config-Vorlagen
- [x] Scout: Collector (`/proc`), SQLite-Puffer, HTTPS-Server mit mTLS, `trust`/`untrust`/`basecamps`/`fingerprint`
- [ ] Scout: Installer und systemd-Unit auf einem echten Server testen
- [ ] Basecamp: Zertifikat, Scout-Verwaltung, Poller, Speicher + Rollups, REST-API, Web-UI einbetten
- [ ] Web-UI an echte API anbinden, Scout-Detailseite, „Scout hinzufügen“-Dialog
- [ ] CI: musl-Builds, Signieren, Releases mit Build-Nummern
- [ ] Update-Mechanismus inkl. Rollback
