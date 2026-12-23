# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs` (ausgewertete in `archiv/`). Hier wird
ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (23.12.2026)

- **M3 Compositor:** Der Desktop mit Shell läuft auf dem PC des Besitzers (RTX 3070 Ti, NVK,
  2560×1440 @ 240 Hz). `main` ist 0.6, letzter gemessener Bau **0.5.152** (23.12., nur Schlaf und Neustart).
- **Auf Hardware abgenommen:** Animationen (ADR 0032), Anmeldedialog (0031), Fokus (0030),
  Einrasten, Glas, Skalierung je Bildschirm (0034), Kontrollzentrum, Ton, Bluetooth und WLAN
  (0035, Stufen 1–4), Anmeldung mit „erst vorbereiten, dann umschalten“ (0036 §1), der neue Greeter
  und die Sperre mit echtem Schlafen (0036 §1.5, 0.5.146: 11 grün, gesperrt 35 ms vor dem Schlaf).
- **Gemessen mit 0.5.147** (22.12.: 10 grün, 1 rot): ab dem Kernel 10,1 s (Kernel 1,1, initrd 4,0, System 4,9), Greeter
  nach 8,5 s, er wartet auf nouveau. Davor Firmware 18 bis 27 s, je nach Zeit im F8-Menü. Passwort → Desktop
  1,28 s, schwankt um 0,3 s (0.5.146: 1,22 s am selben Tag, davor 0,98 bis 1,08 s): ein einzelner Lauf belegt keinen Gewinn.
- **Bauen, Prüfen, CI:** Zahlen, Regeln und was bewusst nicht gebaut
  ist, in `docs/werkbank.md`.
- **Upstream:** nur in `docs/upstream.md`.
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren (C3).

## Als Nächstes

**Reihenfolge:** erst, worauf alles Spätere steht, dann die Formensprache, dann die Systeme. Nach jeder
Stufe läuft Beize (`bz gate` grün). Erst fertig bauen, dann einmal von Grund auf gestalten (Phase D).

**Der Hänger beim Schlafen, Neustart und Ausschalten ist behoben** (Linux 7.3.11, gemessen am 23.12. mit 0.5.152, Logs
`~/hw-logs/results-20261223-195705-loop`): 270 Schlafrunden und 40 Neustarts mit nouveau ohne Hänger und ohne `type:45`. Mit 7.3.8
waren es 11 von 476 Runden; bei dieser Rate wäre null in 270 ein Zufall von 0,2 %.
- **Noch nicht gezeigt:** echter Schlaf (S3). Die Runden legen nur die Geräte schlafen (`pm_test=devices`). Der nächste Messbau prüft ihn mit.
- **Ursache:** Seit 7.3.8 (`0ff40b22`) ist BAR2 wirklich write-combining. Beim Sichern des Grafikspeichers (`r570_fbsr_suspend`) konnte
  die CPU über ein Objekt hinaus lesen; der GSP bricht dann alle Kanäle ab (`type:45`) und lehnt alles ab (`0x62`). Behoben durch
  `5a2bbd67`. Derselbe Fehler auf einer GA107:
  [lore](https://lore.kernel.org/nouveau/CAN-h+BK7BQqChriPBuq4dwcYq3wiSLLRTTcyuvnLZZT4LjT=Sw@mail.gmail.com/).
- **NVIDIAs Treiber** (620.85.02, 132 Runden): kein Fehler, aber kein gleicher Vergleich. Der Compositor lief dort nicht: Beim Setzen von
  2560×1440 @ 240 Hz kam `EINVAL` (Atomic Test), der Greeter gab auf; geschlafen hat eine fast leere Karte. Nicht wiederholen, die
  Frage ist beantwortet. Für später: Beize kann auf NVIDIAs Treiber rechnen, aber kein Bild zeigen.

**Als Nächstes: Messbau 0.5.153** (Speicher nach dem Schlaf, Tonchip, echter Schlaf), daneben das Startbild (1.4).
- **Danach, klein und getrennt:** Beim Neustart sichert nouveau den Grafikspeicher, obwohl ihn niemand zurückholt; `NVKM_POWEROFF`
  statt `NVKM_SUSPEND` spart das und die 200 ms Pause, wie bei NVIDIA. Erst upstream klären.
- **Korrekturen an nouveau** (`~/scratch/nvfix`, Branch `stop`; Patches in `~/scratch/nouveau-measure`) nicht nach `main`: Sie beheben Folgen,
  eine führt zum Absturz.
- **Die GPU greift nach dem Schlafen auf falschen Speicher zu** (`mmu fault`, `type:31`, Compositor): 15 von 36 Starts mit gelungenem Schlaf
  auf 7.3.8, 14 von 40 auf 7.3.11, 0 von 151 ohne Schlaf.
  - **Ursache (am Code und an den Logs belegt, der Fix noch nicht auf der Karte gelaufen):** `nouveau_bo_move` zeigt die Seitentabellen auf
    den neuen Platz und wartet erst danach auf die GPU. Nach dem Schlaf liegen die Bildschirmpuffer im Hauptspeicher; der erste
    Bildwechsel holt einen zurück, während die GPU noch hineinzeichnet. Alle 14 Fehler kamen 2 bis 4 ms nach dem ersten großen
    Neuzeichnen. Upstream in 7.4 dieselbe Reihenfolge.
  - **Patches** aus `measure/desktop-0.5.149` (passen auf 7.3.11): 0901 wartet zuerst, 0902 holt den Speicher zurück (behebt auch „dreimal
    langsamer“ unten, kostet einmal etwa 17 ms nach dem Aufwachen). Für upstream `~/scratch/agent-vram/0901-v2-draft.patch`: wartet auch vor
    `nouveau_ttm_tt_bind`. Erst durch einen Review-Agenten.
  - **Test**, umschaltbar über `vram_back` (0 alt, 2 nur warten, 1 nur zurückholen, 3 beides), nach jedem Durchgang der ganze Bildschirm
    neu: Auslagern ohne Schlaf 20-mal je 0 und 2; `pm_test=devices` 20-mal je 0, 2, 3; GPU-Zeit je MP vorher und nachher; echter S3 mit `rtcwake`, 3.
- **Tastatur, Maus und Bluetooth kommen spät** (Maus 1,6 bis 1,9 s, Tastatur 1,7 bis 2,0 s nach dem Greeter, auch ohne ST100; 40 Starts):
  - **Ursache:** Der Tonchip des Mainboards (ALC4080, `0b05:1a52`) braucht 4,4 s, weil `snd-usb-audio` jede Einstellung einmal schaltet
    (`sound/usb/stream.c:1257`, 141 Anfragen); die anderen USB-Töne brauchen je 4 bis 15 ms. Alles andere wartet dahinter.
  - **Weg:** `QUIRK_FLAG_SKIP_IFACE_SETUP` für `0b05:1a52` (gibt es im Kernel schon für andere Geräte), gerechnet 3,4 s weniger. Im
    Messbau prüfen, auch Wiedergabe, Aufnahme und Ratenwechsel; dann Zeile in `quirks.c`, upstream.
  - **Dahinter:** Ein Ereignis, das zwischen dem udevd des initrd und dem des Systems ankommt, sperrt in udev alle USB-Geräte (erschlossen;
    Beweis: ein Start mit `udev.log_level=debug`, „blocked by SEQNUM“). Fenster offen seit `d188b29`.
  - Nichts misst „Greeter sichtbar → Maus und Tastatur nutzbar“; gehört in Hardware-Test und Smoke.
- **Greeter und kaputte GPU:** `beize-devicesd` (`scan.rs`) hält eine GPU ohne Bild für „startet“, solange udev irgendetwas tut; der Greeter
  wartet ohne Zeitgrenze. Je GPU entscheiden.
- **Stopp-Grenzen:** Compositor, Shell, Greeter und Sperre haben systemds 90 s. 5 bis 10 s, mit VM-Test.
- **Ein totes USB-Gerät hält den PC wach:** Der Empfänger der Tastatur (am Hub des ST100) antwortete nicht mehr, und `hub_event` wartet länger
  als 20 s; das Einfrieren scheitert (7 Fälle). Der Kernel gibt nach gut 60 s auf (gerechnet). Weg: `hub_port_connect` bricht zwischen
  zwei Versuchen ab, sobald eingefroren wird; erst upstream klären. In Beize: einmal neu versuchen und es sagen.
- **Ruckeln nach dem Zoom:** Der Mauszeiger lief kurz mit etwa 3 Bildern pro Sekunde (Besitzer), der Takt der Bilder war gut
  (389 in 1,63 s, 4 spät). Zwei Spuren, unbewiesen: Der neue Compositor meldet alle Eingabegeräte erst 0,53 s nach dem
  ersten Bild als neu; DDC/CI fragt 0,8 bis 0,9 s danach die Helligkeit ab, über denselben Anschluss. Das Dock von unten fällt kaum
  noch auf, weil sich der Hintergrund seit `9a77f12` gleichzeitig bewegt.
- **Nach dem Hänger, vom Besitzer freigegeben (23.12.): Agenten durchsuchen ganz Beize** (auch das Testprogramm) nach Code, der Hänger, Ruckler oder
  späte Geräte verursachen kann. Sie bekommen Hänger, Mausruckler und Tastatur als Beispiele mit. Falscher Code wird
  verbessert, auch wenn er nicht als Ursache bewiesen ist. „Mit Absicht so“ im Code oder in den Dokumenten entlastet
  nicht: Was bringt es dem Nutzer, was kostet es ihn, geht beides ohne den Nachteil?
Danach Startbild und schneller Start (1.4, 1.5).

0. **Offen aus dem Überblick** (die Prüfung von ganz Beize ist gemacht: `docs/berichte/last-ganz.md`):
   - **Tests:** Entscheidungen prüft man ohne VM, in jeder Reihenfolge (belegt an `beize-login`, 1.6). Offen: ob das
     auch Menüs und Animationen trägt, mit künstlicher Uhr, und eine feste Schnittstelle (was liegt wo, auch für
     Screenreader) statt Logtexten.
   - **Gestaltung:** Der Greeter wurde nach Funktion gebaut, die Gestaltung auf Phase D verschoben; der Besitzer
     findet ihn hässlich. Vorschlag: Sichtbares wird gestaltet, wenn es gebaut wird: Vorbild, Entwurf als Bild,
     Freigabe, erst dann Code; am Ende Galerie und Gutachten. Passt das zu Phase D, oder ersetzt es sie?
   - **Regeln:** Was sich prüfen lässt, wird eine Prüfung; was niemand prüft und niemand braucht, geht.

**Maßstab für Last (Besitzer 21.12.):** nicht „so gut wie andere“, sondern das physikalische Minimum; flüssig auch auf
UHD-Grafik von 2018. Eine Animation kostet nur ihre bewegte Fläche (GPU-ms je MP nahe der Bandbreite der Karte;
Dialog 600×400 auf UHD 620 ≈ 0,1 ms); was auf eine Hardware-Ebene passt, kommt dorthin und kostet keine GPU (wie der
Zeiger; Vorbild Core Animation, ChromeOS). Aussehen bleibt Pixel für Pixel gleich, jeder Schritt mit Messung vorher und
nachher. Wer Animationen abschalten würde, soll an ihnen nichts merken.
   - F1 bis F4 sind gebaut und auf Hardware gemessen (`docs/berichte/last-gpu.md`). Offen: F5, Hardware-Ebenen (kein
     Direct Scanout). F0: Intel und AMD laufen noch nicht auf der GPU; Absicht des Besitzers: die Treiber kommen mit dem
     Release (#17), bis dahin misst die NVIDIA mit niedrigem Takt die schwache GPU.
   - Start, Anmeldung und Speicher (`docs/berichte/last-ganz.md`): gebaut nach 0.5.147, auf Hardware misst es Messbau 2.
     Später: ein Programm für Shell, Terminal und Anmeldung (~4 MiB).

1. **Anmeldung und Sperre fertig** (ADR 0036, Reihenfolge mit dem Besitzer 17.12.):
   1. Entschieden (21.12.): Das Passwort der Anmeldung öffnet den Schlüsselbund, gesperrt bleibt er offen
      (ADR 0036 §1.5). Gebaut wird er mit den Apps (4); bis dahin erreicht das Passwort kein PAM-Sitzungsmodul.
   2. Design-Agent für Greeter und Sperre, der Besitzer gibt frei. **Wünsche (17. und 19.12.):** Es
      fehlt Gewicht; eine echte Komposition statt „alles steht überall“. Oben die Leiste des Desktops,
      nur Anzeige: Netz, Tastatur-Kürzel mit Symbol (nur hier), später Akku. Uhr und Datum groß, Tage
      abgekürzt. Unten zuerst das Profil; das Passwortfeld kommt mit Klick, Leertaste oder Tippen.
      Ausschalten und Neustarten auffindbar, ohne zu stören; Platz für Mitteilungen. An- und Abmelden
      mit einem Übergang, der Gewicht hat, und beim Abmelden ein Zeichen, dass der Klick ankam.
      Vorbilder `~/hw-logs/stick-20261223/beize-ref/` (`Sperrbildschirm.jpg`, `sperrbildschirm-pinjpg.jpg`).
   3. Greeter und Sperre stehen, vom Besitzer auf Hardware abgenommen (21.12.; Uhr danach von 196 auf
      168 pt bei 1440). Offen:
      - Der Zeiger beginnt in jedem Compositor (Greeter, Desktop) in der Mitte des Bildschirms, wie bei
        GNOME und KDE; keine Übergabe (Besitzer 21.12.). Auf dem PC ansehen.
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
      durchgehen) steht seit dem 22.12. auch hinter der Sperre
      (`os/beize-compositor/src/lock/logic.rs`; Bildschirm-aus war schon so); als Nächstes die Fenster.
2. **Updates übers Internet** (C4, #15): vor den Apps (Besitzer 20.12.: „die nerven immer sonst“).
   Anforderungen in ADR 0020, „Noch zu bauen“; dazu: Sie nerven nicht. Laden und Vorbereiten im
   Hintergrund, kein erzwungener Neustart, kein Fenster, das unterbricht, kein Wartebildschirm. Danach eine
   unabhängige Prüfung (Code und Oberfläche getrennt) und ein schlankeres Image (Größe je Paket).
3. **Große Schlussprüfung** (Besitzer 19.12.), erst wenn 1 und 2 stehen: Bericht an ihn (was ist messbar
   besser, welche Nachteile), dann Agenten über ganz Beize: Dokumente und ADRs gegen den Code,
   Architektur, Leistung, ob Ursachen behoben oder verdeckt sind, ob zu viel Eigenes da ist.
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
  - Zwei Patches (erst warten, dann zurückholen; vom Review-Agenten geprüft, seine Einwände eingebaut) und der Messcode
    liegen in `~/beize-mess/kernel/measure`, übersetzt, auf der Karte nie gelaufen. Im Betrieb abschaltbar
    (`vram_back`), Auslagern ohne Schlaf (`evict_vram`), und nach einem Fehler sagt nouveau, welcher Speicher an der
    Adresse liegt. Der Test schläft zehnmal je Einstellung von selbst.
  - Behoben: Nach einem verlorenen Grafikgerät bleibt der Bildschirm an (vorher sekundenlang schwarz).
- **Messbau 2, erster Lauf (22.12., Logs `~/hw-logs/results-20261222-221854`): Hänger beim ersten Schlaf.**
  - Gemessen: Passwort → Desktop 0,63 bis 0,89 s (fünfmal; 0.5.147: 1,28 s), Greeter nach 6,6 s (8,5 s).
  - Zehnmal Auslagern ohne Schlaf, mit und ohne Fix: kein Fehler. Ob der Fix die Geschwindigkeit zurückbringt, ist nicht
    belegt: Die Zeilen im Terminal ergaben kaum Werte „GPU per MP“.
  - `sleep 1 fix 1`: gesperrt, eingefroren, „Performing sleep operation“, danach nichts mehr. Der Besitzer: Lichter an, erst
    kein DP-Signal, dann keine Reaktion, nach 4 min Reset. Kein Absturzbericht in pstore. Der Hänger liegt also im
    Schlafenlegen der Geräte oder im Aufwachen. Der Fix war an, ist aber eher nicht die Ursache: Neustart, Ausschalten und
    Schlafen gehen durch dieselbe Funktion (`nouveau_do_suspend`: erst Bild aus, dann Karte), und zwei Neustarts hingen
    schon davor (15. und 19.12., unten); laut Besitzer kam es auch sonst vor. Kein Fix nach `kernel/patches/`, bis das
    geklärt ist, und vorerst nicht schlafen legen.
  - Seit dem 22.12. endet so ein Hänger von selbst und nennt das Gerät (`CONFIG_DPM_WATCHDOG`, 120 s, ADR 0020; Smoke
    `hanging-sleep`).
  - **Nächster Messbau, der Besitzer dabei:** `/sys/power/pm_test` = `devices` viele Male (legt nur die Geräte schlafen, wacht
    nach 5 s selbst auf), ohne und mit Fix; erst danach ein echter Schlaf. Jeder Schritt vorher auf der Platte.
- **Vom Besitzer gesehen (0.5.148):**
  - Der Zeiger beginnt im Desktop oben links. Ursache belegt: `input::start` steht nur in `first_screen`; ein im
    Hintergrund vorbereiteter Desktop kommt dort nicht vorbei (im Journal nennt nur der Greeter seinen Platz). Die VM
    bereitet nie vor, darum war der Test grün. Behoben; geprüft bei der zweiten Anmeldung
    (`screen_goes_off`), die auch die VM vorbereitet.
  - Beim Anmelden fror das zoomende Hintergrundbild kurz ein und sprang. Belegt: Der Greeter ließ es in 1,2 s zurück, der
    Desktop übernahm schon nach 0,6 bis 0,75 s, stand 110 bis 170 ms und begann ohne Zoom. Behoben (Besitzer 22.12.: Der
    Zoom darf mit dem Desktop beginnen): Es bleibt nah stehen, bis das erste Bild des Desktops da ist. Am PC ansehen.
  - Beim Abmelde-Dialog vielleicht ein kurzes Flackern oben und unten. Ursache offen.
- **Messbau 2** misst die Funde aus „Last und Größe von ganz Beize“. Passwort → Desktop mindestens fünfmal je Bau
  am selben Tag, sonst verdeckt die Schwankung den Gewinn.

- **Netze gegen Hänger** (ADR 0020), noch zu messen: echte Wächterfrist (iTCO startet evtl. erst beim zweiten Ablauf neu), ob der
  Timer nach einem guten Neustart weiterläuft (er träfe Windows).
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
- **Später am Testsystem** (Besitzer 20.12.: muss sein, hält Beize aber nicht auf). Bis dahin wird am
  Testsystem nur geändert, was einen Fehler verdeckt oder falsch Alarm schlägt:
  - Ein frischer Agent baut Fehler ein und sucht Fallen: altes Abbild, falscher Stand im Bericht, Reste nach einem
    Abbruch, Tests, die grün sind, ohne etwas geprüft zu haben (so einer am 22.12.: ein Programm, das nicht lief,
    galt als ruhig). Ohne Gegenprobe: der Stand im roten Bericht, der Hinweis von `bz debug --machine smoke-…`.
  - Leistenmenüs (`menu bar menus:` hat keine Namen) und Fensterknöpfe nach Namen; Rot sagt immer „Beize“
    oder „Testsystem“; Fristen an einer Stelle; eine Regel für `sleep` in Gastbefehlen und für Schritte
    vor `&&` oder einer Pipe. Am besten, wenn die Stellen ohnehin angefasst werden.
  - Echte Grafikkarte in der VM: In WSL ist `renderD128` nur ein Ersatzgerät (`faux_driver`), und dem QEMU
    des Buildroots fehlen die GL-Module. Es bleibt beim Prozessor.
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
