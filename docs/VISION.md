# Beize – Vision

Arbeitstitel „Beize“. Stand 2026-12-30: wohin es geht. Was gilt, steht in den ADRs, was offen
ist, in `STATUS.md`; widerspricht diese Datei einem ADR, gilt das ADR.

## Leitidee

Ein eigenes Betriebssystem auf dem Linux-Kernel, das sich anfühlt wie aus einem
Guss: **so konsequent wie macOS, so frei wie Windows, technisch so offen wie
Linux.** Keine Distribution mit anderem Theme – alles, was der Nutzer sieht und
anfasst, ist selbst entworfen und selbst gebaut. Vorbild ist Apples
Ökosystem-Gefühl: Shell, Einstellungen, Dateimanager, Dialoge und
Geräteverwaltung sprechen eine Sprache; nichts wirkt zusammengewürfelt oder wie
ein Server. Kernel, Treiber und bewährte Basisbibliotheken bleiben Upstream,
darüber gehört jede Zeile uns.

## Sieben Grundprinzipien (jede Entscheidung misst sich daran)

1. **Aus einem Guss.** Ein Design-System, eine Settings-App, ein Dateimanager, ein Dialog-Stil.
2. **Läuft ohne dich.** Updates, Aufräumen, Reparatur passieren selbst; Eingreifen möglich, nie nötig.
3. **Nachvollziehbar.** Jedes Byte auf der Platte hat einen sichtbaren Besitzer. Kein „Sonstiges: 100 GB“.
4. **Menschliche Sprache.** „AirPods Pro · 82 %“ statt „MSW__AirPodsQWE1X“. Keine internen Namen, Pfade, Fehlercodes in der UI.
5. **Schnell heißt flüssig.** Kein verpasster Frame, sofortiges Feedback. Gemessen wird Latenz, nicht Benchmarks.
6. **Frei wie Windows.** Jede App installierbar, alles abschaltbar, kein Walled Garden.
7. **Linux ist Technik, nicht Oberfläche.** Terminal und Config-Dateien existieren für Profis, aber kein Alltagsweg führt dorthin.

## Design-System

- **Hell und dunkel** für alles zugleich, auch für fremde Apps, über das Portal gemeldet.
- **Material: modernes Glas, ruhiger als Apples Liquid Glass**, nur wo es etwas über etwas anderes legt (ADR 0028, 0033).
- **Performance-Budget:** 1440p @ 240 Hz → 4,2 ms pro Frame; die gesamte
  Shell-Komposition < 1 ms GPU-Zeit.
- Eine Systemschrift mit sauberem Hinting/HiDPI; federbasierte, unterbrechbare
  Animationen mit Ursprung (Fenster wächst aus seinem Icon); frei wählbare
  Akzentfarbe systemweit; dezente abschaltbare Systemklänge.

## Systemmodell

- System unveränderlich und signiert, A/B mit automatischem Rückfall (ADR 0007, 0008).
- **Apps vom Hersteller, geprüft, jede in ihrer Sandbox** (ADR 0039): hinzufügen = installieren, löschen
  = deinstallieren, keine Reste. Daten jeder App nur in ihrem eigenen Bereich.
- **Speicheransicht:** jedes Byte einem Besitzer zugeordnet (System, App, Cache,
  Dokumente, Container, Papierkorb, Snapshots); Caches/Snapshots mit einem Klick frei.
- **Selbstpflege:** Caches, Logs, Snapshots mit festen Obergrenzen, räumen sich selbst auf.
- **Sicherheit:** Secure Boot mit eigenen Schlüsseln, signiertes UKI, dm-verity; alles Veränderliche
  verschlüsselt, an TPM2 gebunden, mit Recovery-Key (ADR 0009).

## Shell

| Element | Vorbild | Umsetzung |
| --- | --- | --- |
| Menüleiste und Dock | macOS | oben Beize-Menü, aktive App und Status, unten angeheftete und laufende Apps (ADR 0028); keine Widgets/Werbung |
| Kontrollzentrum | macOS | Kacheln (WLAN, Bluetooth, Geräte, Lautstärke, Helligkeit, Fokus, Medien), aufklappbar z. B. Geräteliste mit Akku |
| Suche | Spotlight | ein Kürzel, ein Feld: Apps, Dateien, Einstellungen, Rechner, Befehle; lokal |
| Fenster | Windows Snap, macOS | Snap-Layouts, Alt+Tab mit Vorschau, virtuelle Desktops mit Gesten, eigene Rahmen vom Compositor |
| Benachrichtigungen | macOS | nach App gruppiert, Aktionen, Fokus-Modus |
| Dateimanager | Finder/Explorer | eigene App, zugleich Datei-Dialog aller Apps (Portal) |
| Einstellungen | macOS | eine App für alles, durchsuchbar; keine Einstellung nur per Datei |

## Geräte & Ökosystem

Eigener Geräte-Dienst übersetzt Bluetooth/USB/Netzwerk-Rohdaten in echte Namen,
Icons und Details. Maßstab AirPods: Modellname, Akku links/rechts/Case, Popup beim
Öffnen des Case, schnelles Wiederverbinden (ja); ANC/Transparenz (weitgehend,
Community-Protokoll); Apple-Gerätewechsel/iCloud (nein). Allgemein:
Gerätedatenbank, Akkustand für alles, Drucker treiberlos (IPP Everywhere),
Monitore mit Namen, Skalierung/Hz pro Monitor, HDR.

## Kompatibilität & Apps

Binärkompatibel zum Linux-Desktop-Standard (glibc, Wayland, Xwayland,
XDG-Portale); Design nie zulasten der Kompatibilität. Zielapps: Brave Origin,
1Password (inkl. SSH-Agent, Sperre an unseren Sperrbildschirm), JetBrains Toolbox mit Rider,
.NET SDK + Aspire (braucht Podman/Docker), Prism Launcher, Bruno, Rust-Toolchain.
Entwickler-Werkzeuge in eigener, abgetrennter Schicht.
**Fremde Apps unauffällig kompatibel:** eine zentrale Schriftkonfiguration
(GTK/Qt/Electron/Java rendern identisch), eigenes Qt-Plattform-Plugin, GTK über
Portal, eigene Fensterrahmen wo erlaubt, Schatten/Ecken/Animationen für alle;
Datei-Dialog, Benachrichtigungen, Screensharing-Auswahl, Passwortabfragen und
Cursor kommen immer von Beize.

## Technik

Fünf Schichten: Oberfläche (Shell, Kontrollzentrum, Suche, Einstellungen,
Dateimanager, Terminal) · Compositor (Rust + Smithay, eigener Renderer, Effekte,
Fensterrahmen) · System-Dienste (Geräte-Dienst, Settings-Daemon, Updater, Portale,
Apps) = **eigener Code**; Upstream-Basis (systemd, glibc, Mesa,
PipeWire, BlueZ, Xwayland) · Linux-Kernel = **Upstream, selbst gebaut**.
Zielwerte: Kaltstart bis Login < 5 s; kein verpasster Frame bei 240 Hz; Reaktion im
nächsten Frame; Vordergrund-App hat Vorrang (Scheduler/cgroups). Die Karte des Besitzers
(RTX 3070 Ti) läuft mit den freien Treibern nouveau und NVK (ADR 0027).

## Nicht-Ziele

Kein eigener Kernel/Treiber · kein Windows/macOS-Klon (Konzepte, nicht Optik) ·
keine klassische Paketverwaltung für Nutzer · kein Theme-Baukasten (nur Akzent,
Hell/Dunkel, Hintergrund, Layout-Optionen) · keine beliebige Hardware (zuerst der
Rechner des Besitzers) · keine Telemetrie, Konten, Werbung.

## Entwicklung & Qualität

Wie ein Produkt: Monorepo, Rust-Workspace, CI baut und bootet, Tests auf jeder
Ebene (Unit, Boot in QEMU, später Screenshot-Vergleiche und Frame-Zeit-Regressionen),
ADRs, reproduzierbare Builds. Die Produktionsschlüssel liegen im 1Password-Tresor des
Besitzers, und nur er benutzt sie (ADR 0006).

## Roadmap

M1 Bootet in QEMU (✓) → M2 Echte Hardware (✓) → M3 Compositor (✓) → **M4 Alltagstauglich**
(Apps, Suche, Dateimanager; danach der Wechsel zum Hauptsystem) → M5 Feinschliff
(Einstellungen, Installer, Facelift). Reihenfolge im Einzelnen: `STATUS.md`. Windows bleibt
Hauptsystem bis M4.

**Offen:** der Name (Arbeitstitel Beize).
