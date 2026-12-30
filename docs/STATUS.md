# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs`, seit 27.12. alle gepackt: `archiv/results-….tar.zst`. Hier wird
ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (30.12.2026)

- **M3 Compositor:** Der Desktop mit Shell läuft auf dem PC des Besitzers (RTX 3070 Ti, NVK,
  2560×1440 @ 240 Hz). `main` ist 0.6, letzter gemessener Bau **0.5.168** (30.12.,
  „Nächster Messbau“).
- **Auf Hardware abgenommen:** Animationen (ADR 0032), Anmeldedialog (0031), Fokus (0030),
  Einrasten, Glas, Skalierung je Bildschirm (0034), Kontrollzentrum, Ton, Bluetooth und WLAN
  (0035, Stufen 1–4), Anmeldung mit „erst vorbereiten, dann umschalten“ (0036 §1), der neue Greeter
  und die Sperre mit echtem Schlafen (0036 §1.5, 0.5.146: 11 grün, gesperrt 35 ms vor dem Schlaf), Updates
  von selbst (0020, 0.5.158 → 0.5.159).
- **Gemessen mit 0.5.157 und 0.5.159** (24.12.): Greeter 4,7 s nach dem Kernel (0.5.155: 6,6), Sitzung → Desktop 0,6 s. Davor die
  Firmware mit 16 bis 27 s. Der Besitzer: „startete sehr schnell, das wollen wir behalten“ – jede Änderung am Start misst sich daran.
- **Vor den Apps: fertig** (Besitzer 24./25.12.): alles Offene an Sicherheit, CI, Unterbau und Hängern ist gebaut oder unten eingeordnet,
  dazu die Funde von zwölf Leseagenten über ganz Beize; am PC mit 0.5.160 gemessen.
- **Bauen, Prüfen, CI:** Zahlen, Regeln und was bewusst nicht gebaut
  ist, in `docs/werkbank.md`.
- **Upstream:** nur in `docs/upstream.md`.
- **Brave Origin** lässt sich installieren (`beize-app install brave-origin`, ADR 0039, Stufe 2) und lief am PC (26.12.); offen sind vier Funde (Punkt 4). **1Password** läuft
  und ist mit Brave gekoppelt (Stufe 3, in der VM geprüft).

## Als Nächstes

**Ziel (Besitzer 30.12.):** „Eine App, selbst wenn sie geheime Scripts hat, soll nie viel erreichen.“ Beize fragt wie Apple bei dem, was wichtig ist,
und sonst nie; keine App wird gesperrt, alle funktionieren. Stabil, ohne Tricks.
- **Gebaut (30.12.):** Apps sehen keine Kennung des Rechners und haben ein eigenes Netz, nur Brave behält das des Rechners; eine Prüf-App belegt es in
  jedem Lauf (ADR 0039 §3, mit dem, was sichtbar bleibt). Drei Leseagenten gingen darüber, ihre Funde sind behoben oder stehen hier.
- **Nächster Chat, in dieser Reihenfolge:**
  0. **Leistungsrunde** (Besitzer 30.12.: „alles butterweich bei 240 Hz, auch im Gefühl“; die Reihenfolge überlässt er Claude). Einzelheiten unter
     „Nächster Messbau“, 0.5.168:
     a) der Sprung der Liste beim Entsperren und ihre unscharfe Schrift;
     b) **Alt+Tab**: „hakelig“ und „ein bisschen hässlich“; Fenster öffnen, minimieren und Mitteilungen findet er sehr weich. Erst messen (Taste bis Bild, späte Bilder,
        Ring, lebende Vorschaubilder), dann beheben; danach zwei, drei Entwürfe als Bild, er wählt;
     c) der Start der Apps; „Quit“ beendet die App; ein Klick neben Mitteilungen oder Kontrollzentrum schließt sie nur und wirkt nicht mehr darunter (beides
        Claudes Entscheidung, dem Besitzer genannt; ADR 0028 anpassen);
     d) messen, wo Beize sonst Zeit und Strom braucht, auch gebremst auf ein Notebook von 2018.
     Vom Aussehen kommt hier nur Alt+Tab dran. Das große Facelift bleibt Phase D: Es fasst jede Fläche an, und die Fragen aus 1 und 2 sind neue Flächen dafür.
     Der nächste Messbau kommt nach 0 und 1 und misst beides.
  1. **Mikrofon vom Ton trennen** (heute gibt der Socket von `pipewire-pulse` beides und zeigt andere Programme mit Ton). Vermutlich ein zweiter Socket
     für Apps mit `client.access` und Regeln in WirePlumber, im Quelltext angelegt, nicht probiert. Dann die Frage danach, dann Kamera. Knöpfe und
     Dauer stehen in ADR 0039 §4; Wortlaut und Bild erst zeigen.
  2. **Heimnetz fragen:** Die Sperre steht. Zu bauen: merken, dass eine App dorthin will (die Absage der Firewall), fragen, dann öffnen.
     Zu entscheiden: alles zu Hause oder ein Gerät, wie es Apple macht (nachsehen).
  3. **Controller:** Apps haben heute kein `/dev/input`, auch Brave sieht keinen (gemessen). Nur Controller zeigen, nie Tastatur und Maus. Vor Prism.
  4. WLANs in der Nähe, Standort, Bluetooth, USB: erst, wenn eine App es braucht.
  5. Eine Stelle, die je App zeigt und zurücknimmt, was sie darf (Stufe 6).
- **Zum Schluss, wenn die Apps fertig sind:** Ein Agent schreibt ein Programm, das in der VM alles versucht, auszulesen und anzugreifen. Ergebnis:
  was unbemerkt durchkommt.
- **Offen an den Sperren** (was Apps weiter sehen, steht in ADR 0039 §3):
  - Die UUID des Dateisystems: ginge nur mit einem Kernel-Patch oder einem Vorschlag an den Kernel.
  - In einem Netz ganz ohne IPv4 (NAT64) versuchen Apps zuerst IPv4 und verlieren je Verbindung Zeit; nicht gemessen.
  - Manche Router zeigen ihre Oberfläche auch unter ihrer Adresse im Internet, dort erreicht sie eine App.
  - Dass eine IPv6-Adresse im eigenen Netz gesperrt ist, prüft kein Test: Die VM hat kein zweites Gerät darin.

**Reihenfolge:** erst, worauf alles Spätere steht, dann die Formensprache, dann die Systeme. Nach jeder
Stufe läuft Beize (`bz gate` grün). Erst fertig bauen, dann einmal von Grund auf gestalten (Phase D).

**Der Hänger beim Schlafen, Neustart und Ausschalten ist behoben** (Linux 7.3.11, gemessen am 23.12. mit 0.5.152, Logs
`~/hw-logs/results-20261223-195705-loop`): 270 Schlafrunden und 40 Neustarts mit nouveau ohne Hänger und ohne `type:45`. Mit 7.3.8
waren es 11 von 476 Runden; bei dieser Rate wäre null in 270 ein Zufall von 0,2 %.
- **Echter Schlaf (S3), 0.5.153:** 10 von 12 gut; beide anderen kamen vom Funkempfänger der Tastatur (unten), nicht von der Grafik.
- **Ursache:** Seit 7.3.8 (`0ff40b22`) ist BAR2 wirklich write-combining. Beim Sichern des Grafikspeichers (`r570_fbsr_suspend`) konnte
  die CPU über ein Objekt hinaus lesen; der GSP bricht dann alle Kanäle ab (`type:45`) und lehnt alles ab (`0x62`). Behoben durch
  `5a2bbd67`. Derselbe Fehler auf einer GA107:
  [lore](https://lore.kernel.org/nouveau/CAN-h+BK7BQqChriPBuq4dwcYq3wiSLLRTTcyuvnLZZT4LjT=Sw@mail.gmail.com/).
- **NVIDIAs Treiber** (620.85.02, 132 Runden): kein Fehler, aber kein gleicher Vergleich. Der Compositor lief dort nicht: Beim Setzen von
  2560×1440 @ 240 Hz kam `EINVAL` (Atomic Test), der Greeter gab auf; geschlafen hat eine fast leere Karte. Nicht wiederholen, die
  Frage ist beantwortet. Für später: Beize kann auf NVIDIAs Treiber rechnen, aber kein Bild zeigen.

**Start und Anmeldung sind fertig** (ADR 0036 §1.1; 0.5.157 am PC, 24.12., Logs `~/hw-logs/results-20261224-152315`: 11 von 11 der festen
Prüfungen grün). Der Besitzer: Schlafen „super smooth“, Aufwachen „direkt da“, Maus und Tastatur an der Anmeldung „direkt“. Offen bleibt:
- **Start: grau → schwarz → Anmeldung, bleibt so.** Das zweite Schwarz ist die Umstellung auf 2560×1440 @ 240 Hz, 0,13 s nach dem GSP. Der
  Monitor meldet nach 12 bis 17 ms ein gültiges Signal und bleibt trotzdem rund 1 s dunkel: Das ist seine eigene Zeit. Ihn wach zu halten
  (nouveau ohne D3) änderte für den Besitzer nichts, Schaden am Bild der Firmware (`consoleMemSize`) war keiner zu sehen: kein Patch.
- **Panik vom 24.12. 11:12 (Pinguin) erklärt:** `hung_task` beim Herunterfahren des Baus davor, der tote Tastatur-Empfänger hielt den Hub;
  `kernel/patches/0012` behebt es und war erst in 0.5.156.
- **Danach, klein und getrennt:** Beim Neustart sichert nouveau den Grafikspeicher, obwohl ihn niemand zurückholt; `NVKM_POWEROFF`
  statt `NVKM_SUSPEND` spart das und die 200 ms Pause, wie bei NVIDIA. Erst upstream klären.
- **Korrekturen an nouveau** (`~/upstream/vorgaenge/nouveau-stop`) nicht nach `main`: Sie beheben Folgen,
  eine führt zum Absturz.
- **Falscher Speicherzugriff der GPU nach dem Schlafen: behoben, auf der Karte belegt** (0.5.153, Logs `~/hw-logs/results-20261223-231010-loop`):
  mit den Patches 0 Fehler in rund 80 Durchgängen, mit der alten Reihenfolge 12 in 48. Zeichnen nach dem Schlaf 0,05 ms je MP wie davor, ohne
  das Zurückholen 0,47. Ursache: `nouveau_bo_move` zeigte die Seitentabellen auf den neuen Platz und wartete erst danach auf die GPU.
- **Die Tastatur kommt 1,9 bis 2,2 s nach dem Greeter** (0.5.157, zwei Starts; der Besitzer merkt es nicht):
  - Der Tonchip des Mainboards (ALC4080, `0b05:1a52`) brauchte 5,2 s nach dem Erkennen, weil `snd-usb-audio` jede Einstellung einmal schaltet;
    jetzt 0,7. Dabei hält der Treiber eine Sperre für alle (`card.c:985`, `register_mutex`): Das Mikrofon wartete darauf, und mit ihm der Hub,
    an dem auch die Tastatur hängt.
  - Was bleibt: 1,9 s, bis der Chip sich beschrieben hat (erster am Hub, alle anderen warten), dann ein Gerät nach dem anderen; die Tastatur
    hängt drei Hubs tief und ist die letzte.
  - Offen: das Format der Rückmeldung am Chip; der Kernel nannte in 0.5.157 keines. Mehr als 2,5 s vom Greeter bis zur Tastatur
    macht das Testskript am PC rot (`ci/hw-verdict.sh`).
- **Der Funkempfänger der Tastatur stürzt ab** (`36b0:3002`, „Neo Code 75 2.4G“), beim Aufwachen aus S3 (etwa 1 von 7) und schon vorher (7 Starts
  am 23.12. mittags); am ST100 wie direkt am PC, also nicht der ST100. Er bleibt über Neustarts tot, nur Abziehen hilft: Der Controller des
  Mainboards kann einem Anschluss den Strom nicht nehmen (HCCPARAMS1, PPC = 0). Warum er abstürzt, ist offen. Beize fängt die Folgen ab:
  - Schlafen und Aufwachen: `kernel/patches/0010` und `0011`, auf dem PC belegt (0.5.155). systemd beendet keinen Desktop mehr, nur weil ein
    Schlaf lange dauerte (belegt mit 0.5.154: 91 s Stillstand überlebt).
  - Neustart und Ausschalten: `kernel/patches/0012`, in der VM belegt (2,6 statt 83 s). Bisher wartete `device_shutdown` auf die Sperre des
    Hubs, nach 60 s machte `beize-hang-ends` daraus eine Panik. Am PC mit dem nächsten toten Empfänger zu bestätigen.
  - Offen: dem Nutzer sagen, dass ein Gerät nicht antwortet und abgezogen werden muss. Kein Vorbild gefunden; der Kernel sucht nach dem
    Aufwachen mehrere Sekunden weiter, ein sofortiger Hinweis wäre oft falsch.
  - Besitzer 24.12.: Nach einem Neustart aus Windows reagierte die Firmware nicht. Ungeklärt; vielleicht derselbe tote Empfänger (die Firmware
    brauchte mit ihm 30,7 statt 16 bis 20 s).
- **exFAT-Sticks prüft niemand** (kein `fsck.exfat`): mit dem Einhängen von Sticks bauen.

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
   0. **Start und Anmeldung: fertig** (oben).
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
      - Sicherheitsschlüssel (FIDO2) prüfen. Fingerabdruck
      wartet auf einen Sensor (der Besitzer hat keinen; vor dem Kauf gegen die Liste von libfprint prüfen). Keine automatische
      Anmeldung.
   4. **Startbild und Bild beim Herunterfahren: gebaut** (ADR 0036 §1.1). Auf dem PC ansehen.
   5. Schneller Start, offen: gemeinsamer Pipeline-Cache. Der Greeter-Manager startet vorab. Verworfen: Wayland-Socket per systemd
      (bis 0,18 s); es bräche die Erkennung einer Shell, die nicht startet, und eine Shell ohne Bildschirm liefe in ihre Frist.
   6. **`beize-login` arbeitet auf ein Ziel hin** (22.12., ADR 0036 §1.2). Vorher entschied jede Meldung für sich;
      der neue Test fand darin fünf Abläufe mit totem Bildschirm oder einer Anmeldung ohne Ende, alle mit einem
      Neustart des Aufsehers im falschen Moment. Derselbe Weg (Entscheidungen ohne Rechner, jede Reihenfolge
      durchgehen) steht seit dem 22.12. auch hinter der Sperre
      (`os/beize-compositor/src/lock/logic.rs`; Bildschirm-aus war schon so); als Nächstes die Fenster.
2. **Updates übers Internet** (C4, #15; ADR 0020): **gebaut und auf dem PC abgenommen** (24.12., Logs
   `~/hw-logs/results-20261224-230929`). 0.5.159 kam mit dem neuen Updater: 11 von 249 MiB geholt, in 3,1 s installiert, Neustart aus dem Menü
   ohne F8. „Check Now“ fragte GitHub und sagte „up to date“. Der blaue Punkt im Menü kam danach, auf dem PC noch nicht gesehen. Offen:
   - Messbauten kommen über GitHub als ganzes Release (0.5.165: „Check Now“, 31 von 314 MB, 10 s; eine Vorabversion findet es nicht). Den Stick
     brauchen nur Testskript und Logs.
   - Ein schlankeres Image (Größe je Paket).
3. **Vor den Apps: erledigt** (25.12.). Mit den Apps zu entscheiden: Einfügen mit der mittleren
   Taste, Eingabemethoden (`text-input-v3`), Bilder in der Zwischenablage behalten. Nur entworfen: der Schutz gegen ältere signierte
   Versionen (ADR 0020, „Epoche“).
4. **Apps installieren** (C3, ADR 0039): **Stufe 1 (Bibliotheken) und 2 (Brave) sind gebaut**, am PC gemessen (0.5.161, 26.12.).
   **Offen aus 0.5.161** (Logs `~/hw-logs/results-20261226-215524`; Installieren, Download, Ton, Video, Scrollen gut):
   1. **Am PC messen (nächster Messbau):**
      - Rauch ums Kontrollzentrum (ADR 0033 §6, in der VM geprüft): GPU-Zeit beim Öffnen und mit Video dahinter, und gewöhnliches Scrollen bei
        geschlossenem Kontrollzentrum, denn er steckt im Shader jeder Fläche.
      - **Braves Grafikabsturz** (487,8 s: `gsp: mmu fault`, `rc … type:31`, Kanal 6 beendet, `VK_ERROR_DEVICE_LOST`): sehr wahrscheinlich
        unser Mesa-Patch 0001, am PC noch nicht belegt. Er gab einen Adressbereich zurück, bevor der Kernel ihn gelöst hatte; nouveaus eigener
        Code, herausgelöst und in dieser Reihenfolge ausgeführt, macht daraus genau diesen Seitenfehler (`~/upstream/vorgaenge/nouveau-vmm-unref`). Der Patch gibt den
        Bereich jetzt erst zurück, wenn das Lösen gelaufen ist. Prüfen: kein `mmu fault` nach einer Stunde Brave mit Minimieren und Video, und
        `freed N GPU objects` weiter unter 1 ms.
   2. **Nach dem Absturz hing Brave 20 s.** Nicht die Sandbox: Alle Starts liefen in der alten, und dort wartet Chromium selbst 20 s auf seinen
      hängenden Hauptprozess, bevor es ihn beendet. Offen: warum er nach dem Verlust der Karte hängt.
   3. **Start zu langsam** (Besitzer: „1,5 s, eher lahm“): am PC Klick → Fenster 1,1 s beim ersten, 0,8 s bei den nächsten Malen; davon 0,1 s
      bis zur Sandbox, der Rest ist Brave selbst. In der VM (26.12., je 5 Starts, warm) 290 ms mit Sandbox, 240 ms ohne: Sie kostet 50 ms und ist
      nicht der Grund. Vermutet, nicht belegt: das Einrichten der Karte (NVK), rund 0,3 s vor dem ersten Bild. Im nächsten Messbau
      `~/hw-logs/start.sh` mitlaufen lassen (Sandbox, ohne, ohne Bus, ohne GPU), dazu ein `--trace-startup`; dann entscheiden.
   - Zu entscheiden: Nach dem Aufwachen lief das Video schon hinter der Sperre weiter. Vorbilder nachsehen, evtl. beim Schlafen anhalten (MPRIS).
   - Der Messwert „Brave zeichnet nicht mit dem Prozessor“ ist kein Beleg: Der Vulkan-Loader lädt lavapipe immer mit. Besser prüfen,
     welches Gerät zink nimmt.
   **Stufe 3 (1Password), Stand 27.12.:** installiert sich aus der Quelle des Herstellers, öffnet mit Beizes Titelleiste, und Braves Erweiterung
   erreicht es, beide in eigener Sandbox (ADR 0039 §5, §7; `bz smoke --only one-password --only one-password-pair`). Es entsperrt mit dem
   Passwort von Beize, sperrt mit dem Desktop und bei Untätigkeit, kopiert, und seine Links gehen in Brave auf. Offen: Schlüsselbund,
   SSH-Agent, CLI. Mit einem Konto prüft es der Besitzer am PC: ausfüllen, Quick Access (Strg+Shift+Leertaste), entsperren, dass es mit dem
   Desktop und nach der Zeit sperrt, und dass ein kopiertes Passwort wieder aus der Zwischenablage geht.
   **Review vor der Anmeldung des Besitzers** (27.12.; er hat nur sein echtes Konto): Ein Agent ging jeden Zugriff und Ablauf durch. Zwei Funde
   sperrten die Anmeldung, beide behoben und geprüft: Brave konnte in 1Passwords Ordner schreiben, Chromiums Absturzmelder Speicher auf die
   Platte. Ebenso: Sperren ohne Bestätigung, `onepassword://`, gespeicherte Dateien im versteckten Ordner. Nachgeprüft: **Er darf sich
   anmelden.** Bekannte Grenzen:
   - Was 1Password speichert, liegt in „Downloads“, auch für Brave lesbar: einen unverschlüsselten Export nach Gebrauch löschen.
   - Friert 1Password ein, sperrt es erst, wenn es weiterläuft; der Sperrbildschirm von Beize gilt trotzdem.
   - polkit: Ein gekapertes 1Password könnte nach einer fremden Aktion fragen; der Dialog nennt den Prozess, um den es geht, nicht den Fragenden.
   - Kopiert eine App ohne Fenster davor, hält der Compositor die App mit der Tastatur für die Besitzerin (betrifft nur nicht geheimen Text).
   - Brave hat seinen Absturzmelder noch, der offene Grafikabsturz braucht ihn. Bis dahin kann ein Absturz von Brave ein gerade ausgefülltes
     Passwort auf die verschlüsselte Platte schreiben. Danach `closed-memory` auch für Brave.
   **Keine Funktion scheitert leise** (Besitzer 27.12.): Jede geht, fragt oder sagt sichtbar, dass es sie noch nicht gibt; für jede App. Bei
   1Password zeigt `beize-app info 1password`, was fehlt. Eine Adresse, die keine App öffnet
   („Im Ordner zeigen“, `mailto:`), meldet Beize seit dem 28.12. (ADR 0040 §4).
   **Stufe 3 (1Password).** Seine Apps: Brave Origin, JetBrains Toolbox, Prism Launcher, Bruno, 1Password. Thunderbird ganz hinten, nur zum Testen und als Rückfall: Er möchte
   irgendwann ein eigenes Mailprogramm von Beize (28.12.). Docker
   (Systemdienst) danach, mit eigenem ADR.
   **Auftrag (Besitzer 25.12.):** Alle Stufen selbst entscheiden, bauen und im Bild prüfen; ihm bleibt der Messbau. Schnelle Apps,
   wenig Logik, nichts Gebasteltes, je App ein eigener Test von etwa einer Minute.
   - **Bilder messen, nicht nur ansehen:** Zu weite Knöpfe (38 statt 23 px) sah erst der Besitzer. `bz smoke --only brave` misst sie jetzt,
     läuft aber nur auf Wunsch; zu entscheiden, ob einmal in der Woche in der CI.
   - Mit einem Theme aus dem Web Store hat Brave eigene Knöpfe; Beizes gibt es dann über Braves Schalter (§6; der Besitzer weiß es, 26.12.).
     **Versuch danach:** „Schwarz“ als dritte Fassung von Beizes GTK-Thema (Farben wie Just Black), so bleiben Beizes Knöpfe in der Tableiste.
     Erst als Bild zeigen, der Besitzer entscheidet.
   - **Knöpfe in GTK 4 und libadwaita:** mit der ersten solchen App über `~/.config/gtk-4.0/gtk.css` (GTK lädt sie über jedem Thema; COSMIC
     schreibt dort seine Farben). Firefox und wohl Thunderbird nehmen von GTK nur Seite und Reihenfolge, die Knöpfe malen sie selbst.
   - Aus dem Design-Gutachten offen: helle Haarlinie innen an dunklen Fenstern, Titelzusatz „ - Brave Origin“ kürzen, wenn er
     dem App-Namen gleicht. App-Menü in Beizes Menüleiste: später, eigenes ADR.
   - Gebaut, aber ohne Test im echten Bild: gezogene Symbole (Drag-and-drop), Dialoge über ihrem Fenster (nur die Rechnung ist getestet).
   - **Installiert wird im Terminal** (Besitzer 26.12.: „effizient und schnell“, braucht eine gute CLI). Die App dafür (Stufe 6) hat
     keine Eile. Die CLI vervollständigt mit Tab, nimmt kurze Namen (`brave`) und nennt bei Tippfehlern den nächsten.
   **Jetzt: Stufe 4: der Dateidialog und die Mitteilungen (Punkt 5) sind gebaut** (Besitzer 28.12.). Die Bilder sind abgenommen
   („mega“, Symbol A), was gilt, steht in ADR 0039 §4. Er will vorhandene Bausteine benutzt sehen, keine neuen Knöpfe. **Gebaut:** der Dateidialog
   (`os/beize-files`, `bz smoke --only files`; Bilder in `build/gallery/files`). Offen daran: „Devices“ in der Seitenleiste, sobald Beize Sticks
   einhängt; nach einer Spalte sortieren; seine feste Größe (920 × 608, auf sehr kleinen oder stark vergrößerten Bildschirmen zu groß; mit dem
   Layout, das Sift oder die Einstellungen brauchen); ein Ort, der zeigt und zurücknimmt, welche Ordner eine App mit „Always“ hat (mit der App, Stufe 6).
   **Danach, nach dem Plan oben („Ziel“): Mitteilungen verfeinern, dann prüfen, ob bei den Apps alles verbunden ist, was man erwartet**, jeweils im
   Vergleich mit macOS; Agenten sind dafür erlaubt, wenn nötig.
   - **Mitteilungen:** „Beize was updated“ kommt einmal nach dem Neustart mit der neuen Version (gebaut 29.12., `updates.rs`). „Update available“
     bleibt der Punkt am Beize-Zeichen. Geschwindigkeit: „alles schnell“ (0.5.166; vom Klick in Brave bis zum Bild etwa 15 ms). **Zuerst das Ruckeln beim
     Entsperren** (0.5.166, „Nächster Messbau“); der Besitzer will alles leicht, auch auf schwächeren Rechnern.
   - **Offener Stapel wie bei Apple** (Besitzer 29.12., auf seinem Mac gesehen; ersetzt „kein Show Less“ in ADR 0040): Über den offenen Mitteilungen steht der Name
     der App, rechts „Show Less“ und ein Kreuz; unter dem Zeiger wird aus dem Kreuz „Clear All“ und von „Show Less“ bleibt der Pfeil. Er sah es nur
     oberhalb von „Notification Center“; warum, steht bei Apple nirgends. Gebaut und vom Besitzer gutgeheißen (30.12.).
   - **Dürfen Apps Mitteilungen schicken?** Heute jede ohne Frage; nur Brave fragt je Seite. macOS fragt je App. Entscheiden, mit dem Stummschalten.
   - **WhatsApp Web in Brave:** Die Mitteilung kommt mit Braves Symbol und ohne „Reply“. Das Symbol: Beize liest keine fremden Bilder (ADR 0040 §2), neu
     entscheiden. „Reply“: Die Testseite bekam es, also schickt WhatsApp es wohl nicht mit; am Aufruf belegen.
   - **Apps, am Code belegt, was fehlt** (Mikrofon, Kamera, Standort: Plan oben): Bildschirm teilen. Hell und dunkel nimmt Brave erst beim nächsten
     Start. Die Medien-Kachel sieht Brave nicht (kein MPRIS durch den Vermittler). Dazu Schlüsselbund, SSH-Agent, Symbole in der Menüleiste und
     Öffnen beim Anmelden.
   - **Beize als Ganzes** (Besitzer 29.12.: „wie fühlt es sich an, spielt alles ineinander?“). Der neue Chat geht den Alltag durch wie ein Benutzer
     (anmelden, AirPods verbinden, Anruf, laden, sperren, Vollbild), vergleicht mit macOS, entscheidet und plant selbst; Sichtbares erst als Bild. Fragen:
     - **Pille oben in der Mitte der Leiste** (Idee des Besitzers, seit 12.12. in `docs/facelift.md`; nur, wenn sie gut ist und nicht zu viel): zeigt wie
       die Dynamic Island kurz einen Zustand, mit schönen Bewegungen, etwa AirPods verbunden oder dass etwas lädt. Nichts Dauerhaftes, sonst weg;
       im Vollbild allein, ohne die Leiste. Kein Browser-Download. Sie soll nicht stören. Abzugrenzen von Mitteilungen und Lautstärke-Anzeige (`hud.rs`).
     - **AirPods verbunden:** Heute wechselt nur der Ton (`sound/mod.rs`), auf dem Schirm sagt es nichts; man sieht es erst im Kontrollzentrum.
       Beim Test (0.5.166) die einzige Stelle, an der der Besitzer nicht wusste, ob es geklappt hat: „irgendwo wüsste ich das gerne“, für alle Benutzer.
     - **Wer benutzt gerade Mikrofon, Kamera oder Bildschirm?** Heute zeigt es nichts. Lohnt ein orangener Punkt, der nur aus Software kommt? Zu
       klären: Er gilt, wenn die App ihn weder unterdrücken noch umgehen kann, und muss auch im Vollbild da sein.
     - **Apps im Hintergrund:** wo man sie sieht und beendet (1Password läuft ohne Fenster weiter), und ob die Leiste sonst noch etwas braucht.
   - **Suche** (Wunsch 26.12.; Vorbild Spotlight, `docs/VISION.md`, Super-Taste, ADR 0028): nach Stufe 4, vor Stufe 5, damit nicht jede
     App ins Dock muss. Zuerst nur Apps öffnen; Dateien, Rechner und Einstellungen später.
   - **Maximierte Fenster und Titelleiste** (Wunsch 26.12.), nach oder zwischen den Apps, **vor Einstellungen und Sift:** Drückt man Grün, stört
     oben der Streifen Hintergrund hinter der Menüleiste und unten der um das Dock; macOS löst das anders. Vollbild ist keine Antwort, man will
     die Uhr sehen. Dazu: was an unserer Titelleiste besser geht. Vorbilder ansehen, erst als Bild zeigen (heute: ADR 0028, „Snap“).
   - **Sift, danach Dateien auf dem Schreibtisch** (Wunsch 26.12.: ziehen und ablegen): nach den Apps, eigenes ADR. Der Dateidialog aus
     Stufe 4 wird so gebaut, dass Sift seine Liste übernimmt.
   - Mit Stufe 4 (Bus): xdg-activation für Links, Medien-Kachel holt die App, echte Spieler ansehen.
   - Fehler in Chromium (Rand nach Start im maximierten Zustand, §Folgen): nach `docs/upstream.md`, wenn der Besitzer ihn melden will.
   **„Reset“** (Wunsch 27.12.), nicht jetzt: Erst kommen die Apps, der Besitzer sagt, wann (28.12.). Beize schlank, sauber und für den Besitzer
   offensichtlich machen. Je Teil fragen: Wird das gebraucht? Liegt es dort, wo man es sucht? Erst eine Seite zeigen (was es gibt, wozu,
   wie groß, was weg oder zusammen kann), er entscheidet, dann umbauen. Kein Umbau nebenbei. Fehler, die nur
   manchmal kommen: Ursache belegen, beheben und mit einem Test absichern, der sie erzwingt (Besitzer 27.12.: „soll nie wieder kommen“).
   **Beize baut Beize** (Wunsch 27.12., mit dem Reset): bauen, testen und Claude Code direkt auf Beize, auf der vorhandenen Samsung, statt in WSL.
   Es fehlt: KVM im Kernel (`# CONFIG_KVM is not set`), eine Umgebung zum Bauen getrennt vom System, Claude Code dort geprüft, der Git-Schlüssel
   aus 1Password. **Messbauten per Klick:** ein Schalter „Testversionen“; heute findet „Check Now“ nur ganze Releases, keine Vorabversion.
5. **Mitteilungen** (C1, **ADR 0040**): **gebaut** (29.12., `os/beize-systemd/src/notify.rs`, `os/beize-shell/src/{notifications,sheet}.rs`,
   `shell/notes.rs`; `bz smoke --only notifications`, Bilder in `build/gallery/notifications`): Deckblätter, „Nicht stören“, Knöpfe und Antworten in der Liste.
   Offen: ein Dienst, der sich nicht heilt, und „Gerät antwortet nicht“ als Meldung. Mit den Einstellungen: eine App stumm schalten, „Nicht stören“ auf Zeit
   und mit Ausnahmen. Ohne Test im echten Bild: Update wartet, Update startete nicht, Firewall aus, von oomd beendet; Antworten aus Brave
   (nur nach Chromiums Quelle und mit einer Test-App); das Touchpad (nur die Rechnung ist getestet, die VM hat keins).
   **Für später, zusammen damit** (Besitzer 26.12., „für späte Zukunft“): aus dem Demo-Glas echtes Glas machen. Die Effekte von heute
   wirken unrealistisch; besser aussehen, dabei etwa gleich schnell oder schneller, dann alles überarbeiten (`docs/facelift.md`).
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

**Basis:** Hardware-Unterstützung (#17); BTF im Kernel (#14) nicht jetzt (Besitzer 25.12.). Für M4/M5: #19, #36, #38. WPA2/WPA3-Enterprise vor
dem Release für Firmen (heute tut ein Klick nichts, `wifi.rs` `press`).

**Eintrag „Beize“ im BIOS:** gebaut (`beize-boot-update.service`), steht zuletzt in der Reihenfolge und verdrängt nichts; `BOOTX64.EFI`
bleibt als Rückfall. Nach dem ersten neuen Bootloader kommt „Fallback Beize“ dazu, der vorige (systemd hält ihn). Auf dem ASUS-Board da (0.5.160), der PC startete ohne F8 zu Beize.

**Treiber (Besitzer 25.12.):** Webcams, Gamepads, Netz- und Seriell-Adapter, MIDI, Kartenleser, eMMC, dazu Netzwerkkarten, Touchpads und
AMD-Chipsätze fremder Rechner (`kernel/config/85-more-hardware.config`, 2,0 MB). Bewusst nicht dabei, mit #17: Ton von Notebooks (SOF) und
WLAN anderer Hersteller, beide brauchen eigene, große Firmware; Tethering mit dem iPhone (braucht `usbmuxd`).

## Nächster Messbau (Besitzer misst)

Der nächste ist noch nicht angelegt. Offen aus 0.5.168: `hw-test.sh intel` (Schritte in `docs/hardware.md`), das Entsperren auf der Intel-Grafik des i7, gebremst
auf ein Notebook von 2018; deren Treiber steckt nur im Zweig des Messbaus.

Sagt der Besitzer „Hardware-Test fertig“:

1. `D:\beize-test\results-*` (das neueste) nach `~/hw-logs/results/`, `ci/hw-verdict.sh` darauf, dazu `answers.txt`, `net.txt`, `net-state.txt`, `update.txt`.
2. Rot und OFFEN bis zur Ursache lesen, beheben, hier ersetzen.
3. Prüfen, ob das Release auf GitHub weg ist (löschen darf es nur der Besitzer). Ältere Messbauten auf dem Stick (`D:\beize-0.5.*`)
   löschen, ohne zu fragen (Besitzer 28.12.).

**0.5.168 gemessen (30.12.)**, Logs in `~/hw-logs/results/results-20261230-150956`: alles grün bis auf das Entsperren (höchstens 3 späte Bilder je Mal). Router-Seite,
Ausfüllen, Kopieren, Schlafen mit offenem Brave und 1Password gut; beide zeichnen mit der Karte. Offen:
- **Die Liste springt beim Entsperren** (Besitzer: fast jede Runde „gewackelt, also gesprungen“; ohne Liste weich): spät sind nur noch 3 bis 9 von rund 300 Bildern
  (0.5.166: 57 und 60), ohne Liste 3 bis 5, was er als weich sah. Die späten Bilder allein erklären den Sprung also wohl nicht: Der Besitzer: Sie verschiebt sich, „weil er
  reinzoomt“. Also zuerst nachsehen, ob ihr Erscheinen und das Hereinkommen des Desktops sich überlagern, und ob sich
  Lage oder Höhe der Liste ändert, während sie aufgeht (`sheet_opens`, `sheet_fits`, `sheet_changed` in `notes.rs`).
- **Schrift in der Liste unscharf**, vor allem die Zwischenüberschriften („Chat“). Der Look gefällt ihm: nur die Schärfe, sonst nichts ändern. Ursache nicht untersucht.
- **Apps öffnen langsam** (Klick bis Fenster, erster Start nach dem Einschalten, je eine Messung): Brave 2,0 s (davor 2,0 und 1,9), 1Password 2,4 s (davor 1,7). Rund
  0,6 s davon ist das neue Netz je App (`beize-app-net@`), also Beizes eigener Teil; davor liegen bei beiden rund 0,1 bis 0,5 s für Dienste, der Rest (rund 1,5 s)
  vergeht in der App. Läuft 1Password schon, sind es 0,6 s. Der Besitzer: Sicherheit soll nichts langsamer
  machen. Ziel: 1Password wieder bei 1,7 s oder darunter, ohne eine Sperre zu lockern (das Netz vorher bereithalten oder schneller anlegen).
- **„Quit“ schließt nur die Fenster** (`dock::Command::Quit`): 1Password lief weiter, darum ist „ganz zu und sofort wieder auf“ am PC **nicht** geprüft. Künftig
  beendet es die App, wie auf dem Mac.
- **Ein Klick neben Mitteilungen oder Kontrollzentrum** schließt sie und wirkt zugleich darunter (ADR 0028, so gebaut): Auf einem Video hält er es an, das fiel
  dem Besitzer auf. Künftig schließt er nur.
- **Tastatur und Zwischenablage** (Frage des Besitzers): Tasten bekommt nur das Fenster vorn, Apps haben kein `/dev/input`. Die Zwischenablage liest die App, die vorn
  ist, auch ohne Einfügen; jederzeit nur 1Password (Recht `clipboard`). Ein kopiertes Passwort sieht also jede App, zu der man wechselt, bis 1Password es
  wegnimmt. Ziel (Besitzer): Eine Mail-App findet dort nie ein Passwort, 1Password behält
  alle Funktionen. Idee, nicht geprüft: Was als Passwort markiert ist (`x-kde-passwordManagerHint`), bekommt eine App erst, wenn die Person einfügt; offen ist das
  Einfügen über ein Menü der App, das der Compositor nicht sieht. Die Prüf-App versucht beides noch nicht: eintragen.
- **Terminal, bunte Flächen:** 24,5 ms CPU je Bild bei 318 × 66.

**0.5.166 gemessen (29.12.)**, Logs in `~/hw-logs/results/results-20261229-173531`: 30 grün, 1 rot. Das Rote war wieder das Testskript (`systemd-run`
schreibt den Text ins Journal): Im nächsten die Prüfung auf Zeilen von `beize-`-Programmen beschränken. Scrollen „ganz weich“, „Nicht stören“ gut,
Antworten kamen in Brave an, oben rechts und aus der Liste.
- **Entsperren ruckelt, wenn dabei die Liste aufgeht** (Besitzer: „es hat gewackelt“): 60 und 57 von rund 350 Bildern zu spät, fast alle wegen der GPU
  (Median 2 ms, bis 4,06 von 4,17 ms); ohne Liste waren es zuletzt 9 bis 13. Ursache (`docs/berichte/last-gpu.md`, „Entsperren“): Die Karte steht dabei im
  Ruhetakt, und jedes Bild malte den ganzen Schirm und rechnete 1,1 MP Glas neu, gut die Hälfte davon den Rauch um die Liste. In der VM rechnet ein Bild
  jetzt höchstens halb so viel (GPU-Median 23,7 → 12,7 ms), am PC mit 0.5.168 kamen noch 3 bis 9 zu spät. Reicht es nicht, der Reihe nach: das nächste Bild
  schon zeichnen, während eines auf den Bildschirm wartet (heute verboten, `Output::busy`; rund 3,5 ms GPU passen in 4,17, mit der CPU davor nicht), zuletzt die
  Liste erst nach der Sperre öffnen.
- **Liste unter der Uhr in Bewegung:** GPU 0,51 ms, Compositor 0,05 bis 0,09 ms CPU je Bild von 4,17 ms, 7 späte unter rund 3900 Bildern. Steht alles, zeichnet
  sie nichts. Nicht gemessen: Glas über einem laufenden Video und eine schwache GPU.
- **Terminal, bunte Flächen:** 5,6 ms CPU je Bild bei 80 × 24 (alle Threads, mit dem Lesen der 18 KB). Ohne Wert davor, die Größe des Fensters fehlt
  (`tput` las sie nicht): nächstes Mal mit `stty size`.

**0.5.165 gemessen (29.12.)**, Logs in `~/hw-logs/results/results-20261229-114516`: 24 grün, 1 rot. Der Besitzer: Wechsel vom Kontrollzentrum zur Uhr,
Liste, Schrift im Terminal, Karten und Scrollen an der Sperre alle gut. Das Rote war das Testskript, nicht Beize: `systemd-run` schreibt seine
Befehlszeile samt Text ins Journal (alle 13 Zeilen). Im nächsten Skript die Prüfung auf `beize-`-Programme beschränken.
Unklar waren ihm die Kapsel „2 more“ und das Scrollen in Sprüngen: beide sind weg.

**0.5.164 gemessen (28.12.)**, Logs in `~/hw-logs/results/results-20261228-201722`: 37 grün, 0 rot. 1Password geht mit dem Beize-Passwort auf,
auch nach zweimal Schlafen; Mitteilungen aus Brave, Dateidialog und Update gut. Der Besitzer fand: das Kontrollzentrum kam halb wieder, der
Schatten der Liste zu stark, gesperrt will er Karten sehen (alle drei behoben), die Schrift im Terminal zu dünn (wieder so kräftig wie bis 0.5.163, ADR 0027 §9; am Bild abgenommen).

**0.5.163 gemessen (28.12.)**, das Release ist gelöscht, Logs in `~/hw-logs/results/results-20261228-100022`: 12 grün, 0 rot. 1Password blieb beim
Sperren und Schlafen offen und war danach gesperrt, nichts von ihm im Journal, kein neuer Absturz. Spät 0,29 % der Bilder (0.5.162: 0,46 %).

- **Update:** 29 MB in etwa 5 s; 0.5.162 brauchte 29 s für 50 MB, mit demselben Abholer. Beizes Netz ist schnell (12 MB in 0,2 bis 0,75 s), und
  frische Dateien gibt GitHub sonst in 0,2 s her. Der eine langsame Abend lag also wohl außerhalb; bewiesen ist es nicht. Für den Besitzer erledigt.
- **Schrift in Menüs von Brave und 1Password bleibt, wie sie ist** (Besitzer: „100% same mit windows“, kleiner soll sie nicht werden). Heute 13 px:
  Beizes 12 und einer von Chromium. Ab Chromium 161 fällt der eine weg; dann wird `bz smoke --only brave` rot, und Beize muss einen Schritt
  hochgehen (10 pt sind 13,3 px; messen), sobald Brave **und** 1Password so weit sind.
- **Unbekannte Schriftnamen** werden in GTK zu Noto Sans CJK statt Inter (ADR 0039 §7 will Inter): `99-beize.conf` kommt nach Fontconfigs Liste
  für andere Schriften. Ein `59-beize.conf` mit sans-serif → Inter behebt es (probiert; „Segoe UI“ braucht es über system-ui). Mit dem nächsten Umbau an den Schriften.

Offen davon:

- **F8-Menü zeigt drei Einträge** (UEFI OS, Beize, Fallback Beize), das verwirrt. Alle starten dasselbe Beize:
  „UEFI OS“ legt die Firmware für `\EFI\BOOT\BOOTX64.EFI` selbst an, „Beize“ `beize-boot-update.service`, „Fallback Beize“ ist der vorige
  Bootloader (bootctl). Beim Reset prüfen, ob einer genügt, ohne den Rückfall zu verlieren.
- Video läuft nach dem Aufwachen hinter der Sperre weiter: so gelassen (Besitzer 27.12.).
- Quick Access ist immer 412 px hoch: 1Passwords Linux-Fassung setzt Mindest- und Höchsthöhe darauf, Beize kann daran nichts ändern.

0.5.161 (26.12., Brave): Funde in Punkt 4. Schlafen mit offenem Brave gut, kein Dienst gescheitert.

Davor 0.5.160 (25.12.): Update mit „Update and Restart…“, Start ohne F8, Zeiger bleibt in der Ecke, kein Flackern bei Menüs und
Dialogen, WLAN-Liste ruhig, Speicher voll (nur das Testprogramm beendet, nach 14 s), Schlafen: alles gut.

- **Am PC noch nicht gesehen:**
  - Wechsel zwischen Kabel und WLAN bei offenem 1Password; 1Password ganz beenden und sofort wieder öffnen.
  - Titelleiste fremder Apps folgt hell und dunkel.
  - Regler im Kontrollzentrum aus der Blase heraus ziehen: ruckte in 0.5.160 (Besitzer), behoben (`input::held_by_menu`), in der VM belegt.
  - „Forgot your password?“ am Greeter und neues Passwort mit dem Recovery-Key. Die Zeile kommt erst nach drei falschen Passwörtern; das
    Testskript sagte das nicht.
  - Ton nach der Härtung von PipeWire und rtkit, auch über Bluetooth und mit dessen Mikrofon: erst mit einer App, die Ton spielt.
  - Webcam und Gamepad; Auswahl des Admins im Anmeldedialog (nur bei mehreren Admins).
- **Neu, zu messen:** GPU-Zeit beim Bewegen der Maus und von Greeter und Sperre (die Abdeckung wird nur gemischt, wo etwas steht).

- **Grafik nach dem Schlafen:** zwei Fehler, zwei Patches, umschaltbar im Messbau (oben, „Als Nächstes“). Dreimal langsamer bis zum
  Neustart ist belegt: ein Buchstabe im Terminal 0,09 ms GPU vor dem Schlaf, 0,30 ms danach (0.5.146).
- Mit 0.5.148 gemessen: Passwort → Desktop 0,63 bis 0,89 s (fünfmal), Greeter nach 6,6 s.
- **Vom Besitzer gesehen (0.5.148):**
  - Der Zeiger beginnt im Desktop oben links. Ursache belegt: `input::start` steht nur in `first_screen`; ein im
    Hintergrund vorbereiteter Desktop kommt dort nicht vorbei (im Journal nennt nur der Greeter seinen Platz). Die VM
    bereitet nie vor, darum war der Test grün. Behoben; geprüft bei der zweiten Anmeldung
    (`screen_goes_off`), die auch die VM vorbereitet.
  - Beim Anmelden fror das zoomende Hintergrundbild kurz ein und sprang. Belegt: Der Greeter ließ es in 1,2 s zurück, der
    Desktop übernahm schon nach 0,6 bis 0,75 s, stand 110 bis 170 ms und begann ohne Zoom. Behoben (Besitzer 22.12.: Der
    Zoom darf mit dem Desktop beginnen): Es bleibt nah stehen, bis das erste Bild des Desktops da ist. Am PC ansehen.
- **Messbau 2** misst die Funde aus „Last und Größe von ganz Beize“. Passwort → Desktop mindestens fünfmal je Bau
  am selben Tag, sonst verdeckt die Schwankung den Gewinn.

- **Netze gegen Hänger** (ADR 0020), noch zu messen: echte Wächterfrist (iTCO startet evtl. erst beim zweiten Ablauf neu), ob der
  Timer nach einem guten Neustart weiterläuft (er träfe Windows).
- Wirkung von: RAM-Löschen parallel (0,66 s), iwd ohne feste Sekunde, `udevd`-Stopp ohne `usb_id`
  (Vorschlag an udev nach Beleg).
- AirPods: Lautstärke im Ruhezustand (PipeWire hält sie bis zum Abspielen zurück; nehmen die AirPods
  `Volume` am ruhenden Transport an?), mit verlorenem Schlüssel neu koppeln (Kernel-Patches 0006 und 0007).
  Weggehen (Ton zurück auf den EDIFIER) erst vor dem Release.
- Kontrollzentrum: Raster und Glas beim Öffnen ansehen, GPU-Zeit mit 0.5.139 vergleichen (Median
  0,15 ms, Blur 0,35 ms); Helligkeit über DDC/CI (QEMU kann es nicht).
- NVK: 9 späte Bilder je Sitzung „GPU“ (Zeit bis zum ersten Zeitstempel je Bild, in Mesa).

## Offen, mit Ort

- **Lizenztexte im Image fehlen** (27.12. am Image 0.5.162 geprüft: keine einzige Datei mit Lizenztext). Wer es weitergibt, muss sie bei vielen
  Paketen beilegen (GPL, BSD, Firmware, Intel-Microcode). Vor dem ersten Release, das stehen bleibt: Texte nach `/usr/share/licenses`, wie
  Fedora und Arch, und eine Prüfung in `bz`. Das Release braucht auch die SBOM (bei 0.5.162 bis 0.5.165 fehlte sie auf GitHub, obwohl sie im Ordner liegt; Ursache offen).
- **Anmeldedialog:** Der Cursor blinkt nicht. Nicht im
  Smoke: `CancelAuthentication` und die Warteschlange.
- **Ton:** gehaltene Lautstärketasten wiederholen nicht; pipewire-alsa ungeprüft (keine ALSA-App im
  Image); gehärtet sind die Tondienste (`images/*/security.toml`).
- **Lautstärke-Anzeige bleibt selten aus**, wenn eine App die Lautstärke ändert (Gate 20.12., `sound`,
  einmal; Ursache offen). Rund 230 Versuche fanden es nicht: dazwischen fragendes Programm, frisches
  Gerät, frischer Server, Last. Die Shell nennt jetzt den Grund (`sound routes: …` im Journal); steht
  dort nichts, hat PipeWire die Route nicht gemeldet. Seit dem 25.12. behält die
  Anzeige den gewünschten Wert, bis PipeWire ihn hat. Beim nächsten Rot zuerst dort lesen.
- **Bluetooth:** „Gerät vergessen“ mit den Einstellungen; eingehendes Koppeln prüft der Smoke nicht;
  kein Akkustand (kein UPower). In BlueZ vergisst `device_bonding_complete` (`device.c:7571`) die
  Anfrage, wenn das Gerät schon gekoppelt ist: nach einem Beleg upstream.
- **Bluetooth, beide Seiten richten den Musikkanal gleichzeitig ein: behoben** (23.12., `recipes/patches/bluez/0007`). BlueZ hatte je
  Verbindung ein `a2dp_setup` für beide Richtungen; eine Seite bekam keine Antwort, oder bluetoothd stürzte ab. Vorher rot in 4 von
  etwa 8 ganzen Läufen, danach 9 von 9 Verbindungen unter Last gut (ohne Gegenprobe im selben Lauf). Offen: Review-Agent, dann upstream.
- **Bluetooth, neu koppeln bleibt stehen** (`bluetooth`, `lost_key`, einmal am 23.12. im Messbau, Logs
  `~/hw-logs/bluetooth-lost-key/`): Die Gegenseite verbindet sich mit dem alten Schlüssel, während Beize „found again, pairing“
  sagt; danach kam 60 s lang keine Antwort, die Ursache ist nicht belegt. Beize beendet ein solches Koppeln jetzt selbst mit „Couldn't Pair“.
- **Bluetooth und WirePlumber: Ursache gefunden und behoben** (30.12.). PipeWires BLE-MIDI-Teile laufen in WirePlumber und riefen
  das `finalize` ihrer Elternklasse nicht auf: Geht BlueZ, schreibt GLib in freigegebenen Speicher, und WirePlumber stürzt sofort oder Sekunden später
  irgendwo ab (28.12. in libgobject; 30.12. in der VM beim Neustart von bluetoothd, `~/hw-logs/bluetooth-wireplumber/`). Mit AddressSanitizer belegt,
  mit Upstreams Commit `0269cc9f` weg; er steckt in keiner Version (nach 1.6.12, nicht im Zweig 1.6). Dazu startet bluetoothd nach einem Absturz neu.
  Der fremde Patch ist eine Ausnahme des Besitzers (30.12.). `g_closure_unref` (unten) ist wohl derselbe Fehler, nicht belegt.
- **bluetoothd stürzt beim Aufräumen ab, wenn WirePlumber beim Verbinden endet** (einmal, 28.12., `avdtp_unref` aus `media_endpoint_cancel`): in 22 Versuchen
  (WirePlumber angehalten, Musikprofil von einer und beiden Seiten verbunden, beendet) nicht wieder, die Zähler von `a2dp_setup` und `avdtp` stimmten
  jedes Mal. Nicht nachgestellt: direkt nach dem Koppeln. Der Auslöser fällt mit dem Punkt darüber weg.
- **Bluetooth, beide Seiten verbinden AVRCP gleichzeitig** (`bluetooth`, einmal am 29.12., Logs `~/hw-logs/bluetooth-avrcp/`): beim ersten Koppeln kam
  die Gegenseite 14 ms früher, und bluetoothd warnt „audio-avrcp-target profile connect failed … already in progress“. Das macht den Test rot;
  ob danach etwas fehlt, ist nicht geprüft. Zu den Punkten oben, kein einzelner Fix.
- **WLAN:** Einfügen und Caps Lock im Dialog; Schloss, Vergessen, Passwort ansehen mit den
  Einstellungen; der Smoke prüft nur den Admin. Aus und Neustart binnen 5 s geht verloren
  (systemd-rfkill speichert nach 5 s Ruhe, wie GNOME).
- **Medien:** kein Cover (braucht einen abgeschotteten Bild-Dienst, ADR 0035 §5).
- **Skalierung:** kein Gate-Szenario bei Faktor ≠ 1 (1,5 nur in der Galerie), bis das Facelift Fehler
  zeigt. NVIDIA über HDMI hat kein DDC/CI (nouveau mit GSP).
- **Eine VM startete nicht** (`desktop-lock`, einmal am 27.12., 120 s nichts): QEMU ab 10.2 verpasst mit `io_uring` manchmal einen Befehl an das
  TPM (qemu-Meldung 4581, auch in 11.1.1 offen) und schläft, bis es jemand anstößt. Erzwungen ohne jede Last: 6 von 40 Starts, ohne `io_uring`
  0 von 80. `bz` verbietet es QEMU (`machine::without_io_uring`); fällt weg, wenn QEMU es behebt. In der Fehlerzeile steht jetzt auch, was
  die Prozessoren der VM tun (`console::cpus`).
- **NVK:** eine Tabelle im Shader las Unsinn (Treiberfehler erschlossen, Reproduzierer fehlt; Kommentare
  in `quad.frag`, `backdrop.frag`, `quad.vert`).
- **Fehler anderer, nach einem Beleg upstream:** WirePlumber `g_closure_unref` und „Stale file handle“,
  wenn bluetoothd endet (der Smoke nimmt ihn nur im Zeitfenster von `lost_key` aus); `unexpected call,
  connected_profiles` in `bluez5-dbus.c` (13.12., zweimal); PipeWires 200 ms bei AVRCP
  (`TRANSPORT_VOLUME_TIMEOUT_MSEC`); logind speichert nach `session_stop()` das neue Display nicht;
  systemd-growfs `crypt_resize` EPERM bei jedem Start (harmlos, #22).
- **Absturzbilder:** Greeter und Sperre schreiben im Release keine (Passwort, Recovery-Key); ein Hänger dort steht nur im Journal. Im Messbau
  schreiben sie welche (`ci/measure.sh start`). Die
  Shell schreibt weiter welche, in ihnen kann ein gerade getipptes Passwort stehen: Der Puffer von `beize-ui/src/field.rs` bräuchte
  `MADV_DONTDUMP`.
- **Firewall lädt nicht:** Der Start gilt dann nicht als gut; eine schon bewährte Version läuft aber offen weiter, ohne es zu sagen. Mit den
  Mitteilungen (5).
- **rustup im Buildroot** (`ci/buildroot/create.sh`) prüft die Toolchain nur gegen die Liste, die es selbst lädt. Eine eigene Prüfsumme
  ändert den Namen des Buildroots: mit seiner nächsten Erneuerung.
- **Testlücken:** `hanging-restart` ruft `beize-hang-ends` von Hand auf; `lost_key` erzwingt die
  Wettläufe nicht (Antwort auf `RemoveDevice` zu früh, `AlreadyExists`, bluetoothd endet beim Koppeln).
- **Startlicht fand keinen Bildschirm** (`install`, einmal am 30.12., Logs `~/hw-logs/splash-no-screen/`): `beize-splash: no light: no screen`, der Dienst scheitert,
  und der Start gilt nicht als gut. Ursache offen; im selben Lauf war nur der App-Teil auf einem älteren Stand. Vermutlich war der Anschluss noch nicht gemeldet.
- **Seltenes, nur verfolgen, wenn es wiederkommt** (das Log bleibt in `build/work/logs/failed`): der
  Greeter kam 60 s nicht; erster Start wartete auf `/dev/gpt-auto-root-luks` (17.11.);
  das Startlicht hart beendet, danach 10 s ein schwarzer Schirm statt seines letzten Bildes (`greeter-start`, einmal am 25.12.). Nicht
  wiedergekommen in 200 Beendigungen mit SIGKILL (100 unter Last) und 24-mal derselben Folge; Beize beendet es mit SIGTERM. Vielleicht der
  Kernel-Fehler aus `kernel/patches/0014` (Konsolentext schwarz auf schwarz), nicht belegt. Beim nächsten Mal zuerst
  `logs/boot/smoke-greeter-start/light-left-screen.ppm` sichern: Der nächste Lauf überschreibt es.
- **Alle Test-VMs standen zugleich** (25. bis 27.12., bis 9 s, rot wurde jedes Mal ein anderes Szenario): zwei Ursachen, beide gemessen.
  (1) `mkfs.erofs` packte für die Update-Szenarien auf allen 24 Kernen: läuft jetzt als SCHED_IDLE (`behind_the_machines`). (2) VMs in WSL sind
  Maschinen in der Maschine: Hyper-V hat für den Speicher aller eine Tabelle (40960 Seiten). Wechselt eine virtuelle CPU den Kern, leert KVM
  sie für alle; ist sie voll, räumt Hyper-V nur noch um (5 Mio. Einträge je Sekunde, jede VM unter Volllast ohne Fortschritt). Darum
  verschachtelt je virtueller CPU ein fester Kern (`machine::Seat`) und höchstens 8000 MiB VMs zugleich (`NESTED_MEMORY_MIB`): längstes Bild
  1,0 bis 2,2 s (vier Läufe) statt bis 9,4 s, der Smoke 350 statt 250 s. Ohne WSL, also auf Beize selbst, gilt beides nicht. Nachmessen: Windows-Leistungsindikatoren
  „Hyper-V Hypervisor: virtueller Prozessor“, „Verschachtelte SLAT-Softpage-Fehler/Sek“ über 3 Mio. ist ein Stillstand.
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
  - #5 (derselbe Bau aus der CI): Es bleiben `libdevmapper.so.1.02` und `libncursesw.so.6.6`; #12, #13, #20, #21 gehören zu Upstream.
- **Anmeldung:** `beize-login` fragt systemd synchron (bis 25 s je Aufruf): Antwortet PID 1 nicht, startet ohnehin keine Sitzung.
  Ein hängendes PAM-Modul endet nach 120 s mit seinem Gespräch (`pam::STEP_LIMIT`, nur als Unit-Test geprüft).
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
