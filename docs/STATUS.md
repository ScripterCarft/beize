# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs` (ausgewertete in `archiv/`). Hier wird
ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (22.12.2026)

- **M3 Compositor:** Der Desktop mit Shell läuft auf dem PC des Besitzers (RTX 3070 Ti, NVK,
  2560×1440 @ 240 Hz). `main` ist 0.6, letzter Messbau **0.5.147** (22.12.).
- **Auf Hardware abgenommen:** Animationen (ADR 0032), Anmeldedialog (0031), Fokus (0030),
  Einrasten, Glas, Skalierung je Bildschirm (0034), Kontrollzentrum, Ton, Bluetooth und WLAN
  (0035, Stufen 1–4), Anmeldung mit „erst vorbereiten, dann umschalten“ (0036 §1), der neue Greeter
  und die Sperre mit echtem Schlafen (0036 §1.5, 0.5.146: 11 grün, gesperrt 35 ms vor dem Schlaf).
- **Gemessen mit 0.5.147** (22.12.: 10 grün, 1 rot): ab dem Kernel 10,1 s (Kernel 1,1, initrd 4,0, System 4,9),
  Greeter sichtbar nach 8,5 s (0.5.146: 8,5 bis 8,8), er wartet auf nouveau. Davor Firmware 18 bis 27 s, je nach
  Zeit im F8-Menü, Loader 0,6. Passwort → Desktop 1,28 s; am selben Tag mit 0.5.146 1,22 s, davor 0,98 bis
  1,08 s: Es schwankt um 0,3 s, Ursache offen; ein einzelner Lauf belegt hier keinen Gewinn. Rot: der
  Grafikfehler nach dem Aufwachen (unten).
- **Bauen, Prüfen, CI** (Rettungsplan, Dezember 2026): Zahlen, Regeln und was bewusst nicht gebaut
  ist, in `docs/werkbank.md`.
- **Upstream:** nur in `docs/upstream.md`.
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren (C3).

## Als Nächstes

**Reihenfolge:** erst, worauf alles Spätere steht, dann die Formensprache, dann die Systeme. Nach jeder
Stufe läuft Beize (`bz gate` grün). Erst fertig bauen, dann einmal von Grund auf gestalten (Phase D).

**Als Nächstes:** Startbild und schneller Start (1.4, 1.5), danach Messbau 2 (unten).

0. **Überblick** (Besitzer 20.12., eigener Chat; nach dem Entwurf der Anmeldung): einmal das Ganze
   ansehen statt einzelner Fehler. Nur lesen und messen, nichts umbauen. Ergebnis, zusammen höchstens
   drei Seiten: eine Karte (Teile, Techniken, Sprachen, was doppelt oder angehängt ist), ein fester Weg
   für neue Funktionen von der Idee bis zur Hardware, und höchstens drei Umbauten mit Zielzahl, Risiko
   und Rückweg; die gibt der Besitzer frei. Zu beantworten:
   - **Tests:** Fenster, Menüs und Animationen im Programm selbst prüfen, mit künstlicher Uhr, statt in
     der VM in echter Zeit? Eine feste Schnittstelle (was liegt wo, auch für Screenreader) statt
     Logtexten? Was bleibt der VM, was misst echte Hardware von allein? Am 19.12. verworfen ist nur, den
     Weg auf den Bildschirm ohne VM zu prüfen (`docs/werkbank.md`); ob das auch für Logik und Uhr gilt,
     ist offen und wird gemessen, nicht vermutet.
   - **Gestaltung:** Warum greifen die Regeln nicht? Der Greeter wurde nach Funktion gebaut, die
     Gestaltung auf Phase D verschoben; der Besitzer findet ihn hässlich. Vorschlag: Sichtbares wird
     gestaltet, wenn es gebaut wird: Vorbild, Entwurf als Bild, Freigabe, erst dann Code; am Ende
     Galerie und Gutachten. Passt das zu Phase D, oder ersetzt es sie?
   - **Regeln:** Was sich prüfen lässt, wird eine Prüfung; was niemand prüft und niemand braucht, geht.
**Last auf GPU und CPU** (Bericht 21.12. `docs/berichte/last-gpu.md`; Maßstab des Besitzers: flüssig auch auf
UHD-Grafik von 2018, ohne sichtbaren Verlust). F1 bis F4 sind gebaut und auf Hardware gemessen (0.5.147), keine Reste im Bild:
   - Apps melden (`os/beize-ui/src/damage.rs`) und zeichnen nur, was sich geändert hat: ein Buchstabe an
     der Sperre 0,017 statt 1,024 MP im Compositor (VM; das Wackeln 0,111); ein Buchstabe bei 2560×1440 auf lavapipe 6,9 → 2,1 ms.
     `beize-ui-test --partial` vergleicht im Gate Pixel für Pixel. `BEIZE_LOGIN_UI_LOG=debug` sagt je Bild
     Fläche, CPU und GPU.
   - Die Abdunklung (Sperre, Greeter, Leiste) steckt im Quad des Hintergrunds: ganzes Bild auf lavapipe
     5,4 → 4,1 ms, in Ruhe kein Pixel anders, unterwegs höchstens eine Stufe (bis 4 Pixel um zwei).
   - Offen: F5, Hardware-Ebenen (kein Direct Scanout). F0: Intel und AMD laufen noch nicht auf der GPU;
     Absicht des Besitzers: die Treiber kommen mit dem Release (#17), bis dahin misst die NVIDIA mit
     niedrigem Takt die schwache GPU.
   - **Maßstab (Besitzer 21.12.):** nicht „so gut wie andere“, sondern das physikalische Minimum. Eine
     Animation kostet nur ihre bewegte Fläche (GPU-ms je MP nahe der Bandbreite der Karte; Dialog
     600×400 auf UHD 620 ≈ 0,1 ms); was auf eine Hardware-Ebene passt, kommt dorthin und kostet keine
     GPU (wie der Zeiger; Vorbild Core Animation, ChromeOS). Aussehen bleibt Pixel für Pixel gleich,
     jeder Schritt mit Messung vorher und nachher. Wer Animationen abschalten würde, soll an ihnen
     nichts merken.

**Last und Größe von ganz Beize** (Bericht 22.12. `docs/berichte/last-ganz.md`). Gebaut nach 0.5.147, auf
Hardware ungemessen (Messbau 2):
   - Start: Das initrd wartet nicht mehr auf USB (`without` in `images/initrd.toml`); VM mit 21 USB-Geräten:
     udevd endet in 11 statt 1.880 ms, Greeter nach 5,2 statt 7,2 s. Auf dem PC gemessen waren es 2,05 s.
   - Anmeldung: Eingabegeräte erst mit der Sitzung vorn (0,17 s), Vulkan einmal (0,08 s), Bildschirme nur neu
     gefragt, wenn udev etwas meldet (bis 0,04 s). Messbau 2: Passwort → Desktop, vorher 1,06 s; die Quirks von
     libinput (~11 ms) laden jetzt nach dem Umschalten.
   - Speicher: lavapipe mit LLVM nur ohne GPU (1,7 MB und 6 ms je Programm), `systemd-nsresourced` aus (6 MB).
   - Beize UI zeichnet kein Bild, das aussieht wie das letzte (117 von 834 im Greeter).
   - `CONFIG_BT_INTEL_PCIE` ist an, nie erprobt.
   - Verworfen: der zweite Hintergrund im Grafikspeicher bleibt (ohne ihn zwei späte Bilder beim Wechsel
     hell/dunkel, `0737df3`); `beize-compositor-check` bleibt bei jedem Start (Teil des Rückfalls, läuft neben
     nouveau); gconv bleibt. Später: ein Programm für Shell, Terminal und Anmeldung (~4 MiB).

1. **Anmeldung und Sperre fertig** (ADR 0036, Reihenfolge mit dem Besitzer 17.12.):
   1. Entschieden (21.12.): Das Passwort der Anmeldung öffnet den Schlüsselbund, gesperrt bleibt er offen
      (ADR 0036 §1.5). Gebaut wird er mit den Apps (4); bis dahin erreicht das Passwort kein PAM-Sitzungsmodul.
   2. Design-Agent für Greeter und Sperre, der Besitzer gibt frei. **Wünsche (17. und 19.12.):** Es
      fehlt Gewicht; eine echte Komposition statt „alles steht überall“. Oben die Leiste des Desktops,
      nur Anzeige: Netz, Tastatur-Kürzel mit Symbol (nur hier), später Akku. Uhr und Datum groß, Tage
      abgekürzt. Unten zuerst das Profil; das Passwortfeld kommt mit Klick, Leertaste oder Tippen.
      Ausschalten und Neustarten auffindbar, ohne zu stören; Platz für Mitteilungen. An- und Abmelden
      mit einem Übergang, der Gewicht hat, und beim Abmelden ein Zeichen, dass der Klick ankam.
      Vorbilder `D:\beize-ref\Sperrbildschirm.jpg`, `sperrbildschirm-pinjpg.jpg`.
   3. Greeter und Sperre stehen, vom Besitzer auf Hardware abgenommen (21.12.; Uhr danach von 196 auf
      168 pt bei 1440). Offen:
      - Der Zeiger beginnt in jedem Compositor (Greeter, Desktop) in der Mitte des Bildschirms, wie bei
        GNOME und KDE; keine Übergabe (Besitzer 21.12.). Auf dem PC ansehen.
      - Späte Bilder beim Wackeln der Sperre: weg. 0 von 1.178 (0.5.146: 98 von 203), GPU im Median 0,05 ms je
        Bild. Die ms je MP hängen nicht an der Ruhezeit davor (1,08 / 0,75 / 0,96 / 1,00 nach 54 / 4 / 57 / 21 s):
        den Takt als Ursache belegt das nicht.
      - Danach Passwort neu setzen mit dem Recovery-Key (§8); Sicherheitsschlüssel (FIDO2) prüfen. Fingerabdruck
      wartet auf einen Sensor (der Besitzer hat keinen; vor dem Kauf gegen die Liste von libfprint prüfen). Keine automatische
      Anmeldung.
   4. Startbild, Bild beim Herunterfahren, weiche Übergänge vom stehenden Bild: keine Logs mehr, sobald
      die Firmware das Bild abgibt (heute vor der Anmeldung sichtbar, beim Anmelden ~0,5 s schwarz).
   5. Schneller Start: gemeinsamer Pipeline-Cache, Wayland-Socket per systemd, Greeter-Manager vorab,
      GPU früher (nutzbar erst nach 8,7 s); der Greeter wartet auch auf eine zweite, langsame GPU.
      Danach Messbau und die Checkliste aus ADR 0036 gegen den Code.
   6. **`beize-login` arbeitet auf ein Ziel hin** (22.12., ADR 0036 §1.2). Vorher entschied jede Meldung für sich;
      der neue Test fand darin fünf Abläufe mit totem Bildschirm oder einer Anmeldung ohne Ende, alle mit einem
      Neustart des Aufsehers im falschen Moment. Derselbe Weg (Entscheidungen ohne Rechner, jede Reihenfolge
      durchgehen) passt als Nächstes auf Sperre und Bildschirm-aus im Compositor, dann auf die Fenster.
2. **Updates übers Internet** (C4, #15): vor den Apps (Besitzer 20.12.: „die nerven immer sonst“).
   Anforderungen in ADR 0020, „Noch zu bauen“; dazu: Sie nerven nicht. Laden und Vorbereiten im
   Hintergrund, kein erzwungener Neustart, kein Fenster, das unterbricht, kein Wartebildschirm. Danach eine
   unabhängige Prüfung (Code und Oberfläche getrennt) und ein schlankeres Image (Größe je Paket).
3. **Große Schlussprüfung** (Besitzer 19.12.), erst wenn 1 und 2 stehen: Bericht an ihn (was ist messbar
   besser, welche Nachteile), dann Agenten über ganz Beize: Dokumente und ADRs gegen den Code,
   Architektur gegen die Karte aus 0, Leistung, ob Ursachen behoben oder verdeckt sind, ob zu viel Eigenes da ist.
4. **Apps installieren** (C3): vorher Optionen mit Abwägung, dann ADR. Kein Store-UI, sondern ein
   verlässliches System: saubere Deinstallation, überwachte Updates, erkannte Lücken. **Nur offizielle
   Quellen der Hersteller.** Seine Apps: Thunderbird, Brave Origin, JetBrains Toolbox, Prism Launcher,
   Bruno, 1Password, Docker (Systemdienst). Zum Prüfen: Rezepte wie `recipes/*.toml`, Sandbox und
   Identität je App-Unit (`wp_security_context_v1` vor der cgroup-Erkennung), xdg-desktop-portal mit
   Beize-Backend, SBOM/CVE wie `bz cve`; schreiben wie beim Update: erst daneben, dann umschalten.
   Mit dieser Stufe: Dialoge über ihrem Fenster (`set_parent`), xdg-activation mit dem Serial des
   Klicks oder aus einem Menü, relative-pointer und pointer-constraints, gezogene Symbole
   (Drag-and-drop), Klick auf die Medien-Kachel holt die App, echte Spieler und Apps mit eigenem
   Schatten (GTK, Chromium) ansehen.
5. **Mitteilungen** (C1): `org.freedesktop.Notifications` in der Shell, auf Beize-Glas, mit dem
   allgemeinen Weg „eine Fläche geht mit ihrem Bild“. Damit sagt `boot-health` einen schlechten Start,
   und Dienste, die sich nicht heilen, melden sich.
6. **AirDrop und AirPlay nativ** (Besitzer 2.12.): nach 4 und 2, vor dem Facelift, eigenes ADR mit
   Belegen. Ohne App, eigene Dienste, Hardware bis ~20 € erlaubt. Erst AirDrop, dann AirPlay senden,
   zuletzt empfangen. **Null Last ohne Nutzung.** Nichts als „geht nicht“ abhaken: selbst belegen
   (Vorbild: Pixel 9/10).
   - AirDrop: BLE, AWDL, mDNS auf `awdl0`, HTTPS (`/Discover`, `/Ask`, `/Upload`). Zu belegen: was das
     iPhone bei „Jeder für 10 Minuten“ prüft; ob der AX211 AWDL neben der Verbindung kann (sonst
     USB-Stick, mt76) und ob iOS 26 Wi-Fi Aware nutzt; BLE-Filter im Controller (`AdvertisementMonitor1`).
   - AirPlay senden: Suche nur bei offenem Ausgabe-Menü, Ziel als PipeWire-Ausgabe. Empfangen:
     Socket-Aktivierung, HomeKit-Pairing, PTP; Spiegeln braucht „fp-setup“ (rechtlich prüfen,
     Entscheidung des Besitzers).
7. **Phase D, Facelift:** Auftrag und gesammelte Wünsche in `docs/facelift.md`, eigener Chat.

**Basis, mit dem Besitzer für M3 vereinbart:** BTF im Kernel (#14), Hardware-Unterstützung (#17), zram
und systemd-oomd (#34), nftables (#35). Für M4/M5: #16, #18, #19, #36, #38. WPA2/WPA3-Enterprise vor
dem Release für Firmen (heute tut ein Klick nichts, `wifi.rs` `press`).

**Eigener Eintrag im BIOS (Besitzer 20.12., nach der Abnahme des Testsystems):** Beize startet nur über
den allgemeinen Pfad `EFI/BOOT/BOOTX64.EFI` („UEFI OS“); der bleibt als Rückfall. Dazu ein Eintrag
„Beize“: aus dem laufenden System, nur wenn er fehlt, Windows nicht ungefragt verdrängt, ein Fehler hält
den Start nicht auf. Prüfen in der VM und auf dem ASUS-Board.

## Nächster Messbau (Besitzer misst, mit 1.2 oder später)

- **Grafik nach dem Schlafen** (0.5.147, Logs `~/hw-logs/results-20261222-190936`), zwei Befunde:
  - **Belegt: dreimal langsamer bis zum Neustart.** Vor dem Schlaf lagert nouveau den Grafikspeicher aus und holt
    ihn nie zurück (`nouveau_uvmm_bo_validate` nimmt den Hauptspeicher als gleich gut). Ein Buchstabe im Terminal
    mit 0.5.146: 0,09 ms GPU in jedem Lauf vor dem Schlaf, 0,30 ms in jedem danach. Auch in 7.4-rc5 so.
  - **Offen: der MMU-Fehler** (Art 0x0a, `UNSUPPORTED_APERTURE`) 90 ms nach dem Aufwachen, 1 von 2 Schlafläufen.
    Verdacht: Speicher am falschen Ort; Messbau 2 klärt es. Beim Lesen gefunden: `nouveau_bo_move` schreibt die
    Seitentabellen um, bevor es auf laufende GPU-Arbeit wartet. Ob das der Fehler ist, ist nicht belegt.
  - Zwei Patches (erst warten, dann zurückholen; vom Review-Agenten geprüft, seine Einwände eingebaut) und der
    Messcode liegen in `~/scratch/nvfix`, Zweig `v2` (übersetzt, nie gelaufen): beide im Betrieb abschaltbar
    (`vram_back`), Auslagern ohne Schlaf (`evict_vram`), und nach einem Fehler sagt nouveau, welcher Speicher an der
    Adresse liegt. Der Test schläft zehnmal je Einstellung von selbst.
  - Behoben: Nach einem verlorenen Grafikgerät bleibt der Bildschirm an (vorher sekundenlang schwarz).
- **Messbau 2** misst die Funde aus „Last und Größe von ganz Beize“. Passwort → Desktop mindestens fünfmal je Bau
  am selben Tag, sonst verdeckt die Schwankung den Gewinn.

- **Hänger beim Neustart** (15.12. und 19.12., 2 von 16 Neustarts auf 7.3.8; Ursache nicht bewiesen,
  Verdacht: `nouveau_drm_shutdown` macht ein volles Suspend; Bericht `docs/berichte/haenger.md`).
  Drei Netze sind gebaut (ADR 0020). Messen: echte Wächterfrist (iTCO startet evtl. erst beim zweiten
  Ablauf neu), ob der Timer nach einem guten Neustart weiterläuft (er träfe Windows), mindestens 25
  Neustarts, mit und ohne ST100 (seit 20.12. abgesteckt); beim Hänger die Q-LED ansehen und 10 min warten. Danach
  `/var/lib/systemd/pstore` und das Journal vom 19.12. holen. nouveau erst mit Protokoll ändern.
- **USB-Hub 1-10.4 steht 4,27 s** (alle USB-Audio-Proben nacheinander unter `register_mutex`): welches
  Gerät (Verdacht ALC4080) und welche Anfrage. Der xHCI-Trace von 0.5.143 ist noch auszuwerten.
- Wirkung von: RAM-Löschen parallel (0,66 s), iwd ohne feste Sekunde, `udevd`-Stopp ohne `usb_id`
  (Vorschlag an udev nach Beleg). TPM: „NV index space is exhausted“ in jedem Start, NV-Belegung prüfen.
- AirPods: Lautstärke im Ruhezustand (PipeWire hält sie bis zum Abspielen zurück; nehmen die AirPods
  `Volume` am ruhenden Transport an?), mit verlorenem Schlüssel neu koppeln (Kernel-Patches 0006 und 0007).
  Weggehen (Ton zurück auf den EDIFIER) erst vor dem Release.
- Kontrollzentrum: Raster und Glas beim Öffnen ansehen, GPU-Zeit mit 0.5.139 vergleichen (Median
  0,15 ms, Blur 0,35 ms); Helligkeit über DDC/CI (QEMU kann es nicht).
- NVK: 9 späte Bilder je Sitzung „GPU“ (Zeit bis zum ersten Zeitstempel je Bild, in Mesa).

## Offen, mit Ort

- **Compositor:** Popups eines Fensters liegen während des Trichters ungebogen am Ziel (`scene.rs`).
  Das Warten auf die Shell beim Start hat eine feste Grenze statt eines Konzepts (#40, mit 1.5).
- **Anmeldedialog:** Auswahl zwischen mehreren Admins fehlt (ADR 0031); der Cursor blinkt nicht. Nicht im
  Smoke: `CancelAuthentication` und die Warteschlange.
- **Ton:** gehaltene Lautstärketasten wiederholen nicht; pipewire-alsa ungeprüft (keine ALSA-App im
  Image); Exposition wie die Units kommen (rtkit 7,0, pipewire 7,4, pipewire-pulse 6,7, wireplumber
  7,4), eigene Härtung wäre ein eigener Schritt. libsndfile 1.2.2 hat zwei Lücken (IRCAM, IMA-ADPCM),
  erreichbar erst, wenn ein Programm im Image Dateien darüber öffnet.
- **Lautstärke-Anzeige bleibt selten aus**, wenn eine App die Lautstärke ändert (Gate 20.12., `sound`,
  einmal; Ursache offen). Rund 230 Versuche fanden es nicht: dazwischen fragendes Programm, frisches
  Gerät, frischer Server, Last. Die Shell nennt jetzt den Grund (`sound routes: …` im Journal); steht
  dort nichts, hat PipeWire die Route nicht gemeldet. Beim nächsten Rot zuerst dort lesen.
- **Bluetooth:** „Gerät vergessen“ mit den Einstellungen; eingehendes Koppeln prüft der Smoke nicht;
  kein Akkustand (kein UPower). In BlueZ vergisst `device_bonding_complete` (`device.c:7571`) die
  Anfrage, wenn das Gerät schon gekoppelt ist: nach einem Beleg upstream.
- **Bluetooth, zwei PCs richten den Musikkanal gleichzeitig ein** (`bluetooth`, 20.12. und 22.12.; im Test ist ein
  `bluetoothd` beide Seiten). Belegt am 22.12.: Beide schicken `SET_CONFIGURATION` im Abstand von 0,36 ms, eine lehnt ab
  („Stream End Point in Use“), die andere bekommt nie eine Antwort („No reply“ nach 4,6 s). Der Fall vom
  20.12. („Transport channel refused“) ist vermutlich derselbe, nicht belegt. Gelesen, nicht belegt: Es ist ein
  Fehler in BlueZ. `a2dp.c` hat je Verbindung ein `setup` für beide Richtungen; die eigene Anfrage überschreibt
  `setup->stream` der fremden, `auto_config` findet ihn nicht mehr und kehrt ohne Antwort zurück. Nächster Schritt:
  im Emulator nachstellen (`tools/a2dp-tester` o. ä.), dann je Richtung ein eigenes `setup`.
- **WLAN:** Einfügen und Caps Lock im Dialog; Schloss, Vergessen, Passwort ansehen mit den
  Einstellungen; der Smoke prüft nur den Admin. Aus und Neustart binnen 5 s geht verloren
  (systemd-rfkill speichert nach 5 s Ruhe, wie GNOME).
- **Medien:** kein Cover (braucht einen abgeschotteten Bild-Dienst, ADR 0035 §5).
- **Skalierung:** kein Gate-Szenario bei Faktor ≠ 1 (1,5 nur in der Galerie), bis das Facelift Fehler
  zeigt. NVIDIA über HDMI hat kein DDC/CI (nouveau mit GSP).
- **NVK:** eine Tabelle im Shader las Unsinn (Treiberfehler erschlossen, Reproduzierer fehlt; Kommentare
  in `quad.frag`, `backdrop.frag`, `quad.vert`).
- **Fehler anderer, nach einem Beleg upstream:** WirePlumber `g_closure_unref` und „Stale file handle“,
  wenn bluetoothd endet (der Smoke nimmt ihn nur im Zeitfenster von `lost_key` aus); `unexpected call,
  connected_profiles` in `bluez5-dbus.c` (13.12., zweimal); PipeWires 200 ms bei AVRCP
  (`TRANSPORT_VOLUME_TIMEOUT_MSEC`); logind speichert nach `session_stop()` das neue Display nicht;
  systemd-growfs `crypt_resize` EPERM bei jedem Start (harmlos, #22).
- **Testlücken:** `hanging-restart` ruft `beize-hang-ends` von Hand auf; `lost_key` erzwingt die
  Wettläufe nicht (Antwort auf `RemoveDevice` zu früh, `AlreadyExists`, bluetoothd endet beim Koppeln).
- **CI-Zeitbudget Start:** ab und zu ~1 s langsamer, wahrscheinlich der Runner. Die CPU steht seit 19.12.
  im Log: nach zehn Läufen nach Modell ordnen, dann das Budget begründen.
- **Seltenes, nur verfolgen, wenn es wiederkommt** (das Log bleibt in `build/work/logs/failed`): der
  Greeter kam 60 s nicht; erster Start wartete auf `/dev/gpt-auto-root-luks` (17.11.).
- **Rettungsplan, noch zu tun** (Auftrag `docs/tempo-auftrag.md`, wird nach der Abnahme gelöscht): nur die
  Abnahme: zehn Gates nacheinander, ein frischer Agent baut Fehler ein und sucht Fallen. Stand 20.12. abends:
  - Vierte Reihe auf `a688ee1`: acht von zehn (der Besitzer spielte nebenher), beide Rot lagen am Test und
    sind mit Gegenprobe behoben. BlueZ 0006 ist mit erzwungenem Fall belegt.
  - Offen: zehn Gates in Folge (`./bz gate --times 10`, etwa 45 min, wenn der Besitzer den PC nicht braucht
    und kein Chat im Repo arbeitet), der volle Lauf der CI (`gh workflow run ci.yml`), der frische Agent.
- **Später am Testsystem** (Besitzer 20.12.: muss sein, hält Beize aber nicht auf). Bis dahin wird am
  Testsystem nur geändert, was einen Fehler verdeckt oder falsch Alarm schlägt. Zehnerreihen nur, wenn der
  Besitzer den PC nicht braucht:
  - Leistenmenüs (`menu bar menus:` hat keine Namen) und Fensterknöpfe nach Namen; Rot sagt immer „Beize“
    oder „Testsystem“; Fristen an einer Stelle; eine Regel für `sleep` in Gastbefehlen und für Schritte
    vor `&&` oder einer Pipe. Am besten, wenn die Stellen ohnehin angefasst werden.
  - Echte Grafikkarte in der VM: In WSL ist `renderD128` nur ein Ersatzgerät (`faux_driver`), und dem QEMU
    des Buildroots fehlen die GL-Module. Es bleibt beim Prozessor.
  - Upstream-Patches, Befunde eines Review-Agenten, jeder erst am Quelltext zu prüfen (`docs/upstream.md`):
    - BlueZ 0005 (sdpd): fertig, nur Wortlaut.
    - Kernel 0006: die andere Reihenfolge (Abbruch fertig, dann Connection Complete, `conn` schon weg)
      lässt die Verbindung weiter stehen; nur trennen bei `conn->abort_reason` und gültigem Handle;
      dieselbe Regel für LE und SCO bauen oder begründen; `Fixes: 16e3b6429159`; neu aus bluetooth-next;
      Tests in mgmt-tester.
    - BlueZ 0004 (Emulator): `match_acl_remote()` trifft auch LE-Verbindungen; `bool bredr` in
      `struct btdev_conn`; Beschreibung und Spec-Stelle (Vol 1 Part F 2.11) berichtigen; Tests.
    - iwd 0004: braucht noch den Review-Agenten. In allen Patches der volle Name des Besitzers.
  - 21 Issues einzeln: beheben, begründet schließen oder einer Stufe zuordnen. Anfangen mit #10, #39, #41
    (Eigenheiten der VM), #4, #5, #22; #12, #13, #20, #21 gehören zu Upstream.
- **Anmeldung, mit 1.3:** `beize-login` ruft systemd und logind synchron auf (bis 25 s je Aufruf). Ein hängendes
  PAM-Modul endet nach 120 s mit seinem Gespräch (`pam::STEP_LIMIT`, nur als Unit-Test geprüft).
- **Issues:** `gh issue list`. xkeyboard-config bleibt 2.48, bis es ein signiertes Archiv gibt (#20).

## Beim Besitzer

- **Upstream senden:** Stand je Patch und Bericht in `docs/upstream.md`.
- **Messbau** am PC, wenn er ansteht (oben). **Windows:** `nvlddmkm` 153 nach Messbauten zählen
  (`docs/hardware.md`); 0 seit 30.10. 22:23.
- Bilder, die ihm gefallen, in `D:\beize-ref\` sammeln.

## Entscheidungen, die nur hier stehen

- **Beizes eigene Apps ohne KI-Assistenten** (11.12., für Mail, Übersetzer usw.): klassische Werkzeuge,
  die der Nutzer selbst beherrscht und deren Bedienung man sieht. Stille, kleine, örtliche Helfer wie
  Code-Vervollständigung sind gut, KI-Agenten im Terminal auch. Nichts, was gegen den Nutzer arbeitet:
  keine Werbung, keine Popups (Vorbild Brave, nicht Chrome).
- Maßstab für alles (19.12.): sauber, modern, schnell, effizient, wenige Fehlerquellen, ausgewogen. Für den
  Endnutzer muss es sich immens schnell und fortschrittlich anfühlen (20.12.). Erst Beize einsatzbereit
  machen, dann gesammelt die Fehler; sofort nur, was Daten, Sicherheit oder die Arbeit trifft.
- Menüleiste über Vollbild darf dunkel satter/hell blasser wirken; fremde App-Symbole behalten ihre
  Form; Apples Icons und „macOS-Look“-Sets tabu (VISION); Kontrollzentrum-Pille grau 34 %, Menüleiste
  weiß 12 %, Menü-Glas 80 %; Animationswerte von 0.5.131, Alt+Tab-Ring 0,1 s, Schließen 0,2 s.
