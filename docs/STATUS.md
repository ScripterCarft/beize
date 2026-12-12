# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs` (ausgewertete in `archiv/`). Hier wird
ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (12.12.2026)

- **M3 Compositor:** Desktop mit Shell läuft auf dem PC des Besitzers (RTX 3070 Ti, NVK,
  2560×1440 @ 240 Hz). `main` ist 0.6. Letzter Messbau **0.5.138** (12.12., ausgewertet,
  `~/hw-logs/results-20261212-185858`): Helligkeit, Updates mit neuen Benutzern, Ton auf allen
  Ausgängen gingen. Belegt und behoben: (1) WLAN „Passwort falsch“ mit dem iPhone-Hotspot –
  iwd prüfte das Confirm des Hotspots, scheiterte („SAE: Confirm could not be verified“) und
  nannte das Protokollfehler statt falsches Passwort, fragte also nie neu (iwd-Patch 0002,
  Smoke `wifi_changed` mit `sae_confirm_immediate=1`, ohne Patch rot). (2) AirPods „Couldn't
  Connect“: ihr Schlüssel war weg (btmon: Link Key Reply → `Authentication Failure 0x05`,
  BlueZ `br-connection-key-missing`; die AirPods waren am Etui neu gekoppelt). Kein neues SSP,
  keine `Link Key Notification` für sie im ganzen Mitschnitt: das spätere „Connected“ war ein
  Link ohne Verschlüsselung und ohne Profile (`Repeated Attempts 0x17`, 19:08:13–19:09:19).
  Jetzt koppelt derselbe Druck neu (RemoveDevice, Pair, sobald gefunden, mit der Frage; Smoke
  `lost_key` mit anderem Schlüssel als die Gegenseite), und ein Fehler zählt vor dem Link.
  BlueZ selbst behält den Schlüssel (`device.c`), Android auch; was macOS und GNOME tun, ist
  nicht belegt.
  Die Abbrüche 0x14 kamen von den AirPods, kein 0x08: der Supervision Timeout war nicht
  beteiligt, er bleibt. (3) Lautstärke und Tasten der AirPods: es war nie ein Profil verbunden
  (kein AVDTP/AVRCP in btmon), der Regler stellte den EDIFIER (Shell „8 %/100 % on
  EDIFIER“), Play/Pause im Log kam aus dem Kontrollzentrum – Folge von (2), kein eigener
  Fehler; WirePlumber hat `bluez5.enable-hw-volume` an (Vorgabe). (4) Regler: Knopf auch in Ruhe,
  Wert beim Ziehen (ADR 0035). (5) Kontrollzentrum: Klick daneben/Escape führt aus dem Modul
  zurück zum Raster. Nicht belegt: das schwarze Kästchen in „Outpu▮t“ (in der VM sauber; jetzt
  warnt jeder Text mit fehlender Glyphe oder unsichtbarem Zeichen im Journal, der Smoke prüft das).
  Mikrofon: kein Fehler; der Besitzer nahm zweimal mit dem HyperX auf (Stern dort richtig), die
  Aufnahmen haben Ton, nur ~30 dB leiser als `left-right.wav` bei EDIFIER auf 40 %; die Wahl
  eines anderen Eingangs ist auf Hardware ungeprüft
  (Smoke wählt den letzten von vier).
- **Fertig und auf Hardware abgenommen:** Animationen (ADR 0032, Werte von 0.5.131),
  Anmeldedialog (ADR 0031), Fokus (ADR 0030), Einrasten (0.5.134), Glas (B3.1, 0.5.133),
  Skalierung je Bildschirm (C0, ADR 0034). Fertig: Phase A, Phase B (B1, B3, B4), ADR 0035
  Stufen 1–4 (Treiber, Ton, Bluetooth, Geräte-Kette `beize-devices`, WLAN
  `beize-wireless`, rfkill, Medien über MPRIS, Helligkeit über DDC/CI `beize-brightness`).
- **Upstream:** `docs/upstream.md` (10.12. geprüft). Offen dort u. a. #44842 v3 (gesendet 11.12.) und
  der Dave Airlie zugesagte EDID-Test.
- **Beizes eigene Apps ohne KI-Assistenten** (Besitzer 11.12., für Mail, Übersetzer usw.): klassische
  Werkzeuge, die der Nutzer selbst beherrscht und deren Bedienung man sieht (etwa, dass *so* fett
  schreibt). Stille, kleine, örtliche Helfer wie Code-Vervollständigung sind gut; KI-Agenten im
  Terminal auch. Nichts, was gegen den Nutzer arbeitet: keine Werbung, keine Popups (Vorbild Brave,
  nicht Chrome).
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren.
- **CI:** `bz check` hängt nur vom Baum ab; Meldungen prüft `bz cve` jede Nacht als eigener Job
  (ADR 0022). `bz cve` vergleicht Versionen seit 10.12. selbst (NVD änderte seine
  Suche); das behebt die roten Nachtläufe bis 10.12., also dort nichts mehr suchen.

## Als Nächstes (Plan 28.11., Facelift 29.11.)

**Regel der Reihenfolge:** erst das, worauf alles Spätere steht, dann die Formensprache, dann
die Systeme. Nach jeder Stufe läuft Beize (`bz gate` grün). Beize wird erst fertig gebaut, dann
einmal von Grund auf gestaltet (Phase D, Auftrag in `docs/facelift.md`; der Besitzer startet
dafür einen neuen Chat auf hoher Stufe). Bis dahin ist alles funktional, nicht gestaltet.

1. **ADR 0035 zu Ende** (Board des Besitzers: ASUS ROG Strix Z790-F, ALC4080 per USB,
   AX211). Bausteine sind geprüft (`follow`, `Following`, `polkit::Check`; Gutachten 2.12. ganz
   eingearbeitet, kein zweites am Ende der Stufe).
   - **Offen aus der Untersuchung 11.12.:**
     1. **Start**: scheitert `boot-health`, sagt es niemand (kommt mit den Mitteilungen, C1); ein Hänger
        ohne Panik braucht den Hardware-Watchdog (nach dem Messbau prüfen, ADR 0020).
     2. **Upstream gesendet (12.12.), auf Antworten warten:** iwd-Serie (3 Patches, b4 im Zweig `sae-ask-again-v2`;
        iwds testSAE grün, der neue Test ohne Fix rot), systemd-PRs #45396 `cryptsetup-recovery-key` und
        #45397 `udev-wait-stale-db` (je ein Zweig auf main c25958a09f, ohne Warnung gebaut). Im Smoke beobachtet, nicht
        Beizes Sache: iwds AP-Modus ließ nach Stop/Start das alte Passwort zu; ein bekanntes WPA3-Netz nimmt iwd
        nicht als WPA2. Echter Router beim Messbau: Handy-Hotspot mit WPA3, Passwort am Handy ändern.
     Später, für den Release (Firmen): WPA2/WPA3-Enterprise (802.1X), heute tut ein Klick nichts (`wifi.rs` `press`).
     Mit C3: Dialoge über ihrem Fenster (`set_parent`), xdg-activation mit dem Serial des Klicks oder aus einem
     Menü, relative-pointer und pointer-constraints für Spiele.
   - **Stufe 5, dritter Messbau 0.5.139** (baut die Hauptsitzung). Danach:
     - **Selbst heilen** (Besitzer 12.12.: keine stillen Fehler): `beize-boot-health` prüft, dass
       jeder Benutzer aus `sysusers.d` existiert, legt fehlende an und sagt es im Journal; die
       Shell fragt einen abgestürzten Dienst auf Abruf (Helligkeit, WLAN) mit wachsender Pause
       neu statt aufzugeben; was nicht heilt, zeigt das Modul mit Grund, später als Mitteilung (C1).
     - **Supervision Timeout upstream:** Antwort in Chen Zhangs Thread vorbereiten (`docs/upstream.md`),
       vorher BlueZ' `mgmt-tester`/`l2cap-tester` mit Patch 0005, neuer Testfall in `mgmt-tester`.
     - **iwd 0004/0005** (`~/upstream/vorgaenge/iwd-sae-ask-again/`): iwds Autotests laufen lassen,
       dann dem Besitzer zum Senden vorlegen.
     Schritte am Rechner (Antenne dran, Update von 0.5.138 aus):
     1. **WLAN:** iPhone-Hotspot (WPA3) verbinden, Passwort am iPhone ändern, verbinden: Beize fragt
        neu, das neue Passwort verbindet (iwd „SAE: Confirm could not be verified“ darf vorher stehen).
     2. **AirPods neu koppeln:** am Etui neu koppeln (Knopf, weißes Blinken), dann in Beize ein
        Druck auf ihre Zeile: Shell „pairing … anew“, „Pairing…“, gekoppelt, kein „Couldn't
        Connect“; der Ton geht auf sie (Shell „sound: … on AirPods“).
     3. **AirPods spielen:** Lautstärke im Kontrollzentrum ändern: btmon `Set Absolute Volume`, sie
        werden leiser/lauter, der Ton bleibt; Play/Pause und Lautstärke an den AirPods mit laufendem
        Player (`beize-media-player`): wirkt, btmon zählt Passthrough. Vorher `ls -l /dev/uinput`
        notieren.
     4. **Mikrofon:** Ton-Modul, unter „Input“ das ST100 wählen; die Shell muss
        „control center: input …“ sagen, `wpctl status` den Stern dort zeigen. Dann 5 s aufnehmen;
        das Messskript gibt Quelle, Peak und RMS als MEASURE-Zeile aus (nicht das Gehör). Schließt
        sich das Kontrollzentrum beim Klick, die Zeile „popup grab: a press outside ended it at …“
        aus dem Journal des Compositors mitbringen.
     5. **Kontrollzentrum:** Ton-Modul öffnen, daneben klicken: zurück zum Raster (schrumpft in die
        Kachel), zweiter Klick schließt; dasselbe mit Escape. Regler: Knopf in Ruhe da, beim Ziehen
        die Zahl darüber; mit oder ohne Schatten darunter entscheiden (`BUBBLE_SHADOW`).
     6. **Bildschirmfoto** (Super+Shift+3) des offenen Ton-Moduls; steht „Output“ mit Kästchen da,
        `journalctl --user -b -p warning -o cat | grep '^text '` mitbringen.
     7. **Weggehen** mit verbundenen AirPods, bis sie abbrechen (in 0.5.138 ausgefallen): btmon
        `Write Link Supervision Timeout` 5000 ms `Success`; Zeit vom Abreißen bis `Disconnect
        Complete` etwa 5 s; Shell zeigt sie getrennt, Ton zurück auf dem EDIFIER.
     8. **Apples Wert:** bluetoothd ohne Beizes Wert starten – `run0 mkdir -p
        /run/systemd/system/bluetooth.service.d`, darin `override.conf` mit `[Service]`,
        `ExecStart=`, `ExecStart=/usr/lib/bluetooth/bluetoothd` (ohne `-f`), dann
        `run0 systemctl daemon-reload`, `run0 systemctl restart bluetooth`. Das iPhone in Beize
        vergessen und am iPhone, neu koppeln (bei offenem Bluetooth-Modul); in btmon
        `Link Supervision Timeout Changed` suchen (keins = Apple lässt 20 s). Danach den
        Ordner in `/run` löschen und bluetooth neu starten. Wert in
        `system/usr/lib/beize/bluetooth.conf` eintragen.
   - Quellen zum Lesen in WSL `~/upstream/quellen` (pipewire, wireplumber, bluez, iwd, pulseaudio,
     alsa-ucm-conf, rtkit).
2. **Updates übers Internet** (C4, ADR 0020, #15): zuerst das Zurück-ADR; die Bedienung erst
   im Terminal (`beize-update`), die Frage als Mitteilung kommt mit Schritt 4.
   Danach, vor den Apps: erst der **Sperrbildschirm**, sicher und funktionierend (schön wird er im
   Facelift; vorher „abgestürzter Compositor“ unten lösen), dann **eine unabhängige Prüfung**:
   `beize-reviewer` den Code, ein zweiter Agent die Oberfläche in der VM wie ein Benutzer; jeden
   Fund nachprüfen, beheben, wiederholen, bis keiner offen ist; Bilder danach löschen.
3. **Apps installieren** (C3) – vor dem Bau Optionen mit Abwägung vorlegen, dann ADR. Der
   Besitzer will kein Store-UI, sondern ein verlässliches System: saubere Deinstallation,
   überwachte Updates, erkannte Lücken, schnell; Beize sieht jede App genau. **Nur offizielle
   Quellen der Hersteller** (kein Flathub mit Fremd-Paketen), die Pakete nutzen, die es gibt.
   Seine Apps: Thunderbird, Brave Origin, JetBrains Toolbox, Prism Launcher, Bruno, 1Password,
   Docker (Docker ist ein Systemdienst). Ansatz zum Prüfen: App-Rezepte wie `recipes/*.toml`
   (gepinnt, signiert, release-monitoring), Sandbox und Identität je App-Unit
   (`wp_security_context_v1` vor der cgroup-Erkennung, Modul „Client-Identität“),
   xdg-desktop-portal mit Beize-Backend, SBOM/CVE wie `bz cve`.
4. **Mitteilungen** (C1): Server `org.freedesktop.Notifications` in der Shell (wie GNOME Shell,
   plasmashell), auf Beize-Glas; der allgemeine Weg „eine Fläche geht mit ihrem Bild“ (A2) kommt
   damit. Gestaltung im Facelift.
5. **AirDrop und AirPlay nativ** (Besitzer 2.12.): im iPhone steht „Beize“, ohne App, ohne
   Fremdprogramm, eigene Dienste; Hardware bis ~20 € darf gekauft werden. Nach C3/C4, vor dem Facelift; eigenes ADR
   mit Belegen vorab. **Reihenfolge: AirDrop zuerst, dann AirPlay senden, AirPlay empfangen
   zuletzt. Null Last ohne Nutzung** (kein Prozess, kein Funk offen, nur ein Ereignis weckt).
   Nichts als „geht nicht“ abhaken: selbst belegen (Quelltext, eigene Mitschnitte mit iPhone).
   Vorbild: Pixel 10/9 spricht AirDrop selbst (Google, Rust).
   - **AirDrop:** BLE (BlueZ), AWDL, mDNS `_airdrop._tcp` auf `awdl0`, HTTPS (`/Discover`,
     `/Ask`, `/Upload`, rustls), Annahme als Dialog der Shell. Zu belegen: (1) was das iPhone in
     „Jeder für 10 Minuten“ prüft („Nur Kontakte“ braucht Apples Belege – anderen Weg suchen);
     (2) welcher Funk: AWDL auf dem AX211 neben der Verbindung oder zweiter USB-Stick (mt76,
     erst kaufen, wenn belegt), und ob iOS 26 AirDrop über Wi-Fi Aware (NAN, iwlwifi ab 7.0)
     führt; (3) null Last: BLE-Filter im Controller (`AdvertisementMonitor1`, MSFT-Offload)
     weckt `beize-airdrop` per Bus-Aktivierung, `awdl0` nur während einer Übertragung.
   - **AirPlay senden:** mDNS-Suche nur bei offenem Ausgabe-Menü, Ziel als PipeWire-Ausgabe.
   - **AirPlay empfangen:** `beize-airplay` per Socket-Aktivierung, `_airplay._tcp`/`_raop._tcp`,
     HomeKit-Pairing, PTP, ALAC/AAC nach PipeWire; Spiegeln braucht FairPlay „fp-setup“
     (rechtlich prüfen, Entscheidung des Besitzers).

**Nebenher, in Wartezeiten:** systemd-Entwürfe kompilieren; Journal-Leser auf dem Host (folgt einmal statt ~260 Abfragen, je 200 ms das ganze
Journal); `cargo --timings` messen, dann gemeinsames Target je gleiche Features, lld.

## Offen aus erledigten Stufen

- **Ton:** gehaltene Lautstärketasten wiederholen nicht (mit der Rückmeldung im Facelift);
  Systemklänge, wenn das Facelift Klänge wählt. pipewire-alsa prüft der Smoke nicht (keine
  ALSA-App im Image). Exposition wie die Units kommen (rtkit 7,0, pipewire 7,4, pipewire-pulse
  6,7, wireplumber 7,4); eigene Härtung per Drop-in wäre ein eigener Schritt.
- **libsndfile 1.2.2** (letztes signiertes Release): zwei NVD-Lücken in gebautem Code (IRCAM,
  IMA-ADPCM), erreichbar erst, wenn ein Programm im Image Dateien darüber öffnet – dann neu prüfen.
- **Bluetooth:** „Gerät vergessen“ mit den Einstellungen; eingehendes Koppeln prüft der Smoke
  nicht; kein UPower (kein Akkustand fürs Headset; mit Laptops neu prüfen). Supervision Timeout: Beize setzt
  5 s (wie Android, bis Apples Wert gemessen ist), Kernel-Patch 0005 bringt ihn zum Controller;
  der Smoke prüft es mit btvirt (BlueZ-Patch 0003), Gegenprobe ohne 0005 rot. Upstream: siehe
  `docs/upstream.md`; vor dem Senden BlueZ' `mgmt-tester` mit dem Patch laufen lassen und einen
  Testfall dafür schreiben. Dass die Shell neue Bluetooth-Ausgaben zur Vorgabe
  macht, prüft nur ein Unit-Test (btvirt hat kein A2DP). systemd-growfs: `crypt_resize` EPERM im
  Journal von 0.5.137 (harmlos? ungeprüft).
- **WLAN:** der Smoke prüft nur den Admin (Standardnutzer kommt mit dem Konto-Smoke); Einfügen
  und Caps Lock im Dialog (Baustein aus `auth.rs`); Schloss-Symbol, Vergessen und Passwort
  ansehen in den Einstellungen; Enterprise/WEP „Not Supported“. Aus und Neustart binnen 5 s geht
  verloren (systemd-rfkill speichert nach 5 s Ruhe, wie GNOME).
- **Helligkeit:** auf Hardware ungeprüft (QEMU-Bildschirme können kein DDC/CI, der Smoke nimmt einen
  Test-Monitor anstelle des Dienstes); eingebaute Bildschirme und Helligkeitstasten kommen mit den
  Laptop-Treibern; NVIDIA über HDMI geht nicht (nouveau mit GSP, ADR 0035 §5).
- **Medien:** kein Cover (braucht einen abgeschotteten Bild-Dienst, ADR 0035 §5); ein Druck auf
  die Kachel neben den Knöpfen holt die App noch nicht nach vorn (macOS); mit den ersten Apps (C3)
  echte Spieler prüfen.
- **Treiber:** die Gegenprobe für die Firmware-Regel `runtime` ist nur ein Unit-Test.
- **Skalierung:** kein Gate-Szenario bei Faktor ≠ 1 (1,5 nur in der Galerie); erst, wenn das
  Facelift Skalierungsfehler zeigt (~2 min je Gate). Benannte Größen in den Einstellungen.
- **Einrasten:** Apps mit eigenem Schatten (GTK, Chromium) auf Hardware ansehen, sobald es sie gibt.
- **GPU:** 9 späte Bilder je Sitzung „GPU“ (Zeit von `queue_submit` bis zum Beginn auf der leeren
  GPU, NVK/nouveau); Werkzeug wäre die Zeit bis zum ersten Zeitstempel je Bild in Mesa.

## Fürs Facelift (Phase D)

- Gutachten-Werte: Dialog-Ränder 20 statt 12, Knopf 35 statt 32, Text bei 28 (dann konzentrisch);
  Menüzeilen 30 statt 28; Alt+Tab-Auswahl und Pillen der Leiste „Fläche gewählt“ (ADR 0033 §6).
- Platzhalter im dunklen Feld: Tinte 2 hält im schwersten Fall nur 2 : 1 (`tokens.rs`, Test).
- Ampelfarben der Titelleiste stehen in `titlebar.rs`, nicht in `tokens`.
- Kontrollzentrum-Module (poliert 12.12.): beim Öffnen verschwinden die übrigen Kacheln samt Glas
  im ersten Bild, der Inhalt des Moduls blendet erst ab der Hälfte des Wachsens ein; besser: Raster
  ausblenden, Kachelinhalt überblenden – braucht Alpha je `GlassShape` im Compositor (Gutachten
  12.12.). Zurück aus dem Modul: die übrigen Kacheln kommen am Ende in einem Bild wieder; besser in
  der zweiten Hälfte des Schrumpfens einblenden (Gutachten 12.12., gleicher Weg).
- Bluetooth, neu koppeln nach verlorenem Schlüssel: zwischen RemoveDevice und dem Finden ist das
  Gerät nicht in der Liste; eine Platzhalter-Zeile mit „Pairing…“ und dem Hinweis, das Gerät
  sichtbar zu machen, wäre besser (Gutachten 12.12.).
- Galerie-Zustand des WLAN-Moduls mit Netzen (heute nur ohne WLAN-Gerät, mit Ethernet; Netze
  zeigt der Smoke `radio`, aber ohne Bild).
- Galerie wackelt (schon vor 0.5.139, auf 8209e7a nachgestellt): nach einigen Modulen geht ein
  Klick ins Kontrollzentrum daneben, ein Testfenster taucht kurz im Dock auf und wieder ab, das
  Kontrollzentrum schließt; mal beim Netzwerk-Modul, mal beim Ton-Modul im dunklen Durchgang.
- Feinschliff für den neuen Chat (Besitzer 12.12.):
  - Regler mit leichter Rasterung (Detents) statt Gummi: wenige Rastpunkte (0, 50, 100, beim
    Monitor seine Strom-Grenze), schwach, nur langsam spürbar, Knopf pulsiert kaum merklich;
    Tastatur und Mausrad in Schritten, „Bewegung reduzieren“ ohne Puls; jeder Wert erreichbar.
  - Helligkeit: nach dem Loslassen einmal vom Monitor zurücklesen (~1 s) und den Regler sanft
    dorthin gleiten lassen; der Monitor des Besitzers fragt über 65 % nach und bleibt beim alten
    Wert, der Regler zeigte 100 % bis zum Wiederöffnen. Kein ständiges Abfragen (DDC langsam).
  - Neu koppeln: Zeile bleibt stehen mit Ladekreis wie Apples (nicht nur drehend) und kurzem
    Text, Wortlaut nach `D:\beize-ref\` und HIG.
  - Alle Texte des Kontrollzentrums prüfen und überarbeiten; mehr Tiefe und Materialität in allen
    Elementen, ohne Gummi.
- **Messbau 0.5.139 getestet (12.12. abends), noch nicht ausgewertet**: Ergebnisse in
  `~/hw-logs/results-20261212-221103` (zwei Bildschirmfotos, btmon, Aufnahme, answers.txt).
  Der nächste Chat wertet aus. Dazu vom Besitzer nach dem Test:
  - Das Kontrollzentrum erscheint, während Elemente noch nachladen: Es soll erst mit dem fertigen
    ersten Bild erscheinen (der Zustand wird ohnehin im Hintergrund verfolgt), ohne Verzögerung.
    Geschwindigkeit und Effizienz sind dem Besitzer wichtig.
  - Das Schließen eines Moduls ist viel zu langsam, und danach ist die Kachel kurz leer: Das Modul
    soll schneller und ohne leeren Moment in seine Kachel schmelzen; das Raster blendet schon
    während des Schrumpfens ein, wie bei Apple (siehe oben: Alpha je `GlassShape`).
  - Die Zahl am Regler erscheint nicht, wenn man den Knopf nur drückt und hält, ohne zu ziehen:
    Sie soll schon beim Drücken kommen.
  - Merkt sich jedes Gerät seine Lautstärke (AirPods 60 %, EDIFIER 100 %), und folgt der Regler beim
    Wechsel? Prüfen (WirePlumber merkt sie sich je Gerät, wenn sein Zustand bleibt), sonst bauen.
  - Ändert sich ein Wert von selbst (Monitor, Gerätewechsel, Tasten der AirPods, Tastatur), gleitet
    der Regler sanft vom alten zum neuen Wert, statt zu springen.
  - Lautstärke-Anzeige bei geschlossenem Kontrollzentrum: Ändert sich die Lautstärke, erscheint kurz
    ein kleines, modernes Glas-Popup mit Lautsprecher-Symbol, Regler (gleitet vom alten zum neuen
    Wert) und der Zahl, dann blendet es aus. Wie macOS 26s Anzeige oben rechts unter der Menüleiste
    (Ort und Form an `D:\beize-ref\` und HIG prüfen); dasselbe für die Helligkeit.
- Zur Entscheidung des Besitzers: Tinte der transparenten Menüleiste (weiß auf hellem Grund
  2,3 : 1, bewusst wie macOS, ADR 0028 §3).
- **Liquid Glass im Dock** (Besitzer 10.12.): echt, mit Brechung, Spiegelung und Einfärbung, kein
  bloßer Blur, ohne viel Last (messen). Das frühere (156f655, entfernt in dda690c) wirkte nicht
  aus einem Guss. Wird es nicht richtig gut, bleibt das Glas von heute. Menüs bleiben, wie sie sind.
- Medien-Kachel: Play größer als Zurück und Weiter (heute alle 20 px), wie macOS.
- Die Bilder in `D:\beize-ref\` sind Anregung, keine Vorlage.

## Offen, mit Ort

- **logind:** `session_stop()` wählt das Display neu und speichert nur die gehende Sitzung, nicht
  die neue (`logind-session.c` ~1033, systemd main); prüfen, ob es nach einem logind-Neustart
  falsch wird, dann upstream.
- **Dienste:** A7 TPM aus + SMBIOS-Kommandozeile → Recovery-Abfrage in verändertem Start
  (`beize-tpm/src/main.rs:83`); Keyring-Fehler zählt als „TPM entsperrt“ (`main.rs:149`);
  Recovery-Keys in beize-tpm als `String`; ein abgestürzter Compositor führt zurück in die
  angemeldete Konsole (vor dem Sperrbildschirm lösen).
- **Compositor:** Glas der Vorschau meldet sich als undurchsichtig, `take_shown` löst FIFO der
  Fenster dahinter (`backdrop.rs` `opaque_regions`). Popups eines Fensters liegen während des
  Trichters ungebogen am Ziel (`scene.rs` ~115).
- **Terminal:** Schrift-Verzeichnis je Zelle neu gelesen (`beize-draw/src/text.rs:183`).
- **NVK:** Tabelle im Shader las Unsinn (Index belegt im Bereich) – Treiberfehler erschlossen,
  Reproduzierer auf Hardware fehlt; Kommentare in `quad.frag`, `backdrop.frag`, `quad.vert`.
- **Tests:** der Dialog-Test wartet 26 s (prüft polkits Timeout echt).
- **VM / Smoke, je einmal:** 17.11. erster Start wartete auf
  `/dev/gpt-auto-root-luks`; 18.11. Terminal zeigte
  nur „/r“ (der Smoke zählt jetzt die IRQ-1-Bytes). Bei Rot zuerst `build/work/logs/boot` sichern.
- **Anmeldedialog:** Auswahl zwischen mehreren Admins per Menü fehlt (ADR 0031); der Cursor im
  Feld blinkt nicht. Im Smoke nicht abgedeckt: `CancelAuthentication` und die Warteschlange; das
  Klicken ins Terminal wartet fest 300 ms statt auf den Fokus.
- **Issues:** `gh issue list` (M3-Plan: #14, #17, #34, #35). xkeyboard-config bleibt 2.48 (#20).

## Beim Besitzer

- **Upstream senden:** Liste mit Stand je Patch und Bericht in `docs/upstream.md`.
- **Windows:** `nvlddmkm` 153 nach Messbauten zählen (`docs/hardware.md`); 0 seit 30.10. 22:23.
- Bilder, die ihm gefallen, in `D:\beize-ref\` sammeln; den Zeitpunkt für Apps installieren wählen.
- **Entscheidungen, die nur hier stehen:** Menüleiste über Vollbild darf dunkel satter/hell
  blasser wirken; fremde App-Symbole behalten ihre Form; Apples Icons und „macOS-Look“-Sets tabu
  (VISION); Kontrollzentrum-Pille grau 34 %, Menüleiste weiß 12 %, Menü-Glas 80 %;
  Animationswerte von 0.5.131, Alt+Tab-Ring 0,1 s, Schließen 0,2 s.
