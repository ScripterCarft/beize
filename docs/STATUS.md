# Stand und offene Punkte

Was gerade gilt und was offen ist. Der Verlauf steht in den Commits (`git log -p docs/STATUS.md`), Entscheidungen in den ADRs, Messwerte in
`~/hw-logs` (ältere gepackt in `archiv/`). Hier wird ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (1.1.2027)

- **Der Desktop läuft** auf dem PC des Besitzers (RTX 3070 Ti, NVK, 2560×1440 @ 240 Hz). `main` ist 0.6, zuletzt gemessen **0.5.172** (RTX) und **0.5.173** (Intel UHD 770, gleich bis auf eine Korrektur).
- **Fertig und am PC abgenommen:** Fenster, Animationen, Glas, Skalierung, Kontrollzentrum, Ton, Bluetooth, WLAN, Anmeldung, Sperre, Schlafen,
  Updates übers Internet, Dateidialog, Mitteilungen. Der Start („sehr schnell, das wollen wir behalten“): Greeter 4,7 s nach dem Kernel,
  Passwort → Desktop 0,6 bis 0,9 s; jede Änderung misst sich daran.
- **Apps** (ADR 0039): Brave Origin und 1Password laufen, jede in ihrer Sandbox mit eigenem Netz, und sind gekoppelt. Will eine das Mikrofon hören oder
  filmen, fragt Beize (§4); am PC gut. Mit einer echten Kamera hat es noch niemand geprüft, der Besitzer hat keine (30.12.).
- **Leistung:** Mit 0.5.170 sah der Besitzer kein Ruckeln. Mit 20 Fenstern in Alt+Tab vor einem Video waren noch 12 % der Bilder spät (vorher 32 %).
- **Der Hänger beim Schlafen und Neustart ist behoben** (Linux 7.3.11; `docs/berichte/haenger.md`, Nachtrag).
- Bauen, Prüfen, CI: `docs/werkbank.md`. Upstream: `docs/upstream.md`. Eigenheiten des PCs: `docs/hardware.md`.

## Als Nächstes

**Ziel (Besitzer 30.12.):** „Eine App, selbst wenn sie geheime Scripts hat, soll nie viel erreichen.“ Beize fragt wie Apple bei dem, was wichtig ist,
und sonst nie; keine App wird gesperrt, alle funktionieren. Stabil, ohne Tricks.

**Zuerst (Stand 2.1.), in dieser Reihenfolge:**
- **a) Intel ist gemessen** (2.1., 0.5.173; Zahlen unten, „Nächster Messbau“), die Werte stehen im Auftrag von b. In 0.5.172 kam dort nie ein Bild: Intels Treiber wählte für den
  Bildschirm einen komprimierten Puffer aus drei Teilen, Beize nimmt nur einteilige; behoben, der Besitzer fand Intel „sehr“ flüssig. Einmal fand das Startlicht keinen Bildschirm
  („no screen“, 2,14 s nach dem Kernel) und fiel aus, im nächsten Start lief es. Ursache offen.
- **b) Was hinter Kontrollzentrum und Mitteilungen passiert:** ein neuer Design-Agent mit `~/scratch/glas/AUFTRAG.md`, die Intel-Werte vorher eintragen. Der Besitzer will dabei
  nicht mehr eingreifen („wenn ich wenig sage am Anfang und ein starker Prompt da ist, läuft es prima“): den Auftrag unverändert geben, ihm nur das Fertige zeigen.
- **c) Das neue Aussehen bauen** (6), nach `~/scratch/glas/bauplan.md`, und mit demselben Messskript noch einmal messen.
  Wie stark Lichtkante, Verlauf und Schatten sind, entscheidet der Agent aus b als Fachmann, mit einer Regel für alle Flächen. Der Besitzer sagt nur, was er sieht („plüschig“, der
  graue Verlauf vielleicht zu stark, der Ton gut), und will keine Vorgaben machen (2.1.): seine Worte nie in Regeln übersetzen, ihm beides nebeneinander zeigen.
- **d)** Brave im Alltag, dann die versteckte Last (7).
- **Danach als Probe ein Spiel** (Besitzer 2.1.: „um zu schauen wie schnell“). Seine Bedingungen: beliebt, sparsam gebaut, das Original von der Seite seiner Entwickler, kein Nachbau
  (also nicht OpenTTD), kein Launcher; Steam nur, wenn es ohne kaum etwas gibt. Factorio nicht: rund 30 € sind ihm zu viel, und im Forum stehen Abstürze unter Wayland.
  **Gewählt: 0 A.D.** (Besitzer 2.1.: „perfekt“; play0ad.com, frei, AppImage, Release 28). Es zeichnet mit OpenGL 2.1 oder Vulkan (seit Alpha 27); Vulkan ist für Beize der gerade Weg,
  OpenGL gäbe es nur über `zink` ohne GLX (`recipes/mesa.toml`). Es ist für langsame große Schlachten bekannt: den Vergleich mit Windows nehmen, nicht die Bilder je Sekunde allein.
  Vorher prüfen: ob es ohne X11 auskommt, denn Beize hat keins; das AppImage; und die Sandbox wie bei jeder App (ADR 0039).
- **Der schwarze Start** (unten, „Nächster Messbau“) ist ungeklärt: bei jedem Start fragen, ob das Bild kam.

Dazu der Stand im Einzelnen:
1. **Der Link aus 1Password holt Brave nach vorn:** gebaut (ADR 0030, „Ein Link ohne Token“) und am PC gut (Besitzer 2.1.).
2. **Die Tests umbauen,** bevor 0.5.172 beginnt (Besitzer 1.1.): `docs/tests-umbau.md`. Fertig: Suche, Fristen, Mitteilungen mit gestellter Uhr, und was nur
   Rechenzeit kostete, und die Lücken aus den 20 eingebauten Fehlern (erst 4 gefunden, jetzt alle). Unabhängig geprüft,
   auch unter Last wiederholt. Offen: die Bilder (Schritt 2).
3. **Punkt, Dock und Hüpfer wie im Entwurf** (Besitzer 1.1.: „genauso“), der erste Teil von 0.5.172: gebaut (ADR 0028 §4, 0039 §4), vom Gestalter an Aufnahmen
   aus der VM geprüft, am PC gut (Besitzer 2.1.: Hüpfer, blauer Punkt, Punkt und Kapsel fürs Mikrofon). Offen: ob das Menü des Punkts stärker aufspringen
   soll (Gestalter: von 94 % mit Feder 0,3 / 0,2; jetzt wie das Kontrollzentrum). Später dazu: der orange Film als Hintergrundbild, und für Beizes eigene
   Apps Symbole in der Art des Entwurfs, Notes aber mit eigenem Motiv (es gleicht dem von Apple).
4. **Danach ein neuer Chat für „Brave im Alltag“** (Besitzer 1.1.), den Rest von 0.5.172: erst wenn 2 und 3 fertig, hochgeladen und aufgeräumt sind (keine
   liegengebliebenen Klone, Aufnahmen und Protokolle in `~/scratch`). Beim Fortschritt zieht sich der Punkt im Dock selbst zum Balken auf (`dock_moves.rs`).
5. **Ungeklärt: eine abgelehnte Verbindung im Gate** (1.1., `update-by-itself`, „Could not connect to server“). 18000 nachgestellte, die Hälfte unter voller
   Last, gingen alle durch. Beize versucht es seither noch einmal und nennt den Fehler des Systems; kommt es wieder vor, steht er als „note“ im Lauf.
   **CI in der Nacht zum 2.1. rot** (Lauf 53284000610, nur „self“, alle Smoke-Teile grün): Der eingebaute Fehler „keys lost by a busy desktop“ wurde rot, aber ohne seinen Satz. Nach der
   Anmeldung stand noch „the greeter shows“: wohl gingen schon Tasten des Passworts verloren, und dieser Weg sagt „keys or moves were lost“ nicht (`smoke/mod.rs`, `ci/self-check.sh`).
   An Beize liegt es nicht. Zu tun: Das Protokoll lesen und den Satz auch dort sagen.

6. **Das neue Aussehen** (Besitzer 1.1.), Entwürfe in `~/scratch/glas/`. Der Auftrag, mit dem es gelang:
   > Finde für Alt+Tab, Dock, Menü und Kontrollzentrum ein Aussehen, das mindestens so hochwertig wirkt wie heute und auf einer UHD 770 höchstens ein Fünftel
   > kostet. Jede Methode ist erlaubt, auch ohne Unschärfe. Was heute gilt: ADR 0028 §6, 0033 §6, `docs/berichte/last-gpu.md`.
   **Entschieden (1.1.; der Besitzer hat die Wahl des Tons abgegeben): „Flieder“,** ein Material für alle Flächen: deckend, Licht, Kante und Schatten von „Porzellan“
   (3D-Effekt 100, seine Wahl), dazu ein fester Ton wie „Hauch“ vor Beizes Hintergrundbild rechts: `bild=0 ton=280/30` im Hellen, im Dunkeln weniger
   (Besitzer: eher 20); die Endwerte und der Bauplan: `~/scratch/glas/bericht4.md`, `bauplan.md`. Fest, damit ein Menü über
   einem schwarzen Terminal nie die Farbe eines Bilds hat, das man nicht sieht. Die Titelleiste bleibt neutral grau, denn darunter liegt der Inhalt der App.
   „Elfenbein“ (`ton=75/30`) gefällt ihm auch („gemütlich“, „bodenständig“): später vielleicht als zweite Wahl in den Einstellungen. Vor dem Bauen sieht er ein Bild.
   **Dazu entschieden (2.1.):** Die Menüleiste über großen Fenstern wird grau genau wie die Titelleiste; Mitteilungen liegen auf; „Notifications“ richtet sich nach ihrem Grund wie
   die Uhr, weiß ohne Rand; der Stapel soll wirken wie heute am PC. Abgelehnt: der heutige Rauch (zu stark), ganz ohne, „Blass“ (Streifen beim Scrollen), der Stapel „Stufen“.
   Regler und Werte zum Bauen: `~/scratch/glas/auswahl3.html`, `bericht3.md` (Windows-Fotos darin: nicht ins Repo).
   **Kosten** (heute = 100 %; nur im Browser auf der RTX gemessen): bewegt sich etwas dahinter, 0 %, im Kontrollzentrum 20 %, dazu der Schatten mit 11 bis 23 %
   (heutiger: 6 bis 13 %), wenn sich unter seinem Rand etwas ändert. Die 0 % gibt es erst, wenn Beize das Verdeckte weglässt: `bericht2.md`, gelesen, nicht erprobt.
7. **Versteckte Last suchen, nach dem nächsten Messbau** (Besitzer 1.1.). Niemand hatte geahnt, dass die Dateiliste beim Scrollen 6 ms je Bild rechnet.
   - **Der Messbau misst mit:** CPU und Arbeitsspeicher von Shell, Anmeldung, Sperre, Compositor, Dateien und Terminal, in Ruhe und in Benutzung (bisher gibt es
     nur Zahlen aus VMs), dazu späte und zu frühe Bilder je Bereich; es zählt der schlechteste.
   - **`hw-test.sh intel`** im Messbau von 0.5.172 und wieder nach der Optimierung. Ziel: 1440p bei 240 Hz auch auf der UHD 770, und so gut es geht auf der CPU allein.
   - **Danach liest ein Agent** Messung und Code zusammen. Jeder Fund mit Messung vorher und nachher, das Bild bitgleich.
     Freie Hand (Besitzer 2.1.: wie die Spiele von früher, „ich lass mich überraschen, aber er darf“). Zuerst Arbeit weglassen, das hilft jedem Rechner; ein höherer Takt erst danach.
   - **Das Zusammensetzen eines Fensters** kostet auf der UHD 770 bei 1440p rund 2,3 ms je ganz neuem Bild, auch im Vollbild. Dort kann die Kopie wegfallen (Direct Scanout, F5 in
     `docs/berichte/last-gpu.md`), im Fenster vielleicht über eine eigene Ebene des Bildschirms. Zu messen, was davon die Kopie selbst ist.

Die Reihenfolge seit dem 30.12.: erst messen, was sich angesammelt hat, und eine Sperre erst bauen, wenn eine App da ist, die sie braucht. Ohne sie rät man.

1. **Messbau 0.5.171** ist gemessen (unten). Der Rest von 4 kommt in 0.5.172 (Besitzer 31.12.: teilen, sonst findet man eine Ursache schwer).
2. **Die Zwischenablage** ist gebaut und am PC gut (ADR 0039 §4).
3. **Mikrofon und Kamera** sind gebaut (ADR 0039 §4), am PC gut; der neue Punkt und die Kamera sind dort ungeprüft.
4. **Brave im Alltag** (unten, „Fehlt noch“): hell und dunkel sofort, Medien-Kachel, Bildschirm teilen.
   - **Neue Fenster nicht mehr immer mit der Tastatur nach vorn:** gebaut (ADR 0030), Links holen Brave nach vorn, auch wenn es schon läuft. Offen als
     Prüfstein am PC: `op` im Terminal; Minecraft kommt aus Prism nach vorn, aber nicht, wenn man inzwischen woanders ist.
     Verworfen: Fenster eine Mindestzeit offen halten; es bekäme die Tastatur trotzdem.
   - **Das Dock sagt, was eine App tut** (entschieden 31.12. am Prototyp). Gebaut: Beim Klick hüpft das Symbol einmal; lädt die App nach 0,4 s noch,
     pulsiert ihr Punkt, bis das Fenster da ist; wartet ein Fenster dahinter, ist er blau, bis man hingeht.
     **Fehlt:** Bei einem Fortschritt wird der Punkt zum Balken, nur für das, was die Person
     angestoßen hat (Download, erste Installation). Eine neue App hat ihren Platz sofort, blass, und füllt sich mit Farbe. Aktualisiert Beize eine App,
     zeigt das Dock nichts: Sie läuft weiter, die neue Fassung kommt beim nächsten Start. Keine Lupe beim Darüberfahren.
     Jede Sache steht an einer Stelle: im Dock Apps mit Fenstern und was sie tun; in der Leiste, was ohne Fenster weiterläuft (1Password) und wer Mikrofon
     oder Kamera benutzt; eine Mitteilung nur, wenn die Person etwas wissen oder tun muss.
   - **Downloads von Brave im Dock** (zu messen): Chromium sucht dafür libunity und schickt dann `com.canonical.Unity.LauncherEntry` über D-Bus. Versuchen,
     eine eigene kleine Bibliothek mitzugeben, und durch die Sandbox lassen. Geht es nicht, lieber kein Balken als ein falscher.
5. **Die nächsten Apps, jede mit ihrer Sperre** (nach 0.5.172; Settings und Angriffstest danach, denn sie zeigen die Rechte, die hier entstehen).
   Bluetooth, USB und ein Standortdienst ebenso erst, wenn eine sie braucht (Umwege zum Standort: ADR 0039 §4).
   - **Bruno, JetBrains Toolbox: nach dem Heimnetz fragen.** Die Sperre steht. Zu bauen: merken, dass eine App dorthin will (die Absage der Firewall),
     fragen, dann öffnen. Zu entscheiden: alles zu Hause oder ein Gerät, wie es Apple macht (nachsehen).
   - **Claude Code** (Besitzer 31.12.): das Programm von Anthropic, im Terminal mit `claude` gestartet, in einer Sandbox. Heute hat jedes Programm aus dem
     Terminal alle Rechte des Nutzers. Beize fragt je Ordner, auch für den, in dem man gerade ist („Allow Claude to access …?“), und wieder, wenn es mehr
     braucht. Internet ja, Systemprotokolle nur lesen; nie Bildschirm, Eingaben oder andere Apps; Mikrofon mit Frage wie bei Brave; die
     Browser-Erweiterung erst, wenn man sie verbindet; nie Rechte von root ohne Dialog. Zu prüfen: ein Ordner mehr, während es läuft.
   - **Prism Launcher, zuletzt und schlicht** (Besitzer 31.12.: spielt fast nie): die normale Sandbox, Prism und Minecraft in derselben. Prüfen: installieren,
     starten, einem Server beitreten. Hosten und LAN braucht er nicht, von außen bleibt alles zu (ADR 0037). Controller vorerst nicht: Apps haben kein
     `/dev/input`, auch Brave sieht keinen (gemessen); später nur Controller zeigen, nie Tastatur und Maus.
   - Zu entscheiden: ob der Dateidialog wie iOS anbietet, den Ort aus einem Foto zu lassen, das man einer App gibt.
6. **Eine Stelle in den Settings,** die je App zeigt und zurücknimmt, was sie darf (Stufe 6), auch die Ordner mit „Always“. Darüber je ein Hauptschalter
   für Kamera, Mikrofon und später den Standort (Besitzer 30.12.): Aus gilt sofort für alle, auch für Apps mit Erlaubnis; die bleibt gemerkt. Will eine
   App es dann haben, sagt Beize einmal, dass es aus ist, mit „Turn On“ und „Not Now“: Keine App soll grundlos kaputt wirken.
7. **Zum Schluss, wenn die Apps fertig sind:** Ein Agent schreibt ein Programm, das in der VM alles versucht, auszulesen und anzugreifen. Ergebnis:
   was unbemerkt durchkommt. Er ist ahnungslos (Besitzer 31.12.): Er hat den Quellcode wie jeder Fremde, aber keinen Hinweis, was gesichert ist oder wo
   wir Lücken vermuten. Erst wie ein neugieriger Konzern, der mit einem Update alles über die Person sammelt und verschickt, dann wie ein Angreifer. Unsere
   eigene Liste („Prüf-App“ unten) ist ein zweiter Teil danach. Das Ergebnis ist kein „sicher“, sondern die Liste von allem, was die App sammeln konnte,
   auch dem Banalen, und ob sie damit einen PC wiedererkennt: auf zwei frisch installierten Beize und nach einer Neuinstallation.
   Vorbild für den Konzern-Teil sind echte Fälle (Besitzer 31.12.): „Umber Finch“ in Claude Desktop, ein verschlüsselter Teil, der auf Befehl des
   Servers den PC abfragt und berichtet, und Claude Codes versteckte Markierung nach Zeitzone und Proxy. Also auch: erst später nachgeladen, gut
   versteckt, und Gesammeltes in etwas Harmlosem verschickt.

**Offen an den Sperren** (was Apps weiter sehen: ADR 0039 §3):
- **Zwischenablage** (ADR 0039 §4): Apps lesen nur, was die Person bei ihnen mit Strg+V einfügt. Offen: Gezogenen Text liest jede App unter dem Zeiger (nicht zu
  schließen, ohne das Ziehen nach Brave kaputt zu machen, gemessen). In die Prüf-App: Tasten, Zwischenablage, ein Fenster genau vor dem Einfügen (ADR 0030).
- **Wiedererkennen** (Besitzer 31.12.): Beize ist ein Alltagssystem mit sehr guter Sicherheit, kein Hochsicherheitssystem. Gemacht wird, was einfach geht
  und nichts kaputt macht: die Tongeräte (unten), und der Anmeldename, falls daran nichts hängt (jede App bekommt denselben Pfad als Home). Die UUID des
  Dateisystems bleibt sichtbar: Sie ginge nur mit einem Kernel-Patch. Ebenso bleibt, was Funktionen braucht: Zeitzone, Sprache, Grafikkarte, Bildschirm.
- Vor der nächsten App mit Kamera: Ein Nein muss auch gelten, wenn ein anderes Programm mit derselben weiterfilmt (ADR 0039 §4, „Offen“).
- Vor der nächsten App mit Mikrofon: PipeWire muss den Tonserver einer App sicher erkennen, nicht an der Prozessnummer (ADR 0039 §4, „Offen“).
- Kein Test lässt eine App nach dem Ja die Eigenschaften ihres Stroms ändern (so ließ sich das Zurücknehmen umgehen, behoben, `apps.lua`): in die Prüf-App.
- Tongeräte heißen für Apps mit Ton nach Seriennummer oder Bluetooth-Adresse (ADR 0039 §3). Vor der nächsten App mit Ton lösen.
- In einem Netz ganz ohne IPv4 (NAT64) versuchen Apps zuerst IPv4 und verlieren je Verbindung Zeit; nicht gemessen.
- Manche Router zeigen ihre Oberfläche auch unter ihrer Adresse im Internet, dort erreicht sie eine App.
- Dass eine IPv6-Adresse im eigenen Netz gesperrt ist, prüft kein Test: Die VM hat kein zweites Gerät darin.

## Danach, in dieser Reihenfolge

Erst, worauf alles Spätere steht, dann die Formensprache, dann die Systeme. Nach jeder Stufe läuft Beize. Erst fertig bauen, dann einmal von Grund auf
gestalten (Phase D). Was der Besitzer will, steht mit Datum dabei.

1. **Apps fertig machen** (ADR 0039). Alle Stufen selbst entscheiden, bauen und im Bild prüfen; schnelle Apps, wenig Logik, je App ein Test von etwa einer
   Minute (25.12.). Seine Apps: Brave Origin, 1Password, JetBrains Toolbox, Prism Launcher, Bruno; Docker danach mit eigenem ADR; Thunderbird ganz hinten,
   nur zum Testen und als Rückfall, denn er möchte irgendwann ein eigenes Mailprogramm von Beize (28.12.). Vorhandene Bausteine benutzen, keine neuen Knöpfe.
   **Keine Funktion scheitert leise** (27.12.): Jede geht, fragt oder sagt sichtbar, dass es sie noch nicht gibt.
   - **Fehlt noch:** Bildschirm teilen; hell und dunkel nimmt Brave erst beim nächsten Start; die Medien-Kachel sieht Brave nicht (kein MPRIS durch den
     Vermittler) und holt die App nicht nach vorn; Schlüsselbund, SSH-Agent, 1Passwords CLI; Symbole in der Menüleiste; Öffnen
     beim Anmelden; Eingabemethoden (`text-input-v3`); Bilder in der Zwischenablage behalten.
   - **Dürfen Apps Mitteilungen schicken?** Heute jede ohne Frage; macOS fragt je App. Entscheiden, mit dem Stummschalten.
   - **WhatsApp Web in Brave:** Die Mitteilung kommt mit Braves Symbol (Beize liest keine fremden Bilder, ADR 0040 §2: neu entscheiden) und ohne „Reply“
     (die Testseite bekam es, also schickt WhatsApp es wohl nicht mit; am Aufruf belegen).
   - **Brave:** Start 0,8 bis 1,1 s, dem Besitzer „eher lahm“; die Sandbox kostet nur 50 ms, vermutet ist das Einrichten der Karte (NVK, rund 0,3 s). Mit
     `~/hw-logs/start.sh` und `--trace-startup` am PC messen, dann entscheiden. Nach dem Verlust der Karte hing es 20 s (Chromium wartet auf seinen
     Hauptprozess), warum, ist offen. Es hat seinen Absturzmelder noch, weil der Grafikabsturz (unten, Messbau) ihn braucht: Bis dahin kann ein Absturz
     ein gerade ausgefülltes Passwort auf die verschlüsselte Platte schreiben. Danach `closed-memory` auch für Brave. Welches Gerät zink nimmt,
     prüft kein Test richtig (der Loader lädt lavapipe immer mit).
   - **Bekannte Grenzen von 1Password:** Was es speichert, liegt in „Downloads“, auch für Brave lesbar (einen unverschlüsselten Export nach Gebrauch
     löschen). Friert es ein, sperrt es erst, wenn es weiterläuft. Gekapert könnte es über polkit nach einer fremden Aktion fragen; der Dialog nennt nicht den
     Fragenden. Kopiert eine App ohne Fenster davor, hält der Compositor die App mit der Tastatur für die Besitzerin (nur nicht geheimer Text).
     Quick Access ist immer 412 px hoch, das setzt 1Password.
   - **Aussehen fremder Apps:** Mit einem Theme aus dem Web Store hat Brave eigene Knöpfe. Versuch: „Schwarz“ als dritte Fassung von Beizes GTK-Thema (Farben wie
     Just Black), erst als Bild. Knöpfe in GTK 4 und libadwaita über `~/.config/gtk-4.0/gtk.css`, mit der ersten solchen App. Offen: helle
     Haarlinie innen an dunklen Fenstern; Titelzusatz „ - Brave Origin“ kürzen; App-Menü in Beizes Menüleiste (später, eigenes ADR).
   - **Schrift in Menüs von Brave und 1Password bleibt 13 px** (28.12.: „100% same mit windows“). Ab Chromium 161 fällt ein Pixel weg; dann wird
     `bz smoke --only brave` rot, und Beize geht einen Schritt hoch (messen), sobald Brave **und** 1Password so weit sind.
   - **Unbekannte Schriftnamen** werden in GTK zu Noto Sans CJK statt Inter: Ein `59-beize.conf` mit sans-serif → Inter behebt es (probiert; „Segoe UI“
     braucht es über system-ui).
   - **Dateidialog, offen:** „Devices“ in der Seitenleiste, sobald Beize Sticks einhängt (dann auch `fsck.exfat`, heute prüft exFAT niemand); nach einer
     Spalte sortieren; seine feste Größe (920 × 608).
   - Ohne Test im echten Bild: gezogene Symbole (Drag-and-drop), Dialoge über ihrem Fenster. Zu entscheiden: `bz smoke --only brave` einmal in der Woche in der CI.
   - Fehler in Chromium (Rand nach Start im maximierten Zustand): nach `docs/upstream.md`, wenn der Besitzer ihn melden will.
   - Installiert wird im Terminal (26.12.); die App dafür (Stufe 6) hat keine Eile.
2. **Mitteilungen, der Rest** (ADR 0040): ein Dienst, der sich nicht heilt, „Gerät antwortet nicht“ und „Firewall lädt nicht“ als Meldung. Mit den Einstellungen:
   eine App stumm schalten, „Nicht stören“ auf Zeit und mit Ausnahmen. Ohne Test im echten Bild: Update wartet, Update startete nicht, Firewall aus, von
   oomd beendet; Antworten aus Brave; das Touchpad.
3. **Beize als Ganzes** (29.12.: „wie fühlt es sich an, spielt alles ineinander?“): den Alltag durchgehen wie ein Benutzer (anmelden, AirPods verbinden, Anruf,
   laden, sperren, Vollbild), mit macOS vergleichen, selbst entscheiden und planen; Sichtbares erst als Bild.
   - **AirPods verbunden:** Auf dem Schirm sagt es nichts. Die einzige Stelle, an der der Besitzer nicht wusste, ob es geklappt hat.
   - **AirPods, träge** (0.5.170): von der Verbindung bis „Connected“ 2,4 und 3,2 s, der Ton begann 1,8 und 3 s danach (ob er da erst abspielte, sagt das
     Protokoll nicht). Bild und Ton vielleicht leicht versetzt: messen, ob PipeWire ihre Verzögerung kennt.
   - **Pille oben in der Mitte der Leiste** (`docs/facelift.md`; nur, wenn sie gut ist und nicht zu viel): zeigt wie die Dynamic Island kurz einen
     Zustand. Nichts Dauerhaftes, im Vollbild allein, kein Browser-Download. Abzugrenzen von Mitteilungen und Lautstärke-Anzeige (`hud.rs`).
   - **Wer benutzt gerade den Bildschirm?** Wie Mikrofon und Kamera in der Leiste, sobald Apps ihn teilen können: Es gilt nur, wenn die App es weder
     unterdrücken noch umgehen kann, auch im Vollbild.
   - **Apps im Hintergrund:** wo man sie sieht und beendet (1Password läuft ohne Fenster weiter).
4. **Suche** (26.12.; Vorbild Spotlight, Super-Taste, ADR 0028): vor Stufe 5, damit nicht jede App ins Dock muss. Zuerst nur Apps öffnen.
5. **Sift, danach Dateien auf dem Schreibtisch** (26.12.), eigenes ADR; Sift übernimmt die Liste des Dateidialogs.
6. **AirDrop und AirPlay nativ** (2.12.), eigenes ADR mit Belegen: ohne App, eigene Dienste, Hardware bis ~20 € erlaubt, null Last ohne Nutzung. Erst AirDrop,
   dann AirPlay senden, zuletzt empfangen. Nichts als „geht nicht“ abhaken: selbst belegen (Vorbild: Pixel 9/10).
   - AirDrop: BLE, AWDL, mDNS auf `awdl0`, HTTPS (`/Discover`, `/Ask`, `/Upload`). Zu belegen: was das iPhone bei „Jeder für 10 Minuten“ prüft; ob der AX211
     AWDL neben der Verbindung kann (sonst USB-Stick, mt76) und ob iOS 26 Wi-Fi Aware nutzt; BLE-Filter im Controller (`AdvertisementMonitor1`).
   - AirPlay senden: Suche nur bei offenem Ausgabe-Menü, Ziel als PipeWire-Ausgabe. Empfangen: Socket-Aktivierung, HomeKit-Pairing, PTP; Spiegeln braucht
     „fp-setup“ (rechtlich prüfen, Entscheidung des Besitzers).
7. **Phase D, Facelift:** Auftrag und Wünsche in `docs/facelift.md`, eigener Chat; auch das Demo-Glas wird dort echtes Glas.
   - **Greeter und Sperre:** Fassung A ist gebaut und am PC abgenommen (21.12.). Aus den Wünschen vom 17. und 19.12. offen oder dort zu prüfen: beim Abmelden ein
     Zeichen, dass der Klick ankam; mehr Gewicht im Übergang; später der Akku. Dazu: Kontrast von Weiß auf hellem Hintergrund; der Greeter
     kennt das Erscheinungsbild des Kontos nicht und ist hell; nach zu vielen Versuchen bleibt das Feld bedienbar und zählt nicht herunter. Vorbilder
     `~/hw-logs/stick-20261223/beize-ref/` (`Sperrbildschirm.jpg`, `sperrbildschirm-pinjpg.jpg`).
   - Frage dazu: Sichtbares gleich gestalten, wenn es gebaut wird (Vorbild, Entwurf, Freigabe, Code). Ersetzt das Phase D?
8. **„Reset“** (27.12.), der Besitzer sagt, wann: Beize schlank, sauber und offensichtlich machen. Erst eine Seite zeigen (was es gibt, wozu, wie groß, was weg oder
   zusammen kann), er entscheidet, dann umbauen. Kein Umbau nebenbei. Dazu: ein Eintrag im F8-Menü statt drei (UEFI OS, Beize, Fallback Beize), ohne den
   Rückfall zu verlieren; ein schlankeres Image; ein Programm für Shell, Terminal und Anmeldung (~4 MiB).
   **Beize baut Beize:** bauen, testen und Claude Code direkt auf Beize statt in WSL. Es fehlt: KVM im Kernel, eine Umgebung zum Bauen getrennt vom System,
   Claude Code dort geprüft, der Git-Schlüssel aus 1Password. **Messbauten per Klick:** ein Schalter „Testversionen“; „Check Now“ findet nur ganze Releases.
9. **Bildschirmfotos** (31.12., „viel später“): eine eigene App dafür. Heute liegt ein Foto nur im Arbeitsspeicher (`screenshot.rs`) und ist nach dem
   Abmelden weg. Fotos sind nur für die Person: Keine App in der Sandbox sieht sie ohne Freigabe, auch nicht, wenn sie später im Home liegen.
   Heute gibt es nur den ganzen Schirm per Taste (Super+Shift+3, Druck), ohne Ausschnitt, Vorschau oder Kopieren.
   **Vorbild Windows:** der Text im Bild lässt sich markieren und kopieren (Snipping Tool, mag der Besitzer). Dafür ein fertiges, kleines, offenes
   Modell nehmen, nicht selbst trainieren; Größe, Tempo und Trefferquote (auch Umlaute) vor der Wahl messen. Zahlungsdaten sind ihm wichtiger als Passwörter.
   **Text im Bild erkennen, örtlich:** nur, wer es will, lädt das Modell herunter; im Image ist es nicht, ohne es geht alles andere wie sonst. Es läuft
   nur auf Wunsch zu einem Foto, in einem eigenen Prozess ohne Netz, ohne Dateien und ohne Schreibrecht, der danach endet; der Text geht nur an die Foto-App
   und steht in keinem Protokoll und keinem Suchindex. **Warnung vor dem Teilen,** wenn Zahlungsdaten oder ein Passwort zu sehen sind: Karten und
   IBAN erkennt eine Prüfsumme sicher genug, ein Passwort nur ungefähr. Also ein Hinweis, nie ein Versprechen. Er steht
   in der Vorschau gleich nach dem Foto, mit **„Ohne Zahlungsdaten kopieren“**: Danach fügt Strg+V die geschwärzte Kopie ein (Idee des Besitzers). Nie von
   selbst beim Einfügen tauschen: Man bekäme etwas anderes, als man kopiert hat. Schwärzen ersetzt die Bildpunkte, kein Weichzeichnen. Eigenes ADR.

**Vor dem ersten Release, das stehen bleibt:**
- **Lizenztexte im Image fehlen** (keine einzige Datei). Nach `/usr/share/licenses`, wie Fedora und Arch, und eine Prüfung in `bz`. Auch die SBOM fehlte auf
  GitHub, obwohl sie im Ordner liegt; Ursache offen.
- Hardware anderer Rechner (#17): Intel und AMD auf der GPU, Ton von Notebooks (SOF) und WLAN anderer Hersteller mit ihrer Firmware, Tethering mit dem iPhone (`usbmuxd`).
  WPA2/WPA3-Enterprise (heute tut ein Klick nichts, `wifi.rs` `press`). Schutz gegen ältere signierte Versionen (ADR 0020, „Epoche“, nur entworfen).
- Für M4/M5: #19, #36, #38. BTF im Kernel (#14) nicht jetzt (25.12.).

## Leistung

**Maßstab (Besitzer 21. und 30.12.):** nicht „so gut wie andere“, sondern das physikalische Minimum; „butterweich bei 240 Hz, auch im Gefühl“, flüssig auch auf
UHD-Grafik von 2018. Eine Animation kostet nur ihre bewegte Fläche; was auf eine Hardware-Ebene passt, kommt dorthin. Aussehen bleibt Pixel für Pixel gleich,
jeder Schritt mit Messung vorher und nachher. Berichte: `docs/berichte/last-gpu.md`, `last-ganz.md`.

- **Späte Bilder am PC** (0.5.170): Von 194 einzeln gemeldeten, die an der GPU lagen, waren 136 vor dem Vblank fertig, aber weniger als 0,9 ms davor: Das reicht der
  Karte nicht. Von 4,17 ms bleiben also 3,3. Bei 103 war die GPU über 1,5 ms aufgehalten (Stau der GSP, ADR 0027 §6). Zwei Wege: das Glas des
  Alt+Tab billiger machen (1,16 MP, 1,6 ms je Bild des Videos dahinter), oder das nächste Bild schon zeichnen, während eines wartet
  (`Output::busy`); das kostet ein Bild Verzug, also erst, wenn der Besitzer Ruckeln sieht.
- **Schwache Karte:** nicht gemessen, bis `hw-test.sh intel` lief.
- **Terminal, bunte Flächen:** 24,5 ms CPU je Bild bei 318 × 66 (alle Threads), 5,6 ms bei 80 × 24: zu viel, als Nächstes an der Last.
- Offen: Hardware-Ebenen (F5, kein Direct Scanout); gemeinsamer Pipeline-Cache für den Start.
- **Verdacht, nicht belegt:** Wird ein Bild verschoben (`Frame::Deferred`), hält nichts die Puffer der Fenster, die schon in eine Vorschau von Alt+Tab oder
  eine Animation gezeichnet sind; eine App könnte zu früh wieder hineinschreiben. Kaum erreichbar. Halten müsste man sie bis zum nächsten Bild (`hold_read`).

## Nächster Messbau (Besitzer misst)

0.5.172 auf der RTX gemessen am 2.1. (`~/hw-logs/results/results-20270102-110638`): kein Absturz, keine Störung der Karte, alle Fragen mit Ja beantwortet. Es zählen
`update-corrected.txt` und `scenes-corrected.txt`: Nach 11 s Schlaf lagen die Marken neben dem Journal (`/proc/uptime` läuft im Schlaf weiter; behoben, sie stehen jetzt im Journal).
- **Zu späte Bilder** über einem bewegten Fenster, heutiges Glas: Alt+Tab 21,5 %, Kontrollzentrum 6,2 %, Liste 4,6 %, Dock im Vollbild 2,5 %, Menü 1,4 %, einzelne Mitteilung 0,6 %, ohne
  Fläche 0,3 %. Alt+Tab in jedem Durchgang, die beiden anderen fast nur in je einem. Die GPU-Zeit trennt die Flächen nicht: 1,0 ms mit und ohne, im Vollbild 0,23; warum, ist offen.
- **In Ruhe** brauchten Shell, Compositor und Terminal in 20 s keine messbare Rechenzeit (unter 10 ms), auf der RTX wie auf Intel.
- **Intel UHD 770** (0.5.173, `results-20270102-125326-intel`): kein Absturz, keine Störung, „ja sehr“ flüssig, Entsperren „viel besser als früher“. Ein Bild hat bei 240 Hz 4,17 ms.
  Hier trennt die GPU-Zeit die Flächen sauber: das bewegte Fenster allein 2,32 ms, dazu Menü 0,20, einzelne Mitteilung 0,22, Dock 0,74, Kontrollzentrum 1,49, Liste 1,66,
  **Alt+Tab 6,00 ms**. Zu spät: Menü, Mitteilung und Dock unter 1 %, Kontrollzentrum 49 %, Liste und Alt+Tab fast jedes Bild (die Anzeige läuft dann gleichmäßig mit 120 Hz und darunter),
  beim Entsperren 74 bis 95 %. Ziel für das neue Aussehen: Kontrollzentrum und Liste zusammen mit dem Fenster unter 3,4 ms, also je höchstens rund 1 ms.
- **Intels Takt** blieb dabei bei 700 von 1600 MHz, auch wenn Bilder zu spät kamen (Alt+Tab 850 bis 1350). Darum gleicht der gebremste Durchgang (800 MHz) dem normalen, nur das Dock
  wurde dort spät (92 %). Zu prüfen, vermutlich viel Gewinn für wenig: dem Kernel sagen, bis wann ein Bild fertig sein muss (`SYNC_IOC_SET_DEADLINE`), dann taktet i915 höher.
- **Schwarzer Start,** einmal, der erste nach „Update and Restart“: Der Greeter zeichnete nach 4,4 s, der Monitor blieb schwarz (vielleicht ohne Signal), auch als der Besitzer die Maus
  bewegte. Nach 178 s drückte er die Einschalttaste (Schlaf), nach dem Aufwachen war das Bild da. Das Protokoll gleicht den guten Starts von 0.5.168 bis 0.5.171: Das Startlicht stellt
  2560x1440 bei 239 Hz ein, der Compositor übernimmt den Modus, ohne ihn neu zu setzen. Danach setzt ihn bis zum Schlaf niemand mehr. Belegt ist nicht, woran es lag. Als Nächstes:
  lesen, ob nouveau nach dem Umschalten prüft, dass die DisplayPort-Verbindung steht, und was es dabei ins Protokoll schreiben könnte.

0.5.171 gemessen am 1.1. (`~/hw-logs/results/results-20270101-163946`): 12 grün, kein Absturz, keine Störung der Karte. Gut laut Besitzer: Einfügen und der
Hinweis bei „Paste“, der Hinweis nach einem Nein, Tab halten, Minimieren, Scrollen mit dem Mausrad, 1Password neu öffnen; nichts kam ungewollt nach vorn. Offen daraus:
- **Der Link aus 1Password** kam zweimal in Brave an, Brave blieb hinten: 1Passwords eigener Kern gibt kein Token mit (ADR 0030). Behoben, am PC noch zu sehen.
- **Der blaue Punkt** im Dock (ein Fenster wartet dahinter) war vom normalen kaum zu unterscheiden: jetzt 8 px und kräftig blau, der normale 5 px und blasser.
- **Der Hüpfer** war zu schnell vorbei: jetzt 16 px hoch in 0,44 s, mit einem kleinen zweiten.
- **Der Punkt für Mikrofon und Kamera** ist neu gebaut: klein in der Ecke, unter der Maus eine Kapsel, im Vollbild am selben Platz, mit „Stop“.
- **Nicht gemessen:** Brave im Alltag (der Teil dauerte 0,6 s), also auch Braves Grafikabsturz nicht; `op` (nicht eingerichtet); Webcam (keine da).
- Wunsch, „später mal“, wenn die wichtigen Apps fertig sind: Tabs im Terminal, aber schlicht wie heute für den, der sie nicht braucht.

Beim nächsten Messbau zu prüfen (Ablauf in `docs/hardware.md`):
- **„Quit“** bei 1Password, dann sofort wieder öffnen; ein Klick neben Mitteilungen und Kontrollzentrum über einem laufenden Video.
- **0.5.172, `hw-test.sh intel`:** zweimal, das zweite Mal gebremst auf ein Notebook von 2018. Alle Flächen öffnet das Skript selbst (`measure/hand.rs`, Maus und Tastatur über
  uinput), die Grafikkarte läuft vorher warm. Der Bau mit dem neuen Aussehen nimmt dasselbe Skript; `hand.rs`, `BEIZE_LOAD_WHILE` im Lasttest und die Zeile in `ci/measure.sh`
  stecken nur im Zweig `measure/desktop-0.5.173` und müssen mit.
- **Braves Grafikabsturz** (0.5.161: `gsp: mmu fault`, Karte verloren): wohl unser Mesa-Patch 0001, der einen Adressbereich zu früh zurückgab
  (`~/upstream/vorgaenge/nouveau-vmm-unref`), behoben, am PC nicht belegt. Kein `mmu fault` nach einer Stunde Brave mit Minimieren und Video, und
  `freed N GPU objects` unter 1 ms.
- **GPU-Zeit:** Rauch ums Kontrollzentrum beim Öffnen und mit Video dahinter, Scrollen bei geschlossenem, Glas der Liste über einem Video, Maus bewegen, Greeter und Sperre.
- **Noch nie am PC gesehen:** Wechsel zwischen Kabel und WLAN bei offenem 1Password; Titelleiste fremder Apps folgt hell und dunkel; Regler im
  Kontrollzentrum aus der Blase heraus ziehen; „Forgot your password?“ am Greeter (kommt nach drei falschen Passwörtern) mit dem Recovery-Key; Webcam und Gamepad;
  Auswahl des Admins im Anmeldedialog; der blaue Punkt am Beize-Zeichen; Startbild und Bild beim Herunterfahren; Ton über das Mikrofon der AirPods.
- **Später zu messen:** die echte Wächterfrist (iTCO startet evtl. erst beim zweiten Ablauf neu) und ob der Timer nach einem guten Neustart weiterläuft (er träfe
  Windows); Wirkung von RAM-Löschen parallel, iwd ohne feste Sekunde, `udevd`-Stopp ohne `usb_id`; AirPods: Lautstärke im Ruhezustand und
  neu koppeln mit verlorenem Schlüssel (Kernel-Patches 0006, 0007), Weggehen; Helligkeit über DDC/CI.
- **Im Testskript:** Fehlersuche im Journal auf Zeilen von `beize-`-Programmen beschränken (`systemd-run` schreibt seine Befehlszeile mit, zweimal falsch rot);
  Fenstergröße mit `stty size`; Passwort → Desktop mindestens fünfmal je Bau am selben Tag.

Sagt der Besitzer „Hardware-Test fertig“:

1. `D:\beize-test\results-*` (das neueste) nach `~/hw-logs/results/`, `ci/hw-verdict.sh` darauf, dazu `answers.txt`, `net.txt`, `net-state.txt`, `update.txt`.
2. Rot und OFFEN bis zur Ursache lesen, beheben, hier ersetzen.
3. Prüfen, ob das Release auf GitHub weg ist (löschen darf es nur der Besitzer). Ältere Messbauten auf dem Stick (`D:\beize-0.5.*`)
   löschen, ohne zu fragen (Besitzer 28.12.).

## Offen, mit Ort

**Anmeldung und Rechte**
- Sicherheitsschlüssel (FIDO2) prüfen. Fingerabdruck wartet auf einen Sensor (vor dem Kauf gegen die Liste von libfprint). Keine automatische Anmeldung.
- Der Schlüsselbund öffnet mit dem Passwort der Anmeldung und bleibt gesperrt offen (ADR 0036 §1.5): mit den Apps bauen.
- Anmeldedialog: Der Cursor blinkt nicht. Nicht im Smoke: `CancelAuthentication` und die Warteschlange.
- `beize-login` fragt systemd synchron (bis 25 s je Aufruf). Ein hängendes PAM-Modul endet nach 120 s (`pam::STEP_LIMIT`, nur als Unit-Test geprüft).
- Absturzbilder: Greeter und Sperre schreiben im Release keine. Die Shell schreibt welche, in ihnen kann ein gerade getipptes Passwort stehen: Der Puffer von
  `beize-ui/src/field.rs` bräuchte `MADV_DONTDUMP`.
- Firewall lädt nicht: Eine schon bewährte Version läuft offen weiter, ohne es zu sagen.

**Ton, Bluetooth, WLAN**
- Ton: gehaltene Lautstärketasten wiederholen nicht; pipewire-alsa ungeprüft. Die Lautstärke-Anzeige blieb einmal aus, wenn eine App die Lautstärke
  änderte (Gate 20.12.; rund 230 Versuche fanden es nicht): beim nächsten Rot zuerst `sound routes: …` im Journal lesen; steht dort nichts, hat
  PipeWire die Route nicht gemeldet.
- Bluetooth: „Gerät vergessen“ mit den Einstellungen; eingehendes Koppeln prüft der Smoke nicht; kein Akkustand (kein UPower).
- Bluetooth, selten rot im Test, Ursache nicht belegt:
  - Neu koppeln blieb 60 s ohne Antwort (`lost_key`, 23.12., `~/hw-logs/bluetooth-lost-key/`); Beize beendet es jetzt selbst mit „Couldn't Pair“.
  - Beide Seiten verbinden AVRCP zugleich, „already in progress“ (29.12., `~/hw-logs/bluetooth-avrcp/`); ob danach etwas fehlt, ist nicht geprüft.
  - bluetoothd stürzte einmal beim Aufräumen ab (28.12., `avdtp_unref` aus `media_endpoint_cancel`), in 22 Versuchen nicht wieder. Der Auslöser, das Ende von
    WirePlumber, ist behoben (PipeWire-Patch 0006, eine Ausnahme des Besitzers für einen fremden Patch).
- WLAN: Einfügen und Caps Lock im Dialog; Schloss, Vergessen, Passwort ansehen mit den Einstellungen; der Smoke prüft nur den Admin. Aus und Neustart
  binnen 5 s geht verloren (systemd-rfkill, wie GNOME).
- Medien: kein Cover (braucht einen abgeschotteten Bild-Dienst, ADR 0035 §5).

**Grafik und Start**
- Skalierung: kein Gate-Szenario bei Faktor ≠ 1 (1,5 nur in der Galerie). NVIDIA über HDMI hat kein DDC/CI.
- NVK: eine Tabelle im Shader las Unsinn (Reproduzierer fehlt; Kommentare in `quad.frag`, `backdrop.frag`, `quad.vert`); 9 späte Bilder je Sitzung bis
  zum ersten Zeitstempel (in Mesa).
- Platzhalter in Feldern halten im dunkelsten Fall nur 2 : 1 (`tokens.rs`): mit dem Facelift.
- Verschlüsselte TPM-Sitzungen des Kernels sind aus, bis sie beim Start keine Zeit kosten (`kernel/config/30-security.config`).

**Fehler anderer, nach einem Beleg upstream:** WirePlumber `g_closure_unref` (wohl mit PipeWire-Patch 0006 weg) und „Stale file handle“, wenn bluetoothd endet;
`unexpected call, connected_profiles` in `bluez5-dbus.c`; PipeWires 200 ms bei AVRCP (`TRANSPORT_VOLUME_TIMEOUT_MSEC`); logind speichert nach
`session_stop()` das neue Display nicht; systemd-growfs `crypt_resize` EPERM bei jedem Start (harmlos, #22); `device_bonding_complete` in BlueZ; nouveau sichert
beim Neustart den Grafikspeicher, obwohl ihn niemand zurückholt (`NVKM_POWEROFF` statt `NVKM_SUSPEND`, spart auch 200 ms).

**Grenzen für die Leistung fehlen noch:** Größen hält `sizes.toml` fest, Startzeit von Apps, erster Ton, Speicher und Arbeit im Leerlauf misst der Smoke nur
und schreibt sie hin. Wird etwas davon schlechter, sagt es niemand: je eine Ratsche, soweit die VM es ruhig genug misst.

**Testsystem** (Besitzer 20.12.: muss sein, hält Beize aber nicht auf; bis dahin nur, was einen Fehler verdeckt oder falsch Alarm schlägt)
- Ein frischer Agent baut Fehler ein und sucht Fallen: altes Abbild, falscher Stand im Bericht, Reste nach einem Abbruch, Tests, die nichts geprüft haben.
- Entscheidungen prüft man ohne VM, in jeder Reihenfolge (so `beize-login` und `lock/logic.rs`); als Nächstes die Fenster. Offen, ob das auch Menüs und
  Animationen trägt, und eine feste Schnittstelle (was liegt wo, auch für Screenreader) statt Logtexten.
- Leistenmenüs und Fensterknöpfe nach Namen; Rot sagt immer „Beize“ oder „Testsystem“; Fristen an einer Stelle; eine Regel für `sleep` und für Schritte vor `&&`
  oder einer Pipe in Gastbefehlen. Was sich prüfen lässt, wird eine Prüfung; Regeln, die niemand braucht, gehen.
- Lücken: `hanging-restart` ruft `beize-hang-ends` von Hand auf; `lost_key` erzwingt die Wettläufe nicht. Eine echte Grafikkarte gibt es in der VM nicht.
- `ci/buildroot/create.sh` prüft rustup nur gegen die Liste, die es selbst lädt: eigene Prüfsumme mit der nächsten Erneuerung des Buildroots.
- #5 (derselbe Bau aus der CI): Es bleiben `libdevmapper.so.1.02` und `libncursesw.so.6.6`. xkeyboard-config bleibt 2.48, bis es ein signiertes Archiv gibt (#20).
- **Seltenes, nur verfolgen, wenn es wiederkommt** (Logs in `build/work/logs/failed`): der Greeter kam 60 s nicht; erster Start wartete auf
  `/dev/gpt-auto-root-luks` (17.11. und 31.12., `~/hw-logs/gpt-auto-root-luks/`: `systemd-repart` war fertig, udev meldete die neue Partition nie); das Startlicht hart beendet, danach 10 s schwarz (`greeter-start`, 25.12.; in 200 Versuchen nicht wieder; vielleicht
  `kernel/patches/0014`): zuerst `logs/boot/smoke-greeter-start/light-left-screen.ppm` sichern.

## Beim Besitzer

- **Upstream senden:** Stand je Patch und Bericht in `docs/upstream.md`.
- **Messbau** am PC, wenn er ansteht. **Windows:** `nvlddmkm` 153 nach Messbauten zählen (`docs/hardware.md`); 0 seit 30.10. 22:23.
- **1Password am PC mit seinem Konto:** Quick Access (Strg+Shift+Leertaste); sperrt es nach der Zeit; geht ein kopiertes Passwort wieder aus der Zwischenablage?
- Bilder, die ihm gefallen, in `D:\beize-ref\` sammeln.

## Entscheidungen, die nur hier stehen

- **Beizes eigene Apps ohne KI-Assistenten** (11.12., für Mail, Übersetzer usw.): klassische Werkzeuge, die der Nutzer selbst beherrscht und deren Bedienung man
  sieht. Stille, kleine, örtliche Helfer wie Code-Vervollständigung sind gut, KI-Agenten im Terminal auch. Nichts, was gegen den Nutzer arbeitet: keine
  Werbung, keine Popups (Vorbild Brave, nicht Chrome).
- Maßstab: `CLAUDE.md`, „Wofür“. Erst Beize einsatzbereit machen, dann gesammelt die Fehler; sofort nur, was Daten, Sicherheit oder die Arbeit trifft.
- Fehler, die nur manchmal kommen: Ursache belegen, beheben und mit einem Test absichern, der sie erzwingt (27.12.: „soll nie wieder kommen“).
- Menüleiste über Vollbild darf dunkel satter/hell blasser wirken; fremde App-Symbole behalten ihre Form; Apples Icons und „macOS-Look“-Sets tabu (VISION);
  Kontrollzentrum-Pille grau 34 %, Menüleiste weiß 12 %, Menü-Glas 80 %; Animationswerte von 0.5.131, Alt+Tab-Ring 0,1 s, Schließen 0,2 s.
- Ein Video läuft nach dem Aufwachen hinter der Sperre weiter: so gelassen (27.12.).
