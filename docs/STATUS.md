# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs` (ausgewertete in `archiv/`). Hier wird
ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (13.12.2026)

- **M3 Compositor:** Desktop mit Shell läuft auf dem PC des Besitzers (RTX 3070 Ti, NVK,
  2560×1440 @ 240 Hz). `main` ist 0.6. Messbau **0.5.141** (13.12., ausgewertet 13.12.,
  `D:\beize-test\results-20261213-171305`, Zweig `measure/desktop-0.5.141`): 0 fehlgeschlagene
  Units, alle Systembenutzer da, rtkit findet seinen Benutzer. **Daves Patch** (nouveau
  `no_zero_sized` für alle DP-Connectoren, statt unseres `kernel/patches/0001`) auf Hardware: 240 Hz,
  EDID 384 Bytes (3 Blöcke) über DP-1, nichts fehlt – Antwort an Dave steht aus (`docs/upstream.md`).
  **AirPods neu koppeln mit verlorenem Schlüssel** (an den AirPods zurückgesetzt): Zeile blieb unter
  „My Devices“ mit „Pairing…“, dann verbunden; die Anleitung im Skript nannte Escape zu spät.
  AVRCP: 51 `EVENT_VOLUME_CHANGED` gezählt. Der Messbau zeigte drei Fehler der Lautstärke-Anzeige
  und des Kontrollzentrums; (1) „blitzt ~3 cm tiefer auf, dann ohne Einblenden“ ist behoben
  (Regel 2 unten: ihr erstes Bild entstand vor dem Configure in 800×600), (2) „erscheint beim
  Start der Sitzung“ und (3) „ein Regler kam nach dem Öffnen“ sind offen (Regeln 1 und 3).
  Weggehen weiter nicht gemessen (am Platz des Besitzers überall Empfang).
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

0. **Auftrag für den nächsten Chat (Besitzer 13.12.): Stufe 1 ganz fertig, von den Ursachen her.**
   Nicht Fehler einzeln flicken, sondern die wenigen Regeln finden, die einmal richtig umgesetzt viele
   Fehler unmöglich machen (Kettenreaktion): Beize soll stabil laufen, weil der Code es so vorgibt.
   1. **Gesucht (13.12., Audit eines Agenten, am Quelltext nachgeprüft), vier Regeln:**
      - **Regel 2 – erstes Bild vollständig, Einblenden nur durch den Compositor: gebaut (13.12.).**
        Beize UI gibt eine Fläche erst nach ihrem Configure frei, nach einem Verschieben oder einer
        neuen Größe erst nach dem Configure, das darauf antwortet (`wl_display.sync`); der
        Compositor trennt einen Client, der vorher zeichnet, und beantwortet jede neue Anfrage
        eines Panels. `beize_shell_v1.fades` statt Namens-Erkennung und eigener Einblendung
        (ADR 0032). Weggefallen: `bar_shown`, `dock_shown`, `open_moved`, `configured` der
        Dialoge, die eigene Einblendung der Anzeige samt Fix aus 0.5.140. Smoke prüft die Zeile
        `panel shown level 340x88 at 920,32`; Gegenprobe ohne die Regel rot (Protokollfehler).
        Daraus mit Regel 3 erledigt: das Kontrollzentrum öffnet mit den Werten, die die Abos
        ständig halten; beim Öffnen wird nur ein Dienst ohne Antwort sofort gefragt und die
        Helligkeit eines Monitors neu gelesen (DDC meldet die eigenen Tasten des Monitors nicht;
        der Regler gleitet zum neuen Wert).
      - **Regel 1 – nur eine Ursache löst aus: gebaut (14.12.).** Die Anzeige erscheint bei
        einer vom Nutzer gewollten Änderung (PipeWires `save` an der Route, gelesen von einem
        eigenen Client des nativen Protokolls in `sound/routes.rs`, ADR 0035 §5), nie beim
        Wiederherstellen oder für einen Anfangswert; die Tasten zeigen sie selbst, auch an der
        Grenze. `control.rs` vergleicht keine Werte mehr. Smoke `sound`: keine Anzeige vor der
        ersten Änderung, `pactl` zeigt sie, `pw-cli` ohne `save` nicht (mit dem alten Code rot).
        Offen: mit AirPods prüfen, ob Bluetooth sie ungewollt zeigt (ADR 0035 §5, „Lücken“).

      - **Regel 3 – kein stilles Aufgeben: Teil 1 gebaut (13.12.).** `beize_varlink::follow`
        fragt ein Abo (Geräte, WLAN, Helligkeit) immer wieder, nach 1 s bis 60 s wachsender Pause
        (ADR 0035); die Shell legt keins mehr beim Öffnen des Kontrollzentrums neu an. Smoke: der
        Gerätedienst geht samt Socket und kommt wieder, die Shell meldet die Kette erneut;
        Gegenprobe (altes Aufgeben) im Unit-Test rot. **Teil 2 gebaut (13.12.):** die Regel steht
        einmal in `beize_varlink::retry` (getestet); nach ihr verbinden sich auch Bluetooth und Medien
        neu, wenn ihr Bus wegbrach (vorher für immer `None`), und `Follower` liest BlueZ' und iwds
        Objekte nach gescheitertem `GetManagedObjects` wieder. Diese Wege haben keinen eigenen Test
        (ein Bus müsste wegbrechen); getestet ist die Regel selbst. **Teil 3 gebaut (14.12.):** Ton
        und Netzwerk nach derselben Regel. Vorher gab der Ton auf, wenn der neue Versuch vor der
        ersten Antwort scheiterte (kein Ton bis zum nächsten Kontrollzentrum), und das Netzwerk
        zeigte nach einer gescheiterten Frage „offline“ bis zur nächsten Änderung von networkds
        Dateien. Smoke `sound`: pipewire-pulse samt Socket weg und nur der Socket zurück, networkd
        samt seinen vier Sockets ebenso; beide mit dem alten Code rot. Ohne `CONTEXT_NOFAIL`: damit wartete libpulse
        auf eine Ansage des Servers über D-Bus, die ein per Socket gestarteter nie macht. **Teil 4 gebaut (14.12.,
        Besitzer):** ein Dienst, der nicht antwortet, ist ein Zustand mit Grund – die Kachel
        ausgegraut, „Service Not Responding“ (ADR 0028 §5), ein Klick fragt sofort; zu lange Zeilen
        laufen nach 1 s Ruhen des Zeigers durch. Smoke `sound`: Gerätedienst, networkd und Ton
        melden „not responding“ und zurück, die Netz-Kachel läuft und fragt per Klick; mit dem
        alten Code rot. Galerie `control-center`: `control-center-failing*`. Regel 3 fertig bis auf
        Medien (Sitzungsbus) und Helligkeit (ohne Dienst keine Reihe). **`boot-health` gebaut (13.12., Besitzer: zurückrollen, wenn
        wirklich etwas schiefläuft):** schlecht ist auch eine Unit der Liste in einer
        Neustart-Schleife, eine nie gestartete, die etwas Laufendes will, und eine gestoppte (ADR
        0020); Smoke `update` mit einer Neustart-Schleife, mit dem alten Skript rot.
        Fehlende Systembenutzer gehören zum Selbst-Heilen (Stufe 5 unten).
      - **Regel 4 – eine Quelle je Wert: gebaut (14.12.).** Die Lautstärke steht nur im
        Ton-Modell (`Sound::now`, nimmt einen gesetzten Wert sofort); die Shell hält keine von
        Hand abgeglichene Kopie mehr (`sound_now` war in `set_volume` und `hud_slide`
        mitgeschrieben), nur was das Journal zuletzt sagte; `volume_shown` gleitet nur dorthin.
        Ein anderer Ausgang (neue Kopfhörer, ein gewählter) setzt seinen Pegel, statt vom alten
        zu gleiten (`sound::same_output`; Unit-Test, mit der alten Regel rot). Bleibt im Modell,
        weil es dort hingehört: die Echo-Abwehr `own` (eine ältere Antwort des Servers schiebt
        den Regler nicht unter dem Finger zurück). `follows()` (neue Bluetooth-Kopfhörer spielen
        sofort) ist Verhalten nach ADR 0035 §2, keine zweite Quelle.
   2. **Umsetzen** in dieser Reihenfolge (alle vier fertig), je mit Test, der vor dem Fix rot
      ist (Smoke: keine Anzeige beim Start der Sitzung, kein Regler nach dem ersten Bild,
      abgestürzter Dienst kommt wieder). Review-Regel aus CLAUDE.md für jeden Patch.
   3. **Messbau 0.5.142 gebaut (14.12.)**, Zweig und Tag `measure/desktop-0.5.142` (nur lokal):
      `main` mit allen vier Regeln, Kernel wie `main` (Daves Patch ist gemessen, ohne ihn).
      `ci/measure.sh finish` lief durch (Bau, ganzer Smoke grün); das Skript ist mit `bash -n`
      geprüft, nicht in der VM durchgespielt (es fragt). `hw-test.sh` zeigt je Teil alle
      Schritte vor dem ersten und misst: (1) keine Anzeige beim Start der Sitzung, (2) das
      Kontrollzentrum öffnet mit seinen Werten, (3) die Anzeige bei Stiel, Tasten (auch bei
      100 %) und App (`pactl`, jetzt auf dem Stick), nicht beim Kommen der AirPods, (4) Weggehen.
      **Als Nächstes der Besitzer:** `git switch measure/desktop-0.5.142 && ./bz release`
      (1Password), dann „Release fertig“ – Claude: `ci/measure.sh stick` (zurück auf `main`),
      Ablauf `docs/hardware.md` ab B. Danach auswerten; ist alles gut, ist Stufe 1 fertig,
      weiter mit Punkt 2.

1. **ADR 0035 zu Ende** (Board des Besitzers: ASUS ROG Strix Z790-F, ALC4080 per USB,
   AX211). Bausteine sind geprüft (`follow`, `Following`, `polkit::Check`; Gutachten 2.12. ganz
   eingearbeitet, kein zweites am Ende der Stufe).
   - **Offen aus der Untersuchung 11.12.:**
     1. **Start**: scheitert `boot-health`, sagt es niemand (kommt mit den Mitteilungen, C1); ein Hänger
        ohne Panik braucht den Hardware-Watchdog (nach dem Messbau prüfen, ADR 0020).
     2. **Upstream (Einzelheiten `docs/upstream.md`):** iwd v2 an die Liste (13.12.); #45397
        geschlossen, unser Test von yuwatas #45405 dort kommentiert; #44842 wird nach dem nächsten
        Release gemergt. **Beim Besitzer:** #45396 dritte Fassung hochladen (siehe upstream.md),
        Dave antworten (240 Hz mit seinem Patch). Danach warten (frühestens nach 4–6 Wochen nachfassen).
        In Beize danach `recipes/patches/systemd/0003` auf die dritte Fassung bringen (mit Gate). Im Smoke beobachtet, nicht
        Beizes Sache: iwds AP-Modus ließ nach Stop/Start das alte Passwort zu; ein bekanntes WPA3-Netz nimmt iwd
        nicht als WPA2. Echter Router beim Messbau: Handy-Hotspot mit WPA3, Passwort am Handy ändern.
     Später, für den Release (Firmen): WPA2/WPA3-Enterprise (802.1X), heute tut ein Klick nichts (`wifi.rs` `press`).
     Mit C3: Dialoge über ihrem Fenster (`set_parent`), xdg-activation mit dem Serial des Klicks oder aus einem
     Menü, relative-pointer und pointer-constraints für Spiele.
   - **Stufe 5:** Messbau 0.5.141 ausgewertet. Offen danach:
     - **Selbst heilen** (Besitzer 12.12.: keine stillen Fehler): `beize-boot-health` prüft, dass
       jeder Benutzer aus `sysusers.d` existiert, legt fehlende an und sagt es im Journal (das
       neu Fragen der Shell ist mit Regel 3 gebaut); was nicht heilt, zeigt das Modul mit Grund, später als Mitteilung (C1).
     - **Supervision Timeout upstream:** Antwort in Chen Zhangs Thread vorbereiten (`docs/upstream.md`),
       vorher BlueZ' `mgmt-tester`/`l2cap-tester` mit Patch 0005, neuer Testfall in `mgmt-tester`.
     Für den nächsten Messbau (`hw-test.sh` auf dem Messzweig): die drei Popup-Fehler (Punkt 0)
     erneut; **Weggehen** an einem anderen Ort (btmon `Disconnect Complete` etwa 5 s nach dem
     Abreißen, Ton zurück auf dem EDIFIER). `kernel/patches/0001` ist auf `main` noch drin; ob Daves
     Patch es ersetzt, entscheidet seine Antwort.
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
  5 s (wie Android und das iPhone, gemessen 0.5.140), Kernel-Patch 0005 bringt ihn zum Controller;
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
- Kontrollzentrum-Module: das Raster blendet beim Öffnen bis zur Hälfte des Wachsens aus, beim
  Zurückgehen in der zweiten Hälfte des Schrumpfens ein, samt Glas (`beize_glass_v1.set_opacity`,
  je Fläche eine Multiplikation im Shader); der Inhalt der Kachel kommt an ihrem Ort, Schließen
  0,15 s statt 0,2 s. Auf Hardware ungesehen: beim nächsten Messbau ansehen, GPU-Zeit im
  Pacing-Log mit 0.5.139 vergleichen (dort Median 0,15 ms, Blur 0,35 ms).
- Bluetooth, neu koppeln nach verlorenem Schlüssel: die Zeile steht mit „Pairing…“; ein Hinweis,
  das Gerät sichtbar zu machen (Etui-Knopf), wäre besser (Gutachten 12.12.).
- Galerie-Zustand des WLAN-Moduls mit Netzen (heute nur ohne WLAN-Gerät, mit Ethernet; Netze
  zeigt der Smoke `radio`, aber ohne Bild).
- Galerie wackelt (schon vor 0.5.139, auf 8209e7a nachgestellt): nach einigen Modulen geht ein
  Klick ins Kontrollzentrum daneben, ein Testfenster taucht kurz im Dock auf und wieder ab, das
  Kontrollzentrum schließt; mal beim Netzwerk-Modul, mal beim Ton-Modul im dunklen Durchgang.
- Feinschliff für den neuen Chat (Besitzer 12.12.):
  - Hover als ein System (Besitzer 12.12.): der Knopf des Reglers erst beim Überfahren, schnell
    eingeblendet, beim Ziehen mit Rasterung; Dock-Vergrößerung beim Überfahren; alle Elemente
    gleich. Gegen den Entscheid „Knopf auch in Ruhe“ (ADR 0035, 12.12.) abwägen: ohne Maus (Tastatur,
    Touch) braucht der Wert einen sichtbaren Griff; Vorbild prüfen (macOS 26 zeigt ihn in Ruhe).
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
- Vom Besitzer nach Messbau 0.5.139 (erledigt seither: Zahl beim Drücken, Gleiten bei Änderung von
  selbst; jedes Gerät behält seine Lautstärke schon):
  - Das Kontrollzentrum erscheint, während Elemente noch nachladen: 0.5.140 beantwortet, es waren
    die Regler beim ersten Öffnen (glitten von 0, behoben, siehe Stand). Ob das Kontrollzentrum
    selbst beim ersten Öffnen „schnell reinfliegt“ (Besitzer, „ähnlich wie das Popup“), ist nicht
    belegt: beim nächsten Messbau ansehen, sonst mit langsamen Animationen filmen.
  - Idee (Besitzer 12.12., für später): ein Status oben in der Mitte, wie die Dynamic Island,
    für Laufendes: Timer, AirDrop, Aufnahme, beim Verbinden der AirPods ihr Name mit Akku. Am
    Monitor ohne Aussparung reine Oberfläche, muss sich durch Inhalt lohnen; mit den
    Mitteilungen (C1) und eigenem ADR planen. Lautstärke bleibt oben rechts. Den Akku der AirPods
    bekommt Beize heute nicht (0.5.140: kein `Battery1`, nur A2DP); einen Gesamtwert gäbe es über
    HFP (PipeWire), links/rechts/Case nur aus Apples BLE-Werbung.
  - Eigenes Symbol für In-Ears (Besitzer 12.12., „morgen vielleicht“): zwei Ohrhörer nebeneinander,
    voneinander weggedreht, inspiriert von AirPods, nicht Apples Zeichen.
  - Lautstärke-Anzeige gebaut (`shell/hud.rs`, `control_center::Hud`, Galerie
    `control-center-level-*`): die Ton-Kachel allein oben rechts, wo das Kontrollzentrum öffnet,
    Zahl über dem Knopf, gleitet, bleibt 1,5 s, Klicks gehen durch. Auf Hardware abgenommen
    (0.5.140); ob macOS 26 genau so aussieht, ist nicht an einem Bild belegt (in `D:\beize-ref\`
    keins). Die Helligkeit nutzt dasselbe, sobald Tasten sie ändern (Laptops). Der Besitzer fand
    den Wechsel des Symbols im Knopf zum Kopfhörer „hektisch“: im Facelift überblenden.
  - Beim Trennen der AirPods springt die Vorgabe kurz über den HyperX (47 %) zum EDIFIER (WirePlumber
    wählt neu); mit dem Gleiten sieht man es kaum, prüfen, ob die Shell Zwischenstände zeigen muss.
- Zur Entscheidung des Besitzers: Tinte der transparenten Menüleiste (weiß auf hellem Grund
  2,3 : 1, bewusst wie macOS, ADR 0028 §3).
- **Liquid Glass im Dock** (Besitzer 10.12.): echt, mit Brechung, Spiegelung und Einfärbung, kein
  bloßer Blur, ohne viel Last (messen). Das frühere (156f655, entfernt in dda690c) wirkte nicht
  aus einem Guss. Wird es nicht richtig gut, bleibt das Glas von heute. Menüs bleiben, wie sie sind.
- Medien-Kachel: Play größer als Zurück und Weiter (heute alle 20 px), wie macOS.
- Die Bilder in `D:\beize-ref\` sind Anregung, keine Vorlage.

## Offen, mit Ort

- **PipeWire:** eine Lautstärke-Änderung an Bluetooth-Kopfhörern (AVRCP) kommt 200 ms später an
  (`TRANSPORT_VOLUME_TIMEOUT_MSEC`, `spa/plugins/bluez5/bluez5-dbus.c` ~3930, nur A2DP-Sink und
  BAP als Initiator; der Zeitgeber startet bei jeder Meldung neu). Seit „bluez5: add hardware
  volume support“ (80f6ddf52, 2021), ohne Begründung in Nachricht oder Code; vermutlich fasst er
  schnelle Folgen zusammen. Vor einer Frage an PipeWire belegen, was ohne ihn passiert (Echo der
  eigenen SetAbsoluteVolume?).

- **PipeWire, Bluetooth, zweimal (13.12., Smoke `sound`, auch auf dem Stand vor Regel 3):** 2,3 s nachdem der Smoke Bluetooth aus- und
  wieder einschaltete, warnte WirePlumber `spa.bluez5: device …: unexpected call, connected_profiles:00000004
  connected:0` (`bluez5-dbus.c` `device_connected` aus `spa_bt_device_add_profile` mit `BT_DEVICE_INIT`: ein
  Gerät hatte schon ein Profil verbunden, war aber noch nicht `added`; `-EINVAL`, das Gerät wird nicht
  angelegt). Zweimal in fünf Läufen an diesem Tag, in den 95 Start-Logs davor nie; Beizes Code ist
  nicht auf dem Weg. Welches Gerät und welche Reihenfolge, ist nicht belegt: gleich nach dem roten Lauf
  das Journal mit `bz debug --machine smoke-sound` und `journalctl -b <Boot-ID>` lesen (jeder
  `bz debug` ist ein neuer Start; der nächste Smoke installiert neu). Dann WirePlumber mit
  `spa.bluez5:4` im Smoke, dann upstream.

- **Bluetooth neu koppeln, Wettlauf (Smoke `sound` `lost_key`, 13.12. zweimal in sieben Läufen):**
  bluetoothd verbindet nach dem neuen Schlüssel selbst Profile (44,068 s „Device Security Level
  Changed“, A2DP/HFP-Versuche); 11 ms später ruft die Shell `Pair` („found again, pairing“), das nach
  17 ms mit `org.bluez.Error.AuthenticationFailed` endet; die Gegenseite koppelt dann ohne Beizes
  Dialog, und das Gerät ist verbunden. Der Smoke erwartet die zweite Frage und wird rot. Vermutlich
  derselbe Weg wie beim AirPods-Fall („Pairing…“ blieb stehen). Richtig wäre: `Pair` erst, wenn
  bluetoothd mit dem Gerät fertig ist, oder `AuthenticationFailed` bei laufender Verbindung als
  „verbunden“ werten – mit Regel 3/4 ansehen. Logs: `~/scratch/lost-key-authfailed.log`.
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
