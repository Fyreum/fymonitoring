# Tech Stack — FyMonitoring

FyMonitoring besteht aus zwei Teilen:

- **Scout** — läuft auf jedem überwachten Server (typischerweise Linux), sammelt CPU-, RAM-, Disk- und Netzwerk-Metriken und puffert sie, bis alle verbundenen Basecamps sie abgeholt haben.
- **Basecamp** — fragt beliebig viele Scouts ab, speichert die Daten dauerhaft und stellt sie in einer Web-UI (Desktop und mobil, Hell/Dunkel) als filterbare Graphen dar.

## Überblick

| Bereich | Wahl |
|---|---|
| Scout | Rust, statisches musl-Binary, tokio (single-threaded), axum/hyper + rustls, SQLite (`rusqlite`, bundled), Metriken direkt aus `/proc` |
| Basecamp-Backend | Rust (axum, tokio, hyper-Client + rustls), SQLite (WAL), ein Binary mit eingebetteter Web-UI |
| Web-UI | React + TypeScript + Vite, Tailwind CSS v4, Lucide-Icons, uPlot für Zeitreihen; später TanStack Query/Router/Table |
| Protokoll | HTTPS mit mTLS und Zertifikats-Pinning, JSON, Pull + Ack |
| Versionierung | Ganzzahlige Build-Nummer je Komponente + separate Protokollversion |
| Updates | Ed25519-signierte Scout-Binaries (`fy-sign`/`fysign`), vom Basecamp verteilt, Rollback per systemd |
| Repo | Cargo-Workspace (`crates/`) + npm-Projekt (`web/`), gemeinsame Crates `fy-protocol`, `fy-tls` und `fy-sign` |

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
| `statvfs()` + `/proc/self/mounts` | Belegung je Mount (Pseudo-FS wie tmpfs/overlay/proc gefiltert, ebenso volle Read-only-Abbilder) |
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
systemd-Unit (`packaging/fyscout.service`): eigener Systembenutzer, `MemoryMax=32M` als Obergrenze, `Restart=always`, Hardening (`ProtectSystem=strict`, `NoNewPrivileges`, …). `/opt/fyscout` bleibt für den Dienst beschreibbar (Remote-Updates), `ExecStartPre` rollt nach misslungenen Updates zurück (siehe [Updates](#updates)).

### API (Basecamp → Scout)
```
GET  /v1/info                         → ScoutInfo (id, hostname, build, protocol, scope, …)
GET  /v1/samples?after=<seq>&limit=N  → SamplesPage
POST /v1/ack   {"seq": N}             → Cursor des aufrufenden Basecamps setzen
POST /v1/update                       → signiertes Binary (nur mit Scope "update"), Header
                                        x-fy-build, x-fy-target, x-fy-signature → {"build"}; dann Neustart
```
Die Typen stehen in `crates/protocol`.

## Verbindung und Pairing

Keine eigene CA nötig — beide Seiten pinnen den Zertifikats-Fingerprint der Gegenseite. Format: `sha256:` + 64 Hex-Zeichen über die DER-Kodierung des Zertifikats (`fy_protocol::Fingerprint`); beim Eingeben werden auch Großbuchstaben und die Doppelpunkt-Schreibweise von `openssl x509 -fingerprint -sha256` akzeptiert.

Der Scout akzeptiert im TLS-1.3-Handshake jedes Client-Zertifikat, dessen Schlüssel der Client besitzt, und prüft danach den Fingerprint gegen die Tabelle `basecamps` (unbekannt → `403`). Ohne Client-Zertifikat scheitert schon der Handshake.

1. Das Basecamp erzeugt beim ersten Start ein selbstsigniertes Client-Zertifikat.
2. In der UI: **„Scout hinzufügen“** → Option „Remote-Updates erlauben“ und die Adresse, unter der Server das Basecamp erreichen → die UI erzeugt einen Einzeiler:
   ```sh
   curl -fsSL https://basecamp.example/install.sh | sudo sh -s -- --base-url https://basecamp.example --trust sha256:AB12… --readonly
   ```
3. Der Installer (`packaging/install.sh`, vom Basecamp ausgeliefert) lädt das Binary für die Architektur, legt Benutzer und Unit an; der Scout erzeugt sein eigenes Zertifikat, speichert Fingerprint + Scope des Basecamps und gibt seinen eigenen Fingerprint aus. Mehrfaches Ausführen ist erlaubt.
4. Im selben Dialog wird die Adresse des Scouts eingetragen, optional mit dem Fingerprint aus Schritt 3. Der Dialog wartet auf den ersten Kontakt und zeigt Host, Build, Rechte und den gepinnten Fingerprint zum Abgleich, bei Fehlern einen Hinweis, was zu tun ist.

- Der Scope (`read_only` / `update`) wird **auf dem Scout** durchgesetzt — ein kompromittiertes Basecamp kann sich nicht selbst hochstufen.
- Weitere Basecamps: `fyscout trust <fp> [--readonly]`, entfernen mit `fyscout untrust <fp>`.
- Ist das Basecamp vom Server aus nicht erreichbar, kann `--base-url` auch auf eine andere Quelle zeigen (später GitHub Releases), die dieselben Pfade anbietet.
- Solange das Basecamp nur per HTTP erreichbar ist, warnt der Dialog: Installer und Binary könnten unterwegs verändert werden. Abhilfe schafft TLS am Basecamp; die Signatur prüft bisher nur der Scout bei Remote-Updates, noch nicht der Installer.

**Annahme:** Da das Basecamp abfragt, braucht jeder Server einen erreichbaren Port (Default 7443). Falls das nicht überall geht, kann das Protokoll um einen Reverse-Modus (Scout baut die Verbindung auf) erweitert werden.

## Basecamp

- **Identität:** Beim ersten Start entsteht `data_dir/cert.pem` + `key.pem` (selbstsigniert, `fy-tls`, dasselbe Crate wie beim Scout). `fybasecamp fingerprint` gibt den Fingerprint für `fyscout trust` aus.
- **Scout-Verwaltung:** Adresse (`host[:port]`, Default-Port 7443), optional der erwartete Fingerprint, Anzeigename und Tags. Ohne Fingerprint pinnt das Basecamp beim ersten Kontakt (TOFU); ändert sich das Zertifikat danach, bricht der Abruf mit einer deutlichen Meldung ab, bis der Fingerprint bestätigt oder zurückgesetzt wird.
- **Poller:** ein Task pro Scout. Je Durchlauf `GET /v1/info` (Hostname, Build, Scope, Protokollversion), dann Seiten zu je 1000 Messwerten ab `last_seq`; jede Seite wird in einer Transaktion gespeichert und erst danach bestätigt (at-least-once). Fehler landen in `last_error`, der Abstand wächst bis 5 min. Meldet ein Scout eine neue `scout_uid` (neu installiert), beginnt der Abruf wieder bei 0.
- **Speicher:** SQLite (WAL, `data_dir/basecamp.db`), ein Schreib- und ein Lese-Handle. `samples` hat eine Zeile pro Scout und Zeitpunkt (CPU, RAM, Swap, Load, Netz summiert über alle Interfaces), `disk_samples` eine pro Mount; Primärschlüssel `(scout_id, ts_ms[, mount])`, doppelt gelieferte Werte werden ignoriert. Aufbewahrung `retention_days` (Default 30), stündlich bereinigt.
  - Größenordnung: 100 Scouts × 10 s ≈ 860 000 Zeilen/Tag — unkritisch für SQLite.
  - Später: Rollup-Tabellen (1 min / 1 h, min/avg/max) für lange Zeiträume; bei mehreren hundert Scouts ist TimescaleDB der Upgrade-Pfad.
- **Zeitreihen:** Die API mittelt serverseitig in Fenster fester Breite (`step`), ausgerichtet an Vielfachen von `step`, damit sich Punkte beim Nachladen nicht verschieben. Alle Scouts teilen dieselbe Zeitachse; leere Fenster sind `null` (Lücke im Chart).
- **Web-Server:** axum liefert die REST-API unter `/api/v1` und die per `rust-embed` eingebettete Web-UI (`web/dist`, SPA-Fallback auf `index.html`). Fehlt der Web-Build beim Kompilieren, zeigt `/` einen Hinweis statt der UI.
- **Installer-Dateien** (ohne Login abrufbar, enthalten keine Geheimnisse): `/install.sh`, `/scout/config.toml` und `/scout/fyscout.service` sind einkompiliert, `/scout/<target>/fyscout` und die Signatur `/scout/<target>/fyscout.sig` kommen aus `scout_dir` (Default `data_dir/scout`), damit Scout-Builds ohne neues Basecamp ausgetauscht werden können. Nur die drei bekannten Targets werden ausgeliefert.
- **Login** (`crates/basecamp/src/auth.rs`): Konten in der Tabelle `users`, Passwörter als argon2id (Standardparameter, ~19 MiB; höchstens zwei Berechnungen parallel). Alle Konten sind gleichberechtigt.
  - **Sitzungen:** 32 Zufallsbytes als Cookie `fy_session` (`HttpOnly`, `SameSite=Strict`, `Secure` sobald ein Proxy `X-Forwarded-Proto: https` setzt). Die Datenbank kennt nur den SHA-256 des Tokens. Ablauf nach 30 Tagen ohne Aktivität, die Verlängerung wird höchstens stündlich geschrieben. Passwortwechsel beendet alle anderen Sitzungen des Kontos.
  - **Erstes Konto:** Solange es keines gibt, schreibt das Basecamp einen Einrichtungscode (`XXXX-XXXX`) ins Log; die Web-UI verlangt ihn für die Einrichtung. Wer die UI zuerst erreicht, kann sie so nicht übernehmen. Alternativ `fybasecamp user add <name>`.
  - **CLI:** `fybasecamp user add|passwd|remove|list` arbeitet direkt auf der Datenbank, auch während das Basecamp läuft. Passwörter kommen verdeckt aus dem Terminal oder als erste Zeile von stdin.
  - **Schutz:** Ändernde Anfragen nur von derselben Origin (`Sec-Fetch-Site`, sonst `Origin` gegen `Host`). Höchstens 10 Fehlversuche (Login, Einrichtungscode, aktuelles Passwort) je IP bzw. IPv6-/64 in 15 min, danach 429 mit `Retry-After`. Unbekannte Benutzernamen kosten dieselbe Zeit wie falsche Passwörter. Alle Antworten tragen `X-Frame-Options: DENY`, `frame-ancestors 'none'`, `nosniff` und `Referrer-Policy: same-origin`.
  - Ohne Login erreichbar: `auth/session|login|setup|logout`, die Installer-Dateien und die statische Web-UI.
- **HTTPS:** Das Basecamp spricht selbst nur HTTP und lauscht standardmäßig auf `127.0.0.1`. Für Zugriff von außen gehört ein Reverse-Proxy mit HTTPS davor (README); lauscht es auf einer anderen Adresse, warnt es beim Start. Eingebautes TLS (`rustls-acme`) und OIDC sind spätere Optionen.
- **Auslieferung:** als systemd-Dienst oder Docker-Image, beides aus demselben `Dockerfile`.
  - **Release-Archiv** `fymonitoring-b<N>-linux-<arch>.tar.gz` (x86_64, aarch64): Basecamp, `install.sh` (`packaging/install-basecamp.sh`), Unit, Default-Config und die Scout-Binaries aller Architekturen. Installation ohne Internet; erneutes Ausführen aktualisiert, `--uninstall [--purge]` entfernt.
  - **Layout:** `/opt/fybasecamp/{fybasecamp,scout/<target>/fyscout}` (root-eigen, Binary wird per Umbenennen ersetzt), Link `/usr/local/bin/fybasecamp`, `/etc/fybasecamp/basecamp.toml` (`0640 root:fybasecamp`, nur beim ersten Mal angelegt), `/var/lib/fybasecamp` als `StateDirectory`.
  - **Unit** `packaging/fybasecamp.service`: Systembenutzer, `UMask=0077`, keine Capabilities, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp/Devices`, `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`, `MemoryDenyWriteExecute`, `SystemCallFilter=@system-service ~@privileged ~@resources`.
  - **Docker-Image** auf `distroless/static` als `nonroot`, Volume `/data`, Scout-Binaries unter `/usr/share/fybasecamp/scout`, `HEALTHCHECK` per `fybasecamp healthcheck` (eigener Mini-HTTP-Check, das Image hat weder Shell noch curl). `compose.yaml` als Beispiel.
  - **CLI auf dem Server:** ohne `--config` gelten `$FYBASECAMP_CONFIG`, `./basecamp.toml`, `/etc/fybasecamp/basecamp.toml`. Von root angelegte Dateien im Datenverzeichnis (Datenbank, Zertifikat) bekommen dessen Besitzer, damit `sudo fybasecamp user add` den Dienst nicht aussperrt.

### Konfiguration
`basecamp.toml` im Arbeitsverzeichnis oder `--config <pfad>`; fehlt die Datei, gelten die Defaults. Vorlage: `packaging/basecamp.toml` (`listen`, `data_dir`, `poll_interval_secs`, `retention_days`, `scout_dir`, `auto_update_scouts`).

### REST-API (Web-UI → Basecamp)
```
GET    /api/v1/auth/session          → {"user": {"name"} | null, "setup_required"}   (ohne Login)
POST   /api/v1/auth/login            {"username", "password"} → setzt das Sitzungs-Cookie; 401 / 429
POST   /api/v1/auth/setup            {"code", "username", "password"} → erstes Konto; 403 / 409
POST   /api/v1/auth/logout           → 204, löscht die Sitzung
POST   /api/v1/auth/password         {"current", "new"} → 204; beendet andere Sitzungen; 403 bei falschem Passwort
GET    /api/v1/basecamp              → Build, Protokoll, Fingerprint, Abfragetakt, verfügbare Scout-Targets,
                                       signierte Scout-Builds (scout_releases, latest_scout_build), auto_update_scouts
GET    /api/v1/scouts                → alle Scouts mit letztem Messwert und Disks
POST   /api/v1/scouts                {"address", "fingerprint"?, "name"?, "tags"?} → 201 / 409
GET    /api/v1/scouts/{id}
PATCH  /api/v1/scouts/{id}           {"address"?, "name"?, "tags"?, "fingerprint"?}  (name/fingerprint: null setzt zurück)
DELETE /api/v1/scouts/{id}           → Scout samt Messwerten löschen
POST   /api/v1/scouts/{id}/poll      → sofort abfragen statt die Wartezeit nach Fehlern abzuwarten (202)
POST   /api/v1/scouts/{id}/update    → neuesten signierten Build einspielen; antwortet mit dem Scout, sobald er
                                       installiert hat (dann Neustart); 409 nicht möglich/läuft schon, 502 Scout lehnt ab
GET    /api/v1/series?from&to&step&scout
       → {"t": [s…], "scouts": {"<id>": {"cpu", "mem", "swap", "load1", "net_rx", "net_tx", "disks"?}}}
```
Jeder Scout trägt `update`: `available_build` (neuerer Build für sein Target), `blocker` (`read_only`, `disabled`, `no_key`, `key_mismatch`), Stand des letzten Updates (`state` = `running` | `sent` | `done` | `failed`, `target_build`, `error`, `changed_ms`) und `failed_build` (vom Scout zurückgerollt). Alle Endpunkte außer den ersten vier verlangen eine Sitzung (sonst 401). Zeiten in Unix-Millisekunden (`t` in Sekunden, wie uPlot es erwartet). Ohne `step` wählt der Server ~600 Punkte. `disks` (Belegung je Mountpoint in %) kommt nur mit, wenn `scout` gesetzt ist — die Übersicht braucht sie nicht. Fehler kommen als `{"error": "…"}`.

## Web-UI

- React + TypeScript + Vite als SPA (kein SSR nötig — sie liegt hinter einem Login und wird vom Basecamp ausgeliefert).
- Tailwind CSS v4; alle Farben als CSS-Variablen mit Hell- und Dunkel-Wert (siehe `DESIGN.md`, Quelle `web/src/styles.css`). Theme: Auto/Hell/Dunkel.
- **uPlot** für Zeitreihen (~50 KB, flüssig bei 100 000+ Punkten); Sparklines ebenfalls uPlot, Gauges/Balken als eigenes SVG/CSS statt großer Chart-Bibliothek.
- Daten kommen über `web/src/data/api.ts` aus der REST-API und werden im Abfragetakt des Basecamps nachgeladen (`usePolling` → `useFleet`/`useScoutDetail`, pausiert in Hintergrund-Tabs). Die Fensterbreite der Zeitreihe ist mindestens 1,5 Messintervalle, damit keine Lücken entstehen. Ist kein Basecamp erreichbar (z. B. `npm run dev` ohne Backend) oder steht `?demo` in der URL, zeigt die UI Demo-Daten.
- Routing: eigener Mini-Router (`web/src/router.tsx`, History-API, ~80 Zeilen) für `/` und `/scouts/{id}`; das Basecamp liefert für unbekannte Pfade `index.html` aus. Zeiträume: 15 Min, 1 Std, 6 Std, 24 Std, 7 Tage — die Auswahl gilt seitenübergreifend.
- Dialoge mit dem nativen `<dialog>` (Fokusfalle, Escape, Top-Layer gratis). Erst wenn Filterzustand in der URL, Caching über Seiten hinweg oder sortierbare Großtabellen nötig werden, lohnen TanStack Router/Query/Table.
- Schriften selbst gehostet (`@fontsource-variable/inter`, `…/jetbrains-mono`), da das Basecamp evtl. ohne Internet läuft.
- PWA-Manifest, damit sich das Basecamp auf dem Handy installieren lässt.

## Versionierung

- **Build-Nummer** je Komponente als einzige Quelle der Wahrheit, z. B. `fyscout b57`, `fybasecamp b132`. Gesetzt über die Umgebungsvariable `FY_BUILD` beim Build (CI zählt hoch, lokal Default `0`), per `build.rs` als Konstante einkompiliert (`fy_protocol::Build`). Update-Entscheidung = einfacher Vergleich „größer als“.
- **Protokollversion** `fy_protocol::PROTOCOL_VERSION` — steigt nur bei inkompatiblen API-Änderungen. Das Basecamp unterstützt einen Bereich; Scouts außerhalb davon werden als „Update nötig“ angezeigt.
- **Warum kein SemVer:** Für Auto-Updates zählt nur „neuer?“ — eine ganze Zahl ist dafür eindeutig; die Kompatibilität steckt in der Protokollversion statt im Versionsstring.
- Release-Tags: `scout/b57`, `basecamp/b132`.

## Updates

**Scout (vom Basecamp verteilt):**

1. **Signatur:** Ed25519 über `ring`, Crate `fy-sign` (Bibliothek für Scout und Basecamp, Werkzeug `fysign`). Signiert wird nicht das Binary allein, sondern eine Nachricht, die es an Target und Build bindet:
   ```
   fymonitoring/scout-update/v1
   target=x86_64-unknown-linux-musl
   build=57
   sha256=<64 Hex-Zeichen über das Binary>
   ```
   Eine Signatur lässt sich so weder für ein anderes Target noch für eine andere (z. B. ältere) Build-Nummer verwenden.
2. **Schlüssel:** `fysign keygen release.key` legt die Schlüsseldatei an (Zeilen `public-key:` und `secret-key:`, Base64; `*.key` steht in `.gitignore`). Der Public Key wird beim Bauen über `FY_UPDATE_PUBKEY` in den Scout einkompiliert (`build.rs`, `fysign pubkey`). Scouts ohne Schlüssel (lokale Builds) lehnen jedes Update mit einer klaren Meldung ab, `fyscout version` zeigt den Schlüssel. Ein neuer Schlüssel heißt: Scouts einmal mit dem Installer neu installieren.
3. **Release-Build:** `FY_SIGNING_KEY=release.key scripts/build-release.sh 57`. Das Skript liest den Public Key aus der Datei und übergibt ihn als Build-Arg (damit ein anderer Schlüssel den Build-Cache ungültig macht), die Datei selbst nur als BuildKit-Secret. Nach jedem Scout-Build schreibt `fysign sign` die Signatur `scout/<target>/fyscout.sig` (TOML: `format`, `target`, `build`, `size`, `sha256`, `key`, `signature`). Ohne Schlüssel: Warnung und Scouts ohne Remote-Updates.
4. **Basecamp:** liest die Signaturen in `scout_dir` (erneut, sobald sich Dateien ändern; ungültige landen mit Grund im Log) und kennt so den neuesten Build je Target. Je Scout prüft es, ob ein neuerer Build existiert und was dagegen spricht: Scope `read_only`, `allow_updates = false`, Scout ohne Schlüssel oder mit anderem Schlüssel. `POST /api/v1/scouts/{id}/update` vergleicht Binary und Signatur und sendet es an `POST /v1/update` (Header `x-fy-build`, `x-fy-target`, `x-fy-signature`, nur mit gepinntem Zertifikat, höchstens vier Scouts gleichzeitig). Der Stand (`running` → `sent` → `done` / `failed`) steht in der Datenbank; Verbindungsfehler während des Neustarts gelten nicht als Abruffehler.
5. **Automatisch** (`auto_update_scouts = true`, Default aus): Der Poller spielt nach einem erfolgreichen Abruf den neueren Build ein. Einen zurückgerollten Build versucht er nie erneut, nach anderen Fehlern frühestens nach einer Stunde. Von Hand geht es jederzeit.
6. **Scout (`POST /v1/update`):** nur mit Scope `update` und `allow_updates = true`. Vor dem ersten Byte des Bodys: Target muss passen, Build muss größer sein als der laufende (kein Downgrade, keine Wiederholung), `Content-Length` höchstens 32 MiB, kein weiteres Update gleichzeitig und keines, solange das letzte noch nicht bestätigt ist. Der Body wird stückweise nach `fyscout.new` geschrieben und dabei gehasht (nie ganz im RAM), dann prüft der Scout die Signatur gegen seinen Public Key und ob `fyscout.new version` genau diesen Build meldet (fängt z. B. falsche Architekturen ab).
7. **Austausch:** `fyscout` wird als `fyscout.prev` verlinkt, `fyscout.pending` vermerkt Build und Startversuche, dann wird `fyscout.new` atomar in `fyscout` umbenannt – es gibt keinen Moment ohne Binary. Der Scout antwortet und beendet sich, systemd startet den neuen Build (`Restart=always`).
8. **Rollback:** `ExecStartPre=-/opt/fyscout/fyscout.prev preflight` läuft vor jedem Start – bewusst mit dem *vorherigen* Build, der nachweislich lief, denn ein kaputter neuer Build könnte sich nicht selbst zurückrollen. Er zählt die Startversuche in `fyscout.pending`; scheitert der neue Build dreimal, benennt er `fyscout.prev` zurück in `fyscout` und vermerkt den Build in `fyscout.failed`. Läuft der neue Build 60 s, löscht er `fyscout.pending` – das Update ist bestätigt. Einen zurückgerollten Build meldet der Scout in `GET /v1/info` (`failed_update`), bis ein mindestens so neuer läuft; das Basecamp zeigt „zurückgerollt“.

Durch die Signatur kann selbst ein kompromittiertes Basecamp nur offizielle Builds verteilen – und keine älteren als die laufenden. Pfad und Header von `POST /v1/update` bleiben über Protokollversionen hinweg gleich, damit sich auch veraltete Scouts aktualisieren lassen.

**Basecamp:** prüft GitHub Releases auf eine höhere Build-Nummer und zeigt einen Hinweis; Update per `docker pull` oder Austausch des Binaries.

## Repo-Struktur

```
fymonitoring/
├─ crates/
│  ├─ protocol/    # fy-protocol: gemeinsame Typen, Build, PROTOCOL_VERSION
│  ├─ tls/         # fy-tls: Zertifikat erzeugen/laden, Fingerprint, rustls-Provider
│  ├─ sign/        # fy-sign: Ed25519-Signaturen für Scout-Updates, Werkzeug fysign
│  ├─ scout/       # fyscout
│  └─ basecamp/    # fybasecamp
├─ web/            # React-App (npm)
├─ packaging/      # Installer, systemd-Units, Default-Configs für Scout und Basecamp
├─ scripts/        # Build-Hilfen
├─ docs/           # dieses Dokument
└─ DESIGN.md       # Design-System der Web-UI
```

`[FY_SIGNING_KEY=<datei>] scripts/build-release.sh <N> [--image]` baut alles per Docker: Web-UI (node), dann mit `cargo-zigbuild` (gepinntes Image `ghcr.io/rust-cross/cargo-zigbuild`) den Scout für x86_64/aarch64/armv7 und das Basecamp für x86_64/aarch64 als statische musl-Binaries – auf der Build-Plattform, ohne QEMU. Ergebnis in `dist/b<N>/` samt `SHA256SUMS` und – mit Schlüssel – den Signaturen der Scouts; Cargo-Registry und `target/` liegen in BuildKit-Caches. Für schnelle Tests baut `scripts/build-scout.sh` nur den Scout für x86_64 (Alpine). Die CI soll später dasselbe Dockerfile verwenden.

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
- [x] Installer per Einzeiler vom Basecamp (getestet im Container mit Stubs für systemd)
- [x] Scout und Basecamp: Installer und systemd-Units unter echtem systemd getestet (Debian-12-Container)
- [ ] Installation auf einem echten Server (VM/Hardware) testen
- [x] Basecamp: Zertifikat, Scout-Verwaltung mit Pinning, Poller, Speicher, REST-API, eingebettete Web-UI
- [x] Web-UI an die echte API angebunden (Demo-Daten als Fallback)
- [x] Basecamp: Login mit Konten, Sitzungen, Einrichtungscode und CLI (`fybasecamp user`)
- [x] Basecamp: systemd-Dienst mit Installer, Docker-Image, Release-Build für alle Architekturen
- [ ] Basecamp: Rollups für lange Zeiträume, eingebautes TLS
- [x] Web-UI: „Scout hinzufügen“-Dialog mit Install-Einzeiler und Verbindungsprüfung
- [x] Web-UI: Scout-Detailseite (CPU, RAM/Swap, Load, Netz, Disks im Verlauf), Bearbeiten und Entfernen
- [ ] CI: musl-Builds, Signieren, Releases mit Build-Nummern
- [ ] Update-Mechanismus inkl. Rollback
