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
3. Der Installer (`packaging/install.sh`, vom Basecamp ausgeliefert) lädt das Binary für die Architektur, legt Benutzer und Unit an; der Scout erzeugt sein eigenes Zertifikat, speichert Fingerprint + Scope des Basecamps und gibt seinen eigenen Fingerprint aus. Mehrfaches Ausführen ist erlaubt. `trust` und `fingerprint` ruft der Installer als Dienstbenutzer `fyscout` auf (`runuser`, sonst `setpriv`): `/opt/fyscout` gehört dem Dienst, damit Remote-Updates das Binary tauschen können – root führt es deshalb nie aus.
4. Im selben Dialog wird die Adresse des Scouts eingetragen, optional mit dem Fingerprint aus Schritt 3. Der Dialog wartet auf den ersten Kontakt und zeigt Host, Build, Rechte und den gepinnten Fingerprint zum Abgleich, bei Fehlern einen Hinweis, was zu tun ist.

- Der Scope (`read_only` / `update`) wird **auf dem Scout** durchgesetzt — ein kompromittiertes Basecamp kann sich nicht selbst hochstufen.
- Weitere Basecamps: `fyscout trust <fp> [--readonly]`, entfernen mit `fyscout untrust <fp>` – auf dem Server als Dienstbenutzer, z. B. `sudo -u fyscout /opt/fyscout/fyscout trust <fp>`.
- Ist das Basecamp vom Server aus nicht erreichbar, kann `--base-url` auch auf eine andere Quelle zeigen (später GitHub Releases), die dieselben Pfade anbietet.
- Solange das Basecamp nur per HTTP erreichbar ist, warnt der Dialog: Installer und Binary könnten unterwegs verändert werden. Abhilfe schafft TLS am Basecamp; die Signatur prüft bisher nur der Scout bei Remote-Updates, noch nicht der Installer.

**Annahme:** Da das Basecamp abfragt, braucht jeder Server einen erreichbaren Port (Default 7443). Falls das nicht überall geht, kann das Protokoll um einen Reverse-Modus (Scout baut die Verbindung auf) erweitert werden.

## Basecamp

- **Identität:** Beim ersten Start entsteht `data_dir/cert.pem` + `key.pem` (selbstsigniert, `fy-tls`, dasselbe Crate wie beim Scout). `fybasecamp fingerprint` gibt den Fingerprint für `fyscout trust` aus.
- **Scout-Verwaltung:** Adresse (`host[:port]`, Default-Port 7443), optional der erwartete Fingerprint, Anzeigename und Tags. Ohne Fingerprint pinnt das Basecamp beim ersten Kontakt (TOFU); ändert sich das Zertifikat danach, bricht der Abruf mit einer deutlichen Meldung ab, bis der Fingerprint bestätigt oder zurückgesetzt wird.
- **Poller:** ein Task pro Scout. Je Durchlauf `GET /v1/info` (Hostname, Build, Scope, Protokollversion), dann Seiten zu je 1000 Messwerten ab `last_seq`; jede Seite wird in einer Transaktion gespeichert und erst danach bestätigt (at-least-once). Fehler landen in `last_error`, der Abstand wächst bis 5 min. Meldet ein Scout eine neue `scout_uid` (neu installiert), beginnt der Abruf wieder bei 0.
- **Speicher:** SQLite (WAL, `data_dir/basecamp.db`), ein Schreib- und ein Lese-Handle. `samples` hat eine Zeile pro Scout und Zeitpunkt (CPU, RAM, Swap, Load, Netz summiert über alle Interfaces), `disk_samples` eine pro Mount; Primärschlüssel `(scout_id, ts_ms[, mount])`, doppelt gelieferte Werte werden ignoriert.
  - Größenordnung: 100 Scouts × 10 s ≈ 860 000 Zeilen/Tag — unkritisch für SQLite.
  - Bei mehreren hundert Scouts ist TimescaleDB der Upgrade-Pfad.
- **Rollups** (`crates/basecamp/src/rollup.rs`): `samples_1m`/`samples_10m`/`samples_1h` je Scout und Minute, zehn Minuten bzw. Stunde mit Anzahl Rohwerte `n` sowie Mittel, Minimum und Maximum für CPU und RAM, Mittel und Maximum für Swap, Load und Netz rx/tx; `disk_samples_1m`/`_10m`/`_1h` Mittel und Maximum der Belegung je Mount. Prozentwerte als ganze Zehntelprozent, Load in Hundertsteln – ganze Zahlen belegen in SQLite 1–4 statt 8 Byte.
  - **Vormerken:** Ein Trigger auf `samples` trägt für jede tatsächlich eingefügte Zeile die Stunde in `rollup_pending` ein – auch Stunden weit in der Vergangenheit, wenn ein Scout nach einem Ausfall seinen Puffer liefert. Doppelt gelieferte (ignorierte) Werte lösen nichts aus.
  - **Verdichten:** Ein Task rechnet alle 30 s die vorgemerkten Stunden neu: die Minuten aus den Rohwerten, zehn Minuten und Stunde aus den Minuten (nach `n` gewichtet), jeweils per `INSERT OR REPLACE` ganzer Fenster – idempotent. Höchstens 100 Stunden bzw. 200 ms je Transaktion, damit die Poller nicht warten; zuerst die Stunden der letzten zwei Stunden, dann der Rückstand je Scout am Stück. Die laufende Stunde wird bei jedem Durchlauf neu gerechnet, Rollups hinken also höchstens 30 s hinterher. Stunden, deren Minuten schon abgelaufen sind, werden nur berechnet, wenn es sie noch nicht gibt (so alte Nachlieferungen gehen verloren).
  - **Bestand:** Die Migration merkt alle Stunden mit vorhandenen Rohwerten vor; der Task trägt sie beim ersten Lauf nach (gemessen: 40 Scouts × 30 Tage in ≈ 40 s, Release-Build).
  - **Gemessen** (40 Scouts × 30 Tage synthetisch, 2 Mounts, `cargo test --release -p fybasecamp rollup_bench -- --ignored --nocapture`): Rohwerte 2,0 GB, Rollups 0,4 GB (Stunden für ein Jahr eingerechnet). `GET /series` für alle Scouts vorher/nachher: 24 Std 245 → 49 ms, 7 Tage 1 750 → 41 ms, 30 Tage 8 200 → 28 ms; 90 Tage 70 ms, 1 Jahr 230 ms. Ein Durchlauf im Betrieb (40 laufende Stunden) ≈ 36 ms.
  - **Aufbewahrung** je Auflösung (`retention_days` für Rohwerte, `retention_minute_days` für Minuten und zehn Minuten, `retention_hour_days`; Default 7 / 30 / 730 Tage), stündlich bereinigt. Rohwerte werden erst gelöscht, wenn ihre Stunde verdichtet ist. Rollups bleiben mindestens so lange wie die feinere Auflösung.
- **Zeitreihen:** Die API mittelt serverseitig in Fenster fester Breite (`step`), ausgerichtet an Vielfachen von `step`, damit sich Punkte beim Nachladen nicht verschieben. Alle Scouts teilen dieselbe Zeitachse; leere Fenster sind `null` (Lücke im Chart).
  - **Quelle:** Fenster unter einer Minute kommen aus den Rohwerten. Ab einer Minute wird `step` auf eine glatte Breite aufgerundet (1, 2, 3, 4, 5, 6, 10, 20, 30 min; 1, 2, 3, 4, 6, 8, 12 h; ganze Tage) und aus der gröbsten Stufe gelesen, deren Zeilen glatt hineinpassen – so umfasst jedes Fenster gleich viele Rollup-Zeilen. Reicht die Aufbewahrung der Stufe nicht bis `from` zurück, die nächstgröbere. Bei ~600 Punkten: 6 Std → Rohwerte, 24 Std → 3 min aus `1m`, 7 Tage → 20 min aus `10m`, 30/90 Tage → 2/4 h aus `1h`, 1 Jahr → 1 Tag aus `1h`. Für den Client transparent: Er nimmt `t` aus der Antwort.
- **Web-Server:** axum liefert die REST-API unter `/api/v1` und die per `rust-embed` eingebettete Web-UI (`web/dist`, SPA-Fallback auf `index.html`). Fehlt der Web-Build beim Kompilieren, zeigt `/` einen Hinweis statt der UI.
  - **Verbindungen** (`crates/basecamp/src/server.rs`): eigene Annahme-Schleife mit hyper (HTTP/1.1) statt `axum::serve`, für HTTP und HTTPS gleich. Feste Grenzen (Konstante `LIMITS`, keine Config-Keys): höchstens 256 Verbindungen gleichzeitig, TLS-Handshakes eingerechnet – ist das Limit erreicht, nimmt das Basecamp keine weiteren an, sie warten im Backlog des Betriebssystems (Warnung höchstens einmal pro Minute), statt den Prozess an das Limit offener Dateien laufen zu lassen. TLS-Handshake 10 s, Anfragekopf 15 s (hyper `header_read_timeout`; die Frist beginnt auch nach jeder Antwort neu und ist damit das Leerlauf-Timeout für Keep-Alive), Anfragekörper 30 s ab dem ersten Lesen (danach 400), Antwort 60 s ohne jeden Schreibfortschritt (gemessen wird Stillstand, große Downloads über langsame Leitungen laufen durch).
  - **Lange Anfragen:** Die Web-UI fragt per Polling ab, SSE, WebSockets oder Long-Polling gibt es nicht. `POST …/update` dauert bis ≈ 3 min; währenddessen läuft keine der Fristen, ein allgemeines Lese-Inaktivitäts-Timeout gibt es deshalb bewusst nicht.
  - Handler bekommen die Absenderadresse als `ConnectInfo<SocketAddr>` (Rate-Limit, Sitzungs-IP). Beim Herunterfahren (SIGTERM, Strg+C) endet die Annahme, ruhende Keep-Alive-Verbindungen werden sofort geschlossen, laufende Anfragen zu Ende bearbeitet.
- **Installer-Dateien** (ohne Login abrufbar, enthalten keine Geheimnisse): `/install.sh`, `/scout/config.toml` und `/scout/fyscout.service` sind einkompiliert, `/scout/<target>/fyscout` und die Signatur `/scout/<target>/fyscout.sig` kommen aus `scout_dir` (Default `data_dir/scout`), damit Scout-Builds ohne neues Basecamp ausgetauscht werden können. Nur die drei bekannten Targets werden ausgeliefert.
- **Login** (`crates/basecamp/src/auth.rs`): Konten in der Tabelle `users`, Passwörter als argon2id (Standardparameter, ~19 MiB; höchstens zwei Berechnungen parallel). Alle Konten sind gleichberechtigt.
  - **Sitzungen:** 32 Zufallsbytes als Cookie `fy_session` (`HttpOnly`, `SameSite=Strict`; `Secure` mit eingebautem HTTPS immer, sonst sobald ein Proxy `X-Forwarded-Proto: https` setzt). Die Datenbank kennt nur den SHA-256 des Tokens. Ablauf nach 30 Tagen ohne Aktivität, die Verlängerung wird höchstens stündlich geschrieben. Passwortwechsel beendet alle anderen Sitzungen des Kontos.
  - **Sitzungsliste:** Jede Sitzung hat zusätzlich eine zufällige, nicht geheime `id` (8 Bytes hex), über die die Web-UI sie anzeigt und beendet; der Token-Hash verlässt die Datenbank nie. Gespeichert werden außerdem User-Agent (höchstens 512 Bytes) und IP beim Anmelden – hinter einem Proxy auf demselben Host (Verbindung von Loopback) der letzte Eintrag von `X-Forwarded-For`. Beides dient nur der Anzeige.
  - **Konten in der Web-UI** (Einstellungen): Konten anlegen, löschen und deren Passwort neu setzen. Alle drei verlangen das eigene Passwort (ein falsches zählt als Fehlversuch wie beim Login), damit ein erbeutetes Sitzungs-Cookie allein weder ein dauerhaftes Konto verschafft noch die anderen Konten löschen kann. Löschen läuft deshalb über `POST …/delete` mit JSON-Body statt `DELETE` (ein Body bei `DELETE` ist nicht festgelegt und wird von manchen Proxies verworfen). Das eigene Konto lässt sich dort nicht löschen, das letzte nie; ein neu gesetztes Passwort beendet alle Sitzungen des Kontos.
  - **Erstes Konto:** Solange es keines gibt, schreibt das Basecamp einen Einrichtungscode (`XXXX-XXXX`) ins Log; die Web-UI verlangt ihn für die Einrichtung. Wer die UI zuerst erreicht, kann sie so nicht übernehmen. Alternativ `fybasecamp user add <name>`.
  - **CLI:** `fybasecamp user add|passwd|remove|list` arbeitet direkt auf der Datenbank, auch während das Basecamp läuft. Passwörter kommen verdeckt aus dem Terminal oder als erste Zeile von stdin.
  - **Schutz:** Ändernde Anfragen nur von derselben Origin (`Sec-Fetch-Site`, sonst `Origin` gegen `Host`). Höchstens 10 Fehlversuche (Login, Einrichtungscode, aktuelles Passwort) je IP bzw. IPv6-/64 in 15 min, danach 429 mit `Retry-After`. Unbekannte Benutzernamen kosten dieselbe Zeit wie falsche Passwörter. Alle Antworten tragen `X-Frame-Options: DENY`, `frame-ancestors 'none'`, `nosniff` und `Referrer-Policy: same-origin`.
  - Ohne Login erreichbar: `auth/session|login|setup|logout`, die Installer-Dateien und die statische Web-UI.
- **HTTPS** (`crates/basecamp/src/tls.rs`): Standardmäßig HTTP auf `127.0.0.1`. Für Zugriff von außen entweder ein Reverse-Proxy mit HTTPS (README) oder eingebautes HTTPS über tokio-rustls (ring, TLS 1.2/1.3, ALPN `http/1.1`); lauscht es ohne HTTPS auf einer anderen Adresse, warnt es beim Start.
  - **Zertifikat:** `tls_cert` (PEM-Kette, z. B. certbots `fullchain.pem`) + `tls_key`, oder `tls_self_signed = true` – dann entsteht beim ersten Start `data_dir/web-cert.pem` + `web-key.pem` (rcgen über `fy-tls`, getrennt von der Scout-Identität `cert.pem`) für `localhost`, den Rechnernamen, Loopback und die `listen`-Adresse. Browser warnen dabei; Log und Installer zeigen den Fingerprint zum Abgleich.
  - **Neu laden:** Alle 30 s (und auf SIGHUP) werden beide Dateien gelesen; bei geändertem Inhalt wird das Paar geparst, auf Zusammengehörigkeit geprüft und über einen eigenen `ResolvesServerCert` getauscht. Unvollständige oder unpassende Paare (certbot ersetzt die Dateien nacheinander) lassen das bisherige aktiv und erscheinen einmal als Warnung.
  - **Verbindungen:** Handshakes laufen je Verbindung in eigenen Tasks und zählen zum Verbindungslimit (siehe Web-Server: 10 s Handshake, danach dieselben Fristen wie bei HTTP). Beginnt eine Verbindung nicht mit einem TLS-Record, antwortet das Basecamp mit `301` auf `https://<Host><Pfad>`.
  - **Header:** Mit eingebautem HTTPS `Strict-Transport-Security: max-age=31536000` auf allen Antworten; das Cookie ist immer `Secure`.
  - **Healthcheck:** `fybasecamp healthcheck` spricht dann TLS (rustls, synchron) und akzeptiert jedes Zertifikat – das Zertifikat lautet auf den öffentlichen Namen, geprüft wird nur, ob das Basecamp antwortet.
  - Später denkbar: ACME direkt im Basecamp (`rustls-acme`) und OIDC.
- **Auslieferung:** als systemd-Dienst oder Docker-Image, beides aus demselben `Dockerfile`.
  - **Release-Archiv** `fymonitoring-b<N>-linux-<arch>.tar.gz` (x86_64, aarch64): Basecamp, `install.sh` (`packaging/install-basecamp.sh`), Unit, Default-Config und die Scout-Binaries aller Architekturen. Installation ohne Internet; erneutes Ausführen aktualisiert, `--uninstall [--purge]` entfernt.
  - **Layout:** `/opt/fybasecamp/{fybasecamp,scout/<target>/fyscout}` (root-eigen, Binary wird per Umbenennen ersetzt), Link `/usr/local/bin/fybasecamp`, `/etc/fybasecamp/basecamp.toml` (`0640 root:fybasecamp`, nur beim ersten Mal angelegt), `/var/lib/fybasecamp` als `StateDirectory`.
  - **Unit** `packaging/fybasecamp.service`: Systembenutzer, `UMask=0077`, keine Capabilities, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp/Devices`, `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`, `MemoryDenyWriteExecute`, `SystemCallFilter=@system-service ~@privileged ~@resources`.
  - **Docker-Image** auf `distroless/static` als `nonroot`, Volume `/data`, Scout-Binaries unter `/usr/share/fybasecamp/scout`, `HEALTHCHECK` per `fybasecamp healthcheck` (eigener Mini-HTTP-Check, das Image hat weder Shell noch curl). `compose.yaml` als Beispiel.
  - **CLI auf dem Server:** ohne `--config` gelten `$FYBASECAMP_CONFIG`, `./basecamp.toml`, `/etc/fybasecamp/basecamp.toml`. Von root angelegte Dateien im Datenverzeichnis (Datenbank, Zertifikat) bekommen dessen Besitzer, damit `sudo fybasecamp user add` den Dienst nicht aussperrt.

### Konfiguration
`basecamp.toml` im Arbeitsverzeichnis oder `--config <pfad>`; fehlt die Datei, gelten die Defaults. Vorlage: `packaging/basecamp.toml` (`listen`, `data_dir`, `poll_interval_secs`, `retention_days`, `retention_minute_days`, `retention_hour_days`, `scout_dir`, `tls_cert`/`tls_key` oder `tls_self_signed`, `auto_update_scouts`). `retention_days` galt früher für alle Messwerte und gilt jetzt für die Rohwerte; ältere Konfigurationen bleiben gültig.

### REST-API (Web-UI → Basecamp)
```
GET    /api/v1/auth/session          → {"user": {"name"} | null, "setup_required"}   (ohne Login)
POST   /api/v1/auth/login            {"username", "password"} → setzt das Sitzungs-Cookie; 401 / 429
POST   /api/v1/auth/setup            {"code", "username", "password"} → erstes Konto; 403 / 409
POST   /api/v1/auth/logout           → 204, löscht die Sitzung
POST   /api/v1/auth/password         {"current", "new"} → 204; beendet andere Sitzungen; 403 bei falschem Passwort
GET    /api/v1/auth/sessions         → eigene gültige Sitzungen [{"id", "created_ms", "last_seen_ms", "expires_ms", "user_agent", "ip", "current"}]
DELETE /api/v1/auth/sessions         → beendet alle anderen Sitzungen des Kontos; {"ended": n}
DELETE /api/v1/auth/sessions/{id}    → beendet eine eigene Sitzung (204; die aktuelle wie Abmelden); 404
GET    /api/v1/users                 → [{"name", "created_ms", "password_changed_ms", "sessions", "last_seen_ms", "current"}]
POST   /api/v1/users                 {"name", "password", "current"} → 201; 403 eigenes Passwort falsch, 409 Name vergeben
POST   /api/v1/users/{name}/delete   {"current"} → 204; 403 eigenes Passwort falsch, 409 für das eigene oder letzte Konto
POST   /api/v1/users/{name}/password {"password", "current"} → 204; beendet alle Sitzungen des Kontos; 400 für das eigene
GET    /api/v1/basecamp              → Build, Protokoll, Fingerprint, Abfragetakt, verfügbare Scout-Targets,
                                       signierte Scout-Builds (scout_releases, latest_scout_build), auto_update_scouts
GET    /api/v1/basecamp/config       → Werte aus basecamp.toml (Pfad, listen, data_dir, scout_dir, Abfragetakt, Aufbewahrung), Datenbankgröße, bekannte Targets
GET    /api/v1/scouts                → alle Scouts mit letztem Messwert und Disks
POST   /api/v1/scouts                {"address", "fingerprint"?, "name"?, "tags"?} → 201 / 409
GET    /api/v1/scouts/{id}
PATCH  /api/v1/scouts/{id}           {"address"?, "name"?, "tags"?, "fingerprint"?}  (name/fingerprint: null setzt zurück)
DELETE /api/v1/scouts/{id}           → Scout samt Messwerten löschen
POST   /api/v1/scouts/{id}/poll      → sofort abfragen statt die Wartezeit nach Fehlern abzuwarten (202)
POST   /api/v1/scouts/{id}/update    → neuesten signierten Build einspielen; antwortet mit dem Scout, sobald er
                                       installiert hat (dann Neustart); 409 nicht möglich/läuft schon, 502 Scout lehnt ab
GET    /api/v1/series?from&to&step&scout
       → {"t": [s…], "step_ms", "source", "scouts": {"<id>": {"cpu", "mem", "swap", "load1", "net_rx", "net_tx",
          "disks"?, "cpu_max"?, "mem_max"?}}}
GET    /api/v1/alerts?state&scout&rule&from&to&limit
       → Alarme, laufende zuerst; state = active|ended|all (Default all), limit Default 100, max. 1000
POST   /api/v1/alerts/{id}/ack       → bestätigt einen laufenden Alarm (merkt sich das Konto); 409 wenn beendet
DELETE /api/v1/alerts/{id}/ack       → Bestätigung zurücknehmen
GET    /api/v1/alert-rules           → Regeln mit Anzahl laufender Alarme ("active")
POST   /api/v1/alert-rules           {"name", "metric", "mount"?, "error_kind"?, "comparison"?, "threshold"?, "duration_min"?,
                                      "scope": "all"|"tag"|"scout", "tag"?, "scout_id"?, "severity"?, "enabled"?, "notify"?} → 201
PATCH  /api/v1/alert-rules/{id}      dieselben Felder, alle optional
DELETE /api/v1/alert-rules/{id}      → 204; laufende Alarme der Regel enden
GET    /api/v1/alert-channels        → Kanäle mit "url_masked" und "has_token", ohne URL und Token im Klartext
POST   /api/v1/alert-channels        {"name", "kind": "webhook"|"ntfy"|"discord"|"slack"|"gotify", "url", "token"?, "enabled"?, "min_severity"?} → 201
PATCH  /api/v1/alert-channels/{id}   dieselben Felder außer "kind"; leere bzw. fehlende "url" behält die alte, "token": null entfernt das Token.
                                      Bei geänderter "url" muss "token" mitkommen (neu oder null), sonst 400 – das
                                      gespeicherte Token geht nie an eine andere URL.
DELETE /api/v1/alert-channels/{id}   → 204
POST   /api/v1/alert-channels/test   {"id"?, "kind"?, "url"?, "token"?} → Testnachricht (ein Versuch); 204 oder 502 mit Fehlertext.
                                      Mit "id" gelten die gespeicherten Werte, soweit nicht überschrieben; das gespeicherte
                                      Token nur, solange die URL gleich bleibt (sonst 400 wie bei PATCH).
```
Jeder Scout trägt `update`: `available_build` (neuerer Build für sein Target), `blocker` (`read_only`, `disabled`, `no_key`, `key_mismatch`), Stand des letzten Updates (`state` = `running` | `sent` | `done` | `failed`, `target_build`, `error`, `changed_ms`) und `failed_build` (vom Scout zurückgerollt). Alle Endpunkte außer den ersten vier verlangen eine Sitzung (sonst 401). Zeiten in Unix-Millisekunden (`t` in Sekunden, wie uPlot es erwartet). Ohne `step` wählt der Server ~600 Punkte. `disks` (Belegung je Mountpoint in %) sowie `cpu_max`/`mem_max` (Höchstwerte je Fenster) kommen nur mit, wenn `scout` gesetzt ist — die Übersicht braucht sie nicht. `source` nennt die Quelle (`raw`, `1m`, `10m`, `1h`), `step_ms` die tatsächliche Fensterbreite. Fehler kommen als `{"error": "…"}`.

## Alarme

Regeln, Auswertung und Benachrichtigungen liegen im Modul `crates/basecamp/src/alerts/` (`mod.rs` Typen und Task, `store.rs` Schema und SQL, `eval.rs` Auswertung, `notify.rs` Nachrichten und Versand, `http.rs` HTTP-Client, `api.rs` Endpunkte).

- **Tabellen** (Migration 3; IDs mit `AUTOINCREMENT`, damit gelöschte Regeln, Kanäle und Alarme ihre IDs nicht weitergeben):
  - `alert_rules`: Name, Metrik (`cpu`, `mem`, `swap`, `disk`, `load` je Kern, `offline`, `error`), optional Mountpoint (Disk) bzw. Fehlerart (`any`, `certificate`, `protocol`), Vergleich `above`/`below`, Schwelle, Dauer in Minuten, Geltungsbereich (alle Scouts, Tag oder ein Scout), Schwere `warning`/`critical`, `enabled`, `notify`.
  - `alert_channels`: Name, Dienst, URL, optional Token, `enabled`, Mindest-Schwere sowie Zeitpunkt der letzten Zustellung und des letzten Fehlers.
  - `alert_events`: ein Alarm je Regel, Scout und Subjekt (Mountpoint bei Disk-Regeln) mit Beginn, Auslösezeit, Ende samt Grund (`resolved`, `rule_changed`, `rule_disabled`, `rule_deleted`, `out_of_scope`, `vanished`), aktuellem Wert, Spitze, Detail und Bestätigung. Regelname, Metrik, Schwelle usw. werden mitkopiert, damit der Verlauf nach Änderungen an der Regel lesbar bleibt. Beendete Alarme werden nach 90 Tagen gelöscht.
  - Voreingestellt: „Scout offline“ (5 min), „Zertifikat des Scouts geändert“, „Disk fast voll“ (> 90 %), „CPU dauerhaft hoch“ und „RAM dauerhaft hoch“ (> 90 % seit 10 min).
- **Auswertung:** ein Task im Takt des Pollers (5–30 s). Jeder Durchlauf läuft in einer Transaktion auf dem Schreib-Handle und liest je Regel und Scout die Messwerte ab einem Cursor, also nach **Zeitstempel der Messung**, nicht nach Eingangszeit. Liefert ein Scout nach einem Ausfall gepufferte Werte nach, wird der Zeitraum nachträglich korrekt bewertet; Alarme, die in diesem Rückstand ausgelöst und wieder behoben wurden, landen nur im Verlauf und lösen keine Benachrichtigung aus. Scheitert ein Durchlauf (Schritt oder Commit), rollt die Transaktion zurück, die Zustände im Speicher werden verworfen und im nächsten Durchlauf wie nach einem Neustart aus der Datenbank neu aufgebaut; Benachrichtigungen gibt es nur nach erfolgreichem Commit.
  - **Zustände:** *ok* → *pending* (Schwelle überschritten, Dauer läuft) → *firing* (Dauer erreicht, Ereignis wird angelegt) → *resolved*. Eine Lücke von mehr als 5 min zwischen zwei Messwerten setzt *pending* zurück.
  - **Hysterese:** behoben erst, wenn der Wert um 5 Prozentpunkte (CPU, RAM, Swap), 2 Prozentpunkte (Disk) bzw. 10 % der Schwelle (Load) unter der Schwelle liegt, und zwar für die halbe Regeldauer, mindestens 1 und höchstens 5 Minuten. So flattern Alarme nicht.
  - **Offline:** gemessen an `last_contact` (Uhr des Basecamps), mindestens drei Abfrageintervalle; nach einem Neustart des Basecamps beginnt die Frist für neue Alarme neu. Ein beim Neustart laufender Offline-Alarm wird übernommen und zählt weiter ab dem letzten Kontakt – er endet erst, wenn der Scout sich wieder meldet. **Fehler** (z. B. geändertes Zertifikat) kommen aus `last_error` des Pollers.
  - Ändern sich Metrik, Schwelle, Dauer oder Geltungsbereich einer Regel, werden ihre laufenden Alarme beendet und neu bewertet; Name, Schwere und Benachrichtigen lassen sie unberührt.
- **Benachrichtigungen:** beim Auslösen und beim Beheben an alle aktiven Kanäle, deren Mindest-Schwere der Alarm erreicht (sofern die Regel `notify` hat). Dienste:
  - **Webhook:** `POST` mit JSON `{"event": "firing"|"resolved"|"test", "severity", "title", "message", "alert": {…}, "source": "fymonitoring"}`, optional `Authorization: Bearer <token>`.
  - **ntfy:** JSON an den Server (`topic` aus der URL), Priorität nach Schwere, optional Bearer-Token.
  - **Discord** (Webhook mit Embed) und **Slack** (Incoming Webhook mit farbigem Anhang).
  - **Gotify:** `{server}/message` mit App-Token im Header `X-Gotify-Key`.
  - Versand in einer Warteschlange im Speicher, höchstens 4 parallel, je 10 s Verbindungs- und 15 s Antwort-Timeout. Bei Netzfehlern, 408, 429 und 5xx bis zu drei Wiederholungen nach 10 s, 1 min und 5 min; andere Fehler gelten als endgültig. Ergebnis und Fehlertext (ohne URL-Pfad und Token) stehen am Kanal.
  - **Reihenfolge je Alarm und Kanal:** „Behoben“ kommt nie vor „Ausgelöst“ an. Wird der Alarm behoben, bevor die Auslöse-Meldung einen Versuch gestartet hat, entfallen beide. Läuft sie schon (Versuch unterwegs oder Wartezeit vor der nächsten Wiederholung), gibt es keine weiteren Wiederholungen; „Behoben“ folgt, sobald der laufende Versuch abgeschlossen ist.
  - **TLS:** rustls (ring) mit den Wurzelzertifikaten aus `webpki-roots`; das Basecamp hängt nicht vom Zertifikatsspeicher des Systems ab (wichtig für das distroless-Image).
  - **Geheimnisse:** URLs und Tokens verlassen das Basecamp nur zum Versand. Die API zeigt URLs gekürzt (`https://host/…a7f2`) und Tokens gar nicht (`has_token`); Logs nennen nur den Kanalnamen und den Host. Das gespeicherte Token geht nur an die gespeicherte URL: Wer die URL ändert oder an eine andere URL testet, muss das Token neu eingeben oder entfernen.
  - Nur `http`/`https`-URLs ohne Zugangsdaten in der URL. Ziele im internen Netz sind erlaubt (z. B. Home Assistant) — jedes Konto kann damit Anfragen vom Basecamp aus auslösen.

## Web-UI

- React + TypeScript + Vite als SPA (kein SSR nötig — sie liegt hinter einem Login und wird vom Basecamp ausgeliefert).
- Tailwind CSS v4; alle Farben als CSS-Variablen mit Hell- und Dunkel-Wert (siehe `DESIGN.md`, Quelle `web/src/styles.css`). Theme: Auto/Hell/Dunkel.
- **uPlot** für Zeitreihen (~50 KB, flüssig bei 100 000+ Punkten); Sparklines ebenfalls uPlot, Gauges/Balken als eigenes SVG/CSS statt großer Chart-Bibliothek.
- Daten kommen über `web/src/data/api.ts` aus der REST-API und werden im Abfragetakt des Basecamps nachgeladen (`usePolling` → `useFleet`/`useScoutDetail`, pausiert in Hintergrund-Tabs). Die Fensterbreite der Zeitreihe ist mindestens 1,5 Messintervalle, damit keine Lücken entstehen. Ist kein Basecamp erreichbar (z. B. `npm run dev` ohne Backend) oder steht `?demo` in der URL, zeigt die UI Demo-Daten.
- Routing: eigener Mini-Router (`web/src/router.tsx`, History-API) für `/` (Übersicht), `/scouts` (Tabelle) und `/scouts/{id}` (Details); das Basecamp liefert für unbekannte Pfade `index.html` aus. Zeiträume: 15 Min, 1 Std, 6 Std, 24 Std, 7 Tage, 30 Tage, 90 Tage, 1 Jahr — die Auswahl gilt seitenübergreifend; auf dem Handy abgekürzt (15m … 7T, 30T, 90T, 1J). Ab 24 Stunden zeigt der CPU-Chart der Detailseite zusätzlich die Spitzen je Fenster als blasse Linie.
  - **Rahmen** (`AppShell`): Seitenleiste mit allen Scouts, Einstellungen, Alarmregeln und „Scout hinzufügen“ als Dialoge, Profil und Alertbox als native Popover – alles ohne eigene Route, geöffnet über `useShell()` bzw. `popoverTarget` (`web/src/shell.ts`). Unter `lg` ist die Seitenleiste selbst ein Popover, daher bleiben Profil und Alertbox darin verschachtelt offen.
  - **Daten:** `FleetProvider` lädt den aktuellen Stand aller Scouts (letzte 15 Minuten) einmal für Seitenleiste, Kennzahlen, Tabelle und Status der Detailseite; nur Kurven hängen am gewählten Zeitraum. So zeigt auch die Jahresansicht aktuelle Werte statt eines Tagesmittels.
  - Filter und Sortierung der Scout-Tabelle stehen in der Query, z. B. `/scouts?status=warning&tags=prod,db&q=web&sort=cpu&dir=desc` (`sort`: `name|status|cpu|mem|disk|load|version|seen`; Defaults fehlen). Änderungen ersetzen den History-Eintrag, damit „Zurück“ nicht jede Filteränderung durchläuft, die Ansicht aber Neuladen und Zurück übersteht.
  - Das Ziel des Zurück-Links einer Detailseite liegt im History-Eintrag (`history.state.back`): von der Tabelle „Scouts“ samt Filtern, sonst „Übersicht“.
- Dialoge mit dem nativen `<dialog>` (Fokusfalle, Escape, Top-Layer gratis). Erst wenn Filterzustand in der URL, Caching über Seiten hinweg oder sortierbare Großtabellen nötig werden, lohnen TanStack Router/Query/Table.
- Schriften selbst gehostet (`@fontsource-variable/inter`, `…/jetbrains-mono`), da das Basecamp evtl. ohne Internet läuft.
- **PWA:** `web/public/manifest.webmanifest` (Standalone, Farben aus den `bg`-Tokens, PNG-Icons 192/512 und maskierbar, erzeugt aus `assets/app-icon.svg` bzw. `app-icon-maskable.svg` – dieselbe Puls-Linie wie Favicon und Logo in der Navigation), `theme-color` für Hell und Dunkel (bei manuell gewähltem Theme setzt `theme.tsx` beide auf das aktive), `apple-touch-icon`. Ohne Service Worker – das Dashboard ist live, Offline-Caching brächte nur veraltete Werte; aktuelle Browser installieren auch ohne. Manifest und Icons sind wie alle statischen Dateien ohne Login abrufbar. Installieren setzt HTTPS mit gültigem Zertifikat voraus (außer `localhost`).

## Versionierung

- **Build-Nummer** je Komponente als einzige Quelle der Wahrheit, z. B. `fyscout b57`, `fybasecamp b132`. Gesetzt über die Umgebungsvariable `FY_BUILD` beim Build (CI zählt hoch, lokal Default `0`), per `build.rs` als Konstante einkompiliert (`fy_protocol::Build`). Update-Entscheidung = einfacher Vergleich „größer als“.
- **Protokollversion** `fy_protocol::PROTOCOL_VERSION` — steigt nur bei inkompatiblen API-Änderungen. Das Basecamp unterstützt einen Bereich; Scouts außerhalb davon werden als „Update nötig“ angezeigt.
- **Warum kein SemVer:** Für Auto-Updates zählt nur „neuer?“ — eine ganze Zahl ist dafür eindeutig; die Kompatibilität steckt in der Protokollversion statt im Versionsstring.
- Release-Tags: `b57` – ein Release enthält Basecamp und Scouts mit derselben Build-Nummer (CI, siehe unten).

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
7. **Austausch:** `fyscout` wird als `fyscout.prev` verlinkt, `fyscout.pending` vermerkt Build und Startversuche, dann wird `fyscout.new` atomar in `fyscout` umbenannt – es gibt keinen Moment ohne Binary. Scheitert das Umbenennen, entfernt der Scout `fyscout.pending` wieder und läuft mit dem bisherigen Build weiter; sonst wären weitere Updates bis zum nächsten Neustart blockiert. Der Scout antwortet und beendet sich, systemd startet den neuen Build (`Restart=always`).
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

`[FY_SIGNING_KEY=<datei>] scripts/build-release.sh <N> [--image]` baut alles per Docker: Web-UI (node), dann mit `cargo-zigbuild` (gepinntes Image `ghcr.io/rust-cross/cargo-zigbuild`) den Scout für x86_64/aarch64/armv7 und das Basecamp für x86_64/aarch64 als statische musl-Binaries – auf der Build-Plattform, ohne QEMU. Ergebnis in `dist/b<N>/` samt `SHA256SUMS` und – mit Schlüssel – den Signaturen der Scouts; Cargo-Registry und `target/` liegen in BuildKit-Caches. Für schnelle Tests baut `scripts/build-scout.sh` nur den Scout für x86_64 (Alpine).

**CI** (`.github/workflows/ci.yml`, GitHub Actions):
- Bei Push und Pull Request: `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace` (Rust stable, Cache über `Swatinem/rust-cache`) sowie in `web/` `npm ci`, Prettier-Prüfung, `tsc -b` und `npm run build`.
- Bei einem Tag `b<N>` (z. B. `b57`) oder manuell („Run workflow“ mit Build-Nummer): nach erfolgreichen Prüfungen dasselbe `Dockerfile` wie `scripts/build-release.sh` (Stufe `artifacts`, `FY_BUILD=<N>`), danach ein GitHub-Release `b<N>` mit den Archiven und `SHA256SUMS`. Das Basecamp-Image geht per buildx für `linux/amd64` und `linux/arm64` nach `ghcr.io/<owner>/fymonitoring-basecamp:b<N>` und `:latest` (beim manuellen Start abschaltbar); die Rust-Stufe läuft dabei nur einmal auf der Build-Plattform.
- Ist das Repository-Secret `FY_SIGNING_KEY` gesetzt (Inhalt der Schlüsseldatei von `fysign keygen`), läuft der Build wie `FY_SIGNING_KEY=… scripts/build-release.sh`: Public Key als Build-Arg `FY_UPDATE_PUBKEY`, Schlüssel als BuildKit-Secret `fy_signing_key`. Ohne Secret entstehen Scouts ohne Remote-Updates.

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
- [x] Basecamp: Zertifikat, Scout-Verwaltung mit Pinning, Poller, Speicher, REST-API, eingebettete Web-UI
- [x] Web-UI an die echte API angebunden (Demo-Daten als Fallback)
- [x] Basecamp: Login mit Konten, Sitzungen, Einrichtungscode und CLI (`fybasecamp user`)
- [x] Basecamp: systemd-Dienst mit Installer, Docker-Image, Release-Build für alle Architekturen
- [x] Basecamp: Rollups (Minute, zehn Minuten, Stunde) für Zeiträume bis ein Jahr
- [x] Basecamp: eingebautes HTTPS (eigenes oder selbstsigniertes Zertifikat, Neuladen ohne Neustart)
- [x] Web-UI: „Scout hinzufügen“-Dialog mit Install-Einzeiler und Verbindungsprüfung
- [x] Web-UI: Scout-Detailseite (CPU, RAM/Swap, Load, Netz, Disks im Verlauf), Bearbeiten und Entfernen
- [x] Web-UI: Scout-Verwaltung mit Filtern in der URL, Einstellungen mit Konten und Sitzungen
- [x] Web-UI: installierbar als PWA
- [x] Alarme: Regeln, Auswertung mit Hysterese, Benachrichtigungen (Webhook, ntfy, Discord, Slack, Gotify)
- [x] Remote-Updates der Scouts: signierte Builds, Nur-Lesen-Sperre, automatischer Rollback, optional automatisch
- [x] CI: Prüfungen bei jedem Push, Releases mit Build-Nummern per Tag (GitHub Actions)
- [x] Integrationstest aller Funktionen unter echtem systemd (Update von b7, Migration, Rollups, Alarme, Scout-Update, HTTPS)
- [ ] Installation auf einem echten Server (VM/Hardware) testen
- [ ] CI-Workflow auf GitHub einmal laufen lassen (lokal nur mit actionlint geprüft)
- [ ] Ideen: E-Mail-Benachrichtigungen (SMTP), Link zum Basecamp in Benachrichtigungen (öffentliche URL in der Config), Signaturprüfung schon bei der Erstinstallation eines Scouts
