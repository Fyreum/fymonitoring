# DESIGN.md — FyMonitoring (Basecamp-Web-UI)

Design-Referenz für das Basecamp. Ausgangspunkt waren das Dark-Theme von expo.dev (ruhig, präzise, entwicklerfokussiert) und die Dashboards in `inspiration/`. Diese Datei ist die verbindliche Version **für diese App** und weicht bewusst ab, wo eine Marketing-Website und ein Monitoring-Dashboard Unterschiedliches brauchen.

- **Übernommen:** kühl-neutrale Slate-Flächen, Tiefe über Helligkeitsstufen statt Schatten, Weiß (bzw. im Light Mode Fast-Schwarz) als Primärakzent, Pills, Mono-Eyebrows.
- **Angepasst:** kleinere Radien und Abstände (Dashboards sind dicht), Light Mode ergänzt, Status- und Diagrammfarben ergänzt, Marketing-Komponenten (Hero, Footer, Akkordeon, Trust-Leiste) entfernt, Dashboard-Komponenten ergänzt.

Die Tokens leben im Code in `web/src/styles.css` — bei Abweichungen gilt der Code, diese Datei wird nachgezogen.

---

## 1. Prinzipien

- **Daten zuerst.** Zahlen und Kurven sind die Hauptdarsteller, die UI tritt zurück.
- **Farbe bedeutet etwas.** Standard ist neutral. Farbe nur für Status, Interaktion und Datenserien.
- **Ruhig.** Keine Verläufe in Bedienelementen, keine harten Schatten. Ebenen entstehen über Helligkeit: `bg → surface → surface-raised → surface-hover`.
- **Hell und Dunkel gleichwertig.** Jede Farbe ist ein Token mit zwei Werten; nie Hex-Werte direkt in Komponenten.

---

## 2. Farben

### 2.1 Neutrale (Radix Slate)

| Token | Dark | Light | Verwendung |
|---|---|---|---|
| `bg` | `#111113` | `#F9F9FB` | Seitenhintergrund, Navigation |
| `surface` | `#18191B` | `#FFFFFF` | Karten, Panels |
| `surface-raised` | `#212225` | `#F0F0F3` | Kacheln in Karten, sekundäre Buttons, Chips, Segment-Container, Balken-Track |
| `surface-hover` | `#272A2D` | `#E8E8EC` | Hover/Pressed, aktive Tabellenzeile |
| `surface-sunken` | `#0D0E10` | `#F9F9FB` | Eingabefelder, Code/Logs |
| `border` | `#2E3135` | `#E0E1E6` | Haarlinien, Trennlinien, Gitterlinien in Charts |
| `border-strong` | `#363A3F` | `#D9D9E0` | Outline-Buttons, Fokus-Vorstufe |
| `fg` | `#EDEEF0` | `#1C2024` | Headlines, Zahlen, wichtige Labels |
| `fg-secondary` | `#B0B4BA` | `#60646C` | Fließtext, Nav-Links, Tabelleninhalt |
| `fg-muted` | `#696E77` | `#8B8D98` | Achsen, Platzhalter, Nebensächliches (nur ≈ 3.5:1 — nie für Essentielles) |
| `primary` | `#FFFFFF` | `#1C2024` | Primärbutton, aktives Segment |
| `on-primary` | `#111113` | `#FFFFFF` | Text auf `primary` |

### 2.2 Akzent und Status

| Token | Dark | Light | Verwendung |
|---|---|---|---|
| `accent` | `#0090FF` | `#0090FF` | Fokus-Ring, ausgewählte Elemente, Links-Icons |
| `link` | `#70B8FF` | `#0D74CE` | Textlinks |
| `success` / `success-fg` | `#30A46C` / `#3DD68C` | `#30A46C` / `#218358` | Online, OK |
| `warning` / `warning-fg` | `#FFC53D` / `#FFCA16` | `#FFC53D` / `#AB6400` | Erhöhte Last, Update verfügbar |
| `danger` / `danger-fg` | `#E5484D` / `#FF9592` | `#E5484D` / `#CE2C31` | Kritisch, Fehler |
| Offline | `fg-muted` | `fg-muted` | Scout nicht erreichbar |

- Basisfarbe (`success`, …) für Punkte, Balken, Linien; `*-fg` für Text.
- Status-Badge: Pill, Hintergrund = Basisfarbe mit 14 % Deckkraft, Punkt in Basisfarbe, Text in `*-fg`.
- **Schwellenwerte** (Default, später konfigurierbar): CPU/RAM ≥ 75 % Warnung, ≥ 90 % kritisch; Disk ≥ 85 % Warnung, ≥ 95 % kritisch.

### 2.3 Diagrammfarben

Feste Zuordnung je Metrik, damit eine Farbe überall dasselbe bedeutet:

| Token | Dark | Light | Metrik |
|---|---|---|---|
| `chart-cpu` | `#0090FF` | `#0090FF` | CPU |
| `chart-memory` | `#8E7CF0` | `#6E56CF` | RAM |
| `chart-disk` | `#F76B15` | `#EF5F00` | Disk |
| `chart-net` | `#12A594` | `#12A594` | Netzwerk |

Vergleicht ein Chart mehrere Scouts, gilt die kategoriale Reihenfolge `chart-1 … chart-6` (Blau, Violett, Teal, Orange, Pink, Cyan). Mehr als sechs Serien → Top-N plus „Andere“ oder Small Multiples, nie mehr Farben.

Regeln: Linien 1.5 px; Flächen als Verlauf von 28 % → 0 % der Serienfarbe; nur horizontale Gitterlinien in `border`; Achsenbeschriftung Mono 11 px in `fg-muted`; Schwellenwerte als gestrichelte Linie in `warning`/`danger`.

---

## 3. Typografie

- Sans: **Inter** (`"Inter Variable", -apple-system, system-ui, sans-serif`)
- Mono: **JetBrains Mono** (`"JetBrains Mono Variable", ui-monospace, monospace`)
- Beide selbst gehostet (`@fontsource-variable/*`) — das Basecamp läuft evtl. ohne Internetzugang.

| Rolle | Größe / Zeilenhöhe | Gewicht | Tracking | Farbe |
|---|---|---|---|---|
| Seitentitel (H1) | 24–28 / 1.2 | 600 | −0.02em | `fg` |
| Kartentitel | 15–16 / 1.4 | 600 | −0.01em | `fg` |
| KPI-Zahl | 28–32 / 1.1 | 600 | −0.02em | `fg`, `tabular-nums` |
| Body | 14 / 1.5 | 400 | 0 | `fg-secondary` |
| Klein / Meta | 12–13 / 1.4 | 400–500 | 0 | `fg-secondary` / `fg-muted` |
| Eyebrow (Mono, VERSALIEN) | 11 / 1.2 | 500 | +0.08em | `fg-muted` |
| Technische Werte (Mono) | 12–13 | 400 | 0 | `fg-secondary` |

- Zahlen immer mit `tabular-nums`, damit Spalten und Live-Werte nicht springen.
- Hostnamen, IPs, Versionen (`b57`), Fingerprints und Zeitstempel in Mono.
- Nur drei Gewichte: 400, 500, 600.

---

## 4. Layout, Abstand, Radien, Tiefe

- **Raster:** 4 px — `4 · 8 · 12 · 16 · 20 · 24 · 32 · 48`
- **Karten-Innenabstand:** 20 px (mobil 16 px)
- **Abstand zwischen Karten:** 16 px (mobil 12 px)
- **Seitenrand:** 16 px mobil · 24 px Tablet · 32 px Desktop; Inhaltsbreite bis 1440 px
- **Grid:** KPI-Zeile 4 Spalten (Desktop) → 2 (Tablet/mobil). Haupt-Charts ⅔ + ⅓, auf Mobil gestapelt.

| Token | Wert | Wo |
|---|---|---|
| `radius-pill` | 999 px | Buttons, Badges, Chips, Segment-Controls, Suchfeld |
| `radius-card` | 20 px | Karten, Panels |
| `radius-tile` | 14 px | Kacheln in Karten, Icon-Kacheln, Dialoge auf Mobil |
| `radius-sm` | 8 px | Tabellenzeilen, Tooltips, Inline-Code |

**Tiefe:** Keine Schatten auf Karten. Ausnahme Overlays (Popover, Dialog, Tooltip): im Dark Mode `surface-raised` + 1 px `border`, im Light Mode zusätzlich `0 8px 24px rgb(0 0 0 / 0.08)`.

---

## 5. Komponenten

### Navigation
Seitenleiste links, keine Top-Navigation.
- **Aufbau (272 px, `bg`, 1 px `border` rechts):** Kopf (56 px) mit Einklappen-Icon, Logo-Kachel (28 px, `primary`, Radius 9) und Wortmarke; „Übersicht“ als Zeile (36 px, aktiv `surface-raised`); Suchfeld, daneben Icon-Buttons „Alle Scouts als Tabelle“ und „Scout hinzufügen“; darunter scrollend die Scouts als Karten; Fußzeile mit Icon-Buttons (36 px, rund) für Einstellungen und Profil links, „5/6 online“ in Mono und Glocke rechts.
- **Scout-Karte:** `surface`, Radius `tile`, 6 px Abstand. Statuspunkt, Name, Update-Icon in `warning-fg`, rechts der Status als Text (bei „Online“ nur für Screenreader); Hostname in Mono; CPU, RAM und vollste Disk als Mini-Anzeige (11 px, Balken 4 px, Farbe je Schwellenwert). Offline steht statt der Werte „Zuletzt erreicht vor …“. Aktiv `surface-raised` mit `border-strong` und `aria-current="page"`. Sortiert nach Name, damit nichts springt.
- **Unter `lg`:** dieselbe Leiste als Schublade (natives Popover, max. 300 px, Backdrop Schwarz 55 %), geöffnet über eine Kopfzeile (56 px) mit Menü-Icon, Logo und Glocke. Eingeklappt auf dem Desktop erscheint dieselbe Kopfzeile; der Zustand liegt in `localStorage` (`fy-sidebar-collapsed`).
- **Umbrüche der Inhalte** richten sich nach der Breite neben der Leiste: Container-Queries (`@2xl`, `@4xl`, `@6xl`) statt Viewport-Breakpoints.

### Übersicht
Dashboard, komprimiert: vier KPI-Kacheln, Verlauf je Scout (⅔) neben „Aktive Alarme“ (⅓, höchstens vier, „Alle Alarme“ öffnet die Alertbox), darunter „Höchste Auslastung“ und „Disk-Belegung“ mit je fünf Zeilen. Schmal stehen die Alarme vor dem Chart. Kennzahlen zeigen immer den aktuellen Stand wie die Seitenleiste, der Zeitraum gilt nur für Kurven.

### Buttons (Pills, Höhe 36 px kompakt / 40 px Standard, 14 px / 500)
| Variante | Hintergrund | Text | Rahmen |
|---|---|---|---|
| Primary | `primary` | `on-primary` | – |
| Secondary | `surface-raised` | `fg` | – |
| Outline | transparent | `fg` | 1 px `border-strong` |
| Ghost | transparent | `fg-secondary` | – |
| Danger | `danger` | `#FFFFFF` | – |

Hover: Secondary/Ghost → `surface-hover`, Primary → 90 % Deckkraft. Pressed: Scale 0.98. Fokus: 2 px Ring `accent` mit 2 px Abstand.

### Segment-Control (Zeitraum, Theme)
Container `surface-raised`, Radius Pill, Innenabstand 3 px. Aktives Segment `primary`/`on-primary`, inaktiv `fg-secondary`. Auf dem Handy abgekürzte Beschriftungen (Zeitraum: 15m, 1h, 6h, 24h, 7T, 30T, 90T, 1J), damit alle Segmente in eine Zeile passen; der volle Name steht im `aria-label`.

### KPI-Kachel
Karte mit Eyebrow + Icon oben, darunter große Zahl und rechts daneben eine Sparkline in der Metrikfarbe (32 px hoch, max. 112 px breit), Zusatzzeile (Kontext) unten. Keine Achsen, kein Cursor.

### Chart-Karte
Titel + Untertitel links, Aktionen rechts; darunter Chart; Legende als Mono-Zeile mit Farbpunkten und Live-Werten beim Hovern.

### Nutzungsbalken
Höhe 6 px, Track `surface-raised`, Füllung je Schwellenwert neutral (`fg-secondary`) → `warning` → `danger`, Wert rechts in Mono.

### Scout-Tabelle (Seite „Scouts“, über das Tabellen-Icon der Seitenleiste)
Kopf wie die Übersicht (Eyebrow mit Anzahl, H1, rechts „Scout hinzufügen“ als Primary). Eine Karte mit Filter-Leiste: Status-Chips und Suchfeld, darunter Tag-Chips (Mono, Mehrfachauswahl, Scouts müssen alle gewählten Tags tragen; Zähler = Treffer, wenn der Tag dazukommt) und eine Zeile mit Trefferzahl und „Filter zurücksetzen“ (Ghost).
- Breit: Tabelle, Haarlinien zwischen Zeilen, Hover `surface-hover`, Spalten Scout, Status (Badge), CPU, RAM, Disk (vollste, Mountpoint in Mono darunter), Load (`1,33 / 4` Kerne), Version, Zuletzt, Tags. Spaltenköpfe sind Sortier-Buttons im Eyebrow-Stil; die aktive Spalte in `fg` mit Pfeil, `aria-sort` am `th`. „Update verfügbar“ steht hier nur als Icon-Badge. Unter `@4xl` entfallen Status (nur Punkt) und Load, unter `@6xl` die Tags.
- Mobil: Sortierauswahl (Pill-Select + Richtungs-Button in `surface-raised`) über Karten (`surface-raised`, Radius `tile`) mit denselben Werten samt Load und Tags (Tag-Pills dort in `surface`, weil die Karte schon `surface-raised` ist).

### Einstellungen
Breiter Dialog (max. 1040 × 760 px), keine eigene Seite. Links die Abschnitte in Gruppen (212 px, Zeilen 36 px, aktiv `surface-raised`), rechts genau ein Abschnitt; mobil statt der Liste ein Auswahlfeld. Gruppen: Zugang (Konto, Sitzungen, Konten), Alarme (Regeln, Benachrichtigungen, Verlauf), System (Basecamp). Weitere Dialoge (z. B. „Passwort ändern“, „Regel bearbeiten“) liegen darüber; Escape schließt nur den obersten.
- Listen (Sitzungen, Konten): randlose Zeilen mit Haarlinie, links ein 36-px-Kreis (`surface-raised`, Geräte-Icon bzw. Initiale), Name mit kleinem Badge („Diese Sitzung“ in Success, „Angemeldet“ neutral), darunter eine Meta-Zeile, deren Teile durch `·` in `fg-muted` getrennt sind; Aktionen rechts als Ghost bzw. Ghost-Danger (mobil nur Icon).
- Werte aus der Konfiguration als Definitionsliste (mobil zweispaltig, Pfade ganz breit), darunter der Schlüssel klein in `fg-muted` („basecamp.toml: `retention_days`“) – lesbar, nicht änderbar. Fingerprint als Kopierblock.
- Aktionen für andere Konten verlangen im Dialog das eigene Passwort, abgesetzt durch eine Trennlinie unter den Feldern für das andere Konto.

### Scout-Detailseite
Zurück-Link über dem Kopf („Scouts“ samt Filtern bei Herkunft aus der Tabelle, sonst „Übersicht“); Kopf mit Status-Badge, Name (H1), Hostname · Adresse in Mono und Tags; Aktionen rechts (Bearbeiten als Secondary, Entfernen als Ghost-Danger), mobil darunter. Danach KPI-Kacheln (CPU, RAM, Load, Netzwerk; mobil 2 × 2), Überschrift „Verlauf“ mit Zeitraum-Segment, Chart-Karten im 2-Spalten-Raster (mobil 1 Spalte) und eine Details-Karte als Definitionsliste. Fehler beim Abfragen als Fehler-Hinweis mit „Erneut versuchen“ direkt unter dem Kopf. Sekundäre Reihen (Swap, Gesendet) und Referenzlinien (Kerne, in `fg-muted`) gestrichelt. Spitzen je Zeitfenster (CPU, ab 24 Stunden) als dünne Linie in der Metrikfarbe mit 40 % Deckkraft.

### Anmeldung
Eigene Seite ohne Navigation: Logo und Farbschema oben, darunter eine Karte (max. 400 px, Innenabstand 24 px) mit Titel (20 px / 600), kurzem Text, Feldern und vollbreitem Primary-Button. Fehler als Fehler-Hinweis über dem Button, Hinweise zur CLI klein in `fg-muted`. Desktop vertikal zentriert, mobil oben.

### Profil
Popover über dem Profil-Icon der Seitenleiste (`surface`, 1 px `border`, Radius `tile`, Overlay-Schatten, 272 px breit): Initiale im 36-px-Kreis mit Name, Zeile „Farbschema“ mit dem Segment-Control Auto/Hell/Dunkel (nur Icons), Einträge „Passwort ändern“ und „Abmelden“ (Höhe 40, Icon in `fg-secondary`, Hover `surface-hover`).

### Filter-Leiste
Suchfeld (`surface-sunken`, Radius Pill, Höhe 36, Lupe links) + Filter-Chips (Outline-Pill; aktiv `surface-raised` + `fg`, Zähler in Mono).

### Badges
- Status: siehe 2.2.
- Version: Mono, `surface-raised`; „Update verfügbar“ als Warning-Badge; „nur lesen“ als neutrales Badge mit Schloss-Icon.

### Dialog
Natives `<dialog>` (Fokusfalle, Escape). `surface`, 1 px `border`, Radius `card`, max. 600 px breit; Backdrop Schwarz 55 %, im Light Mode zusätzlich der Overlay-Schatten. Kopf mit Titel (17 px / 600) und Schließen-Icon, scrollbarer Inhalt, Fußzeile mit Aktionen rechts (destruktive Aktion als Ghost-Danger links). Mobil als Bottom-Sheet mit Radius `tile` und 12 px Rand. Mehrschrittige Abläufe mit nummerierten Schritten (Ziffer in `surface-raised`-Kreis).

### Formulare
- Textfeld: Höhe 40, `surface-sunken`, 1 px `border`, Radius 12; Label darüber (13 px / 500), Hinweis darunter (12 px, `fg-secondary`). Fehler: Rahmen `danger`, Text `danger-fg` ersetzt den Hinweis.
- Schalter: 40 × 24, an `primary` mit Knopf `on-primary`, aus `border-strong` mit Knopf `fg-secondary`; Label und Beschreibung links.
- Befehle zum Kopieren: Mono 12 px auf `surface-sunken`, Radius 12, Kopier-Icon oben rechts (danach kurz ein Häkchen in `success-fg`).
- Hinweise: Radius 12, 13 px; Info `surface-raised`, Warnung `warning` 12 %, Fehler `danger` 10 % mit `danger-fg`.

### Alarme
- **Schwere-Badge:** „Kritisch“ `danger`, „Warnung“ `warning`, jeweils als getöntes Badge mit Punkt. Behobene Alarme als `success`-Badge „Behoben“, andere Enden (z. B. „Regel geändert“) neutral.
- **Alarm-Liste:** Zeile mit Icon-Kachel (36 px, Radius `tile`, getönt in der Schwere-Farbe; `OctagonAlert` bzw. `TriangleAlert`), darunter Scout · Bedingung + Badge, aktueller Wert und Spitze, Meta-Zeile in `fg-muted` (seit, Regel, bestätigt von). „Bestätigen“ als Secondary-Button rechts, bestätigte Alarme mit Häkchen-Badge und „Zurücknehmen“ als Ghost. Mobil rutscht der Button unter den Text.
- **Alertbox:** Popover (420 px, max. 600 px hoch, Inhalt scrollt) über der Glocke der Seitenleiste, bei eingeklappter Leiste unter der Glocke der Kopfzeile, mobil als Blatt am unteren Rand. Kompakte Zeilen: Bestätigen als runder Icon-Button (`Check`, bestätigt `CheckCheck` in `success-fg`), Meta-Zeile nur mit Dauer und Bestätigung. Fußzeile führt zu „Regeln“ und „Verlauf“ in den Einstellungen. Die Karte auf der Übersicht nutzt dieselben Zeilen.
- **Zähler an der Glocke:** rote (bei kritischen) bzw. gelbe Pille, 18 px hoch, 11 px / 600, Mono-Ziffern, 2 px Ring in `bg`.
- **Regel- und Kanalzeilen:** Schalter links (aktiv/aus), Name + Badges, Bedingung bzw. gekürzte URL in Mono darunter (mobil zweizeilig statt abgeschnitten), Bearbeiten/Test als Icon-Button rechts. Ausgeschaltete Einträge in `fg-muted`. Fehlgeschlagene Zustellung als Zeile in `danger-fg`.
- **Verlauf:** Desktop als Tabelle (Alarm, Scout, Beginn, Dauer, Spitze, Ende), mobil als Karten; Filter als kompakte Auswahlfelder rechts im Kopf des Abschnitts.
- **Auswahlfeld:** wie Textfeld, mit Chevron rechts (natives `<select>`); kompakte Variante 36 px als Pill. Mehrere Optionen nebeneinander (Geltungsbereich, Schwere) als Segment-Control.

### Leere Zustände und Laden
Skeletons in `surface-raised` mit sanftem Pulsieren; leere Zustände mit kurzem Text + einer Aktion.

### Icons
Lucide, 1.75 px Stroke, 16–18 px, `fg-secondary` (aktiv `fg`).

---

## 6. Motion

- Hover/Fokus 150 ms `ease-out`, Ein-/Ausblenden 200–300 ms.
- Live-Daten ohne Animation aktualisieren (kein „Nachziehen“ von Kurven).
- `prefers-reduced-motion`: Pulsieren und Übergänge abschalten.

---

## 7. Do & Don't

**Do**
- Eine Primäraktion pro Screen als `primary`-Pill.
- Ebenen mit `bg → surface → surface-raised` aufbauen.
- Metrikfarben konsequent gleich verwenden (CPU ist immer Blau).
- Werte mit Einheit und `tabular-nums` darstellen.

**Don't**
- Kein reines Schwarz/Weiß als Seitenhintergrund, keine warmen Grautöne.
- Keine Verläufe in Buttons, Text oder Karten (Ausnahme: Chart-Flächen).
- Status nie nur über Farbe kommunizieren — immer zusätzlich Text oder Icon.
- Keine Hex-Werte in Komponenten, nur Tokens.

---

## 8. Tokens (Auszug, Quelle: `web/src/styles.css`)

```css
:root {                      /* Light */
  --bg: #f9f9fb;  --surface: #ffffff;  --surface-raised: #f0f0f3;
  --surface-hover: #e8e8ec;  --surface-sunken: #f9f9fb;
  --border: #e0e1e6;  --border-strong: #d9d9e0;
  --fg: #1c2024;  --fg-secondary: #60646c;  --fg-muted: #8b8d98;
  --primary: #1c2024;  --on-primary: #ffffff;
}
:root[data-theme="dark"] {   /* Dark */
  --bg: #111113;  --surface: #18191b;  --surface-raised: #212225;
  --surface-hover: #272a2d;  --surface-sunken: #0d0e10;
  --border: #2e3135;  --border-strong: #363a3f;
  --fg: #edeef0;  --fg-secondary: #b0b4ba;  --fg-muted: #696e77;
  --primary: #ffffff;  --on-primary: #111113;
}
```

Theme-Umschaltung: Präferenz `auto | light | dark` in `localStorage` (`fy-theme`); ein Inline-Skript in `index.html` setzt `data-theme` vor dem ersten Rendern, damit nichts flackert.
