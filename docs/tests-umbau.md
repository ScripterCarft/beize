# Auftrag: Tests, die springen statt warten

Entschieden mit dem Besitzer am 1.1.2027, gedacht für einen eigenen Chat. Ist alles umgezogen, kommt das Bleibende nach `docs/werkbank.md` und diese Datei weg.

**Ziel:** „Wir testen so, als ob das irgendein Benchmark ist, über den wir keine Kontrolle haben. Wir warten ganz brav, dabei ist alles von uns.“ Was Beize selbst
entscheidet oder zeichnet, prüft ein Test ohne VM, mit einer Uhr, die er selbst stellt. In die VM kommt nur, was ein echtes System braucht. Alles läuft weiter vor
jedem Push; nichts wird auf die Nacht verschoben (ausdrücklich nicht gewollt).

## Was bekannt ist (gemessen am 1.1.)

- Das Gate braucht 430 s, der Smoke davon 415 s. Die Szenarien dauern zusammen gut 37 min, rund sechs VMs laufen zugleich; mehr geht unter WSL nicht, ohne dass alle
  stocken (`NESTED_MEMORY_MIB`). Jede Funktion macht es länger.
- `animations` braucht 156 s, weil jede Feder 20-mal langsamer läuft (`SLOWER`): Nur so trifft der Test in einer VM sicher die Mitte einer Animation.
- **Zeichnen ohne VM geht schon:** `beize-ui-test --offscreen` in `bwrap` mit `build/sysroot/usr` als `/usr` und `VK_ICD_FILENAMES` auf `lvp_icd.x86_64.json`:
  0,5 s für das Beispielfenster, dreimal bitgleich. Der Baustein heißt `Offscreen` (`os/beize-ui/src/offscreen.rs`).
- **Der Compositor hängt fest an der Hardware:** `State::new` verlangt `LibSeatSession` und `Libinput`. Grob gezählt: `session` 10 Stellen in 4 Dateien, `libinput` 3 in
  einer, die GPU 78 in 16, die Uhr 53 in 11 (viele davon messen nur beim Zeichnen).
- **Galerie** (nur auf Zuruf und nachts): 21 Zustände, hell und dunkel, auf drei Bildschirmen, also 126 Bilder; fünf weitere Ordner legen andere Szenarien daneben.
- **Nicht noch einmal:** eine Auswahl der Tests nach geänderten Pfaden. Gebaut, gemessen, zurückgebaut (`docs/werkbank.md`): 79 % der Pushes brauchten alles.

**Vorbilder:** niri (Rust und Smithay wie wir) startet seinen echten Kern im Testprozess, mit Wayland-Clients über ein Socketpaar und einem Ersatz für den
Bildschirm; die Uhr stellt der Test, Animationen lassen sich auf einen Schlag beenden
([Aufbau](https://raw.githubusercontent.com/niri-wm/niri/main/src/tests/fixture.rs), [Animationen](https://raw.githubusercontent.com/niri-wm/niri/main/src/tests/animations.rs)).
Mutter und KWin testen ebenso ohne Bildschirm, Weston, Mutter, ChromeOS und Android vergleichen Bilder mit gespeicherten.

## Was die Suche ergab (1.1., Schritt 1 ist fertig)

36 Szenarien im Gate, zusammen 2222 s. **Keines fällt weg.** Da sechs VMs nebeneinander laufen, zählt die Summe: 20 s weniger in einem sparen 3 s am Gate. Mehr VMs
trägt der PC nicht (Besitzer 1.1.: bleibt fest).
- **Teilen** (Logik und Bilder ohne VM, ein kurzer Rest bleibt): `app-from-vendor`, `animations`, `notifications`, `desktop`, `desktop-menus`, `files`, `camera`.
- **Frist stellen:** `desktop-lock`, `desktop-crash`, `greeter-broken`, `greeter-waits` (nur mit Änderung am Produkt: `START_BOUND_USEC` steht fest im Programm); zu
  prüfen `hanging-restart`, `hanging-sleep`. Die übrigen 23 bleiben, wie sie sind.
- **`animations`:** Von elf Prüfungen kommen höchstens vier ohne die Shell aus (`key_while_opening`, `closing`, `click_while_snapping`, ein Teil von
  `click_while_minimizing`). Mit ihnen beginnt der Versuch; erst danach entscheidet sich, ob auch die Shell in den Test kommt.
- **Bilder erst nach dem Kern:** Das Glas zeichnet der Compositor (`glass.rs`), ein Bild der Shell allein hätte keines.
- **Fünf Schalter für Tests stecken im fertigen System** (`BEIZE_ANIMATIONS_SLOWER`, `BEIZE_VBLANKS_LATE`, `BEIZE_SCREEN_OFF_AFTER`, `BEIZE_SCREEN_FADE`,
  `BEIZE_LOSE_DEVICE`): keine neuen, und mit dem Umzug so viele wie möglich weg.

Reihenfolge deshalb: Regel für Neues, schnelle Gewinne (Passwörter, Verteiler, Fristen), Mitteilungen und Fragen mit gestellter Uhr, der Versuch mit dem Kern,
Bilder, kurze Reste zusammenlegen.

## Was seitdem gilt (1.1.)

**Rechenzeit zählt wie Zeit** (Besitzer: „Wenn etwas kaum Zeit einsparen würde aber das ganze plötzlich 5x weniger kostet ist das ein sehr großer Erfolg“), und was
erreicht ist, hält sich selbst:
- `smoke/usual.txt` hat je Szenario Sekunden und CPU-Sekunden; deutlich mehr hält den Push an.
- Eine aufbewahrte Testfassung, die ohne neuen Inhalt noch einmal gepackt wird, steht als „note“ im Lauf, und ihre Rechenzeit gilt als Mehrverbrauch.
- `pause.rs` zählt die festen Pausen: Eine mehr ist rot, eine weniger senkt die Zahl. Dazu gehören `sleep` ab 0,3 s in Befehlen und Skripten; ein Blick in einer
  Schleife (`look_again`) zählt nicht, muss aber in einer stehen und höchstens 0,5 s dauern. Nicht gesehen wird eine Pause, die nur länger wird.

**Gemacht:** Das Passwort kommt, sobald die Frage zuhört. Die Fassungen für die Updates bleiben von Lauf zu Lauf; vorher wurde `/usr` dreimal je Lauf gepackt
(neben den VMs 426 CPU-s, ohne neue Fassung 171). Wie lange eine Mitteilung bleibt, prüfen Tests ohne VM. Dabei gefunden, hilft auch dem PC: Scrollen in der
Dateiliste mit langen Namen 6,0 → 0,2 ms je Bild, buntes Terminal 13,4 → 4,2 ms.

**Eingebaute Fehler** (ein Agent, der die Tests nicht kannte): zuerst 4 von 20 gefunden. Für die 16 anderen gibt es jetzt Tests, zwölf davon ohne VM, und dieselben 20
werden alle gefunden. Das belegt, dass diese Lücken zu sind, nicht wie viele es noch gibt: Die Tests entstanden in Kenntnis der Fehler. Woran es lag:
- Die Entscheidung stand mitten in Code, der einen Bildschirm braucht. Herausgezogen (`last_shows`, `Bar::shows`, `gives_way`, `judge`) ist sie ohne VM prüfbar.
- Bilder wurden gemacht, aber nicht verglichen: Das Musterfenster von Beize UI zeigt jetzt auch eine Dateiliste.
- Die Wächter bewachte niemand: Drei solcher Fehler stehen jetzt in `ci/self-check.sh`.

Was kein Test sieht: ob der Aufruf die richtigen Werte übergibt, etwa `sleep_may_come` das Bild des Sperrbildschirms. In der VM ist es immer vor dem Schwarz da.

**Geprüft und gelassen,** nicht noch einmal versuchen:
- Der Kern im Testprozess (Schritt 3): höchstens 5 s am Gate für einen Umbau an rund 160 Stellen; gerechnet, nicht gebaut.
- Startlicht: auf freiem Rechner 0,14 CPU-s für 145 Bilder. Firmware: kein messbarer Posten.
- Anmeldebildschirm: Die Szenarien starten schon mit gefülltem Shader-Speicher, der Rest ist echtes Zeichnen.
- `animations` mit weniger Bildern: ginge nur über einen weiteren Schalter für Tests im Produkt.
- Die langen Pausen in `notifications` (dreimal 7 s): Sie prüfen, ob Zeiger und Sperre bei der Zeitrechnung ankommen; ohne sie wäre das Gate 3 s schneller.

## Schritte

1. **Erst suchen, dann bauen** (fertig, oben). Ein Agent, der diesen Plan kritisch liest und nicht nur bestätigt, geht jedes Szenario und jede Wartezeit durch: Was davon wartet nur,
   obwohl wir die Uhr stellen könnten? Was braucht wirklich Kernel, TPM, systemd, logind oder Geräte? Was ist doppelt? Wo ginge es noch viel schneller: ein Start für
   mehrere Szenarien, Wächterfristen und Sperrzeiten, Firmware, Anmeldung? Ergebnis ist eine Liste: bleibt in der VM, zieht um, zusammenlegen, weg. Der Besitzer sieht
   sie, bevor etwas gelöscht wird.
2. **Bilder:** Oberflächen direkt zeichnen und mit gespeicherten vergleichen. Ändert sich ein Pixel, zeigt der Test vorher, nachher und den Unterschied; ein neues Bild gilt
   erst, wenn es angesehen wurde. Galerie aufräumen: alles in 1440p (Bildschirm des Besitzers), eine Handvoll in 4K, weil dort anders skaliert wird, HD fällt weg;
   ein Ordner je Bereich.
3. **Der Kern im Test, erst als Versuch:** Bildschirm, Eingabe und Uhr austauschbar, sonst derselbe Code wie ausgeliefert, kein Nachbau und kein Schalter für Tests im
   fertigen System. Nur `animations` zieht um. Bringt es wenig oder macht es den Kern schlechter, dort aufhören und es dem Besitzer sagen.
4. **Den Rest umziehen,** einen Bereich nach dem anderen, jeder ein eigener Commit. Die Tests in der VM bleiben solange das Netz.
5. **Stoppuhr** (`smoke/usual.rs`): Wird das Ganze länger, sagt sie es nur. Gesperrt wird nur, wenn ein einzelnes Szenario auch allein deutlich langsamer ist.
6. **Regel für Neues** in `CLAUDE.md` und `docs/werkbank.md`: zuerst ohne VM (fertig).

## In der VM bleibt

Start, Secure Boot, Verschlüsselung, Updates, Anmeldung und Sperre mit PAM und logind, Rechte, die Sandbox der Apps und was ein Angreifer versucht, WLAN, Bluetooth,
Ton, der Weg über KMS auf den Bildschirm. Dazu ein Durchgang, ob der Desktop als Ganzes läuft. Fehler, die nur die echte Grafikkarte macht, findet weiter nur der PC.

## Am Ende: taugen die Tests etwas?

Der Besitzer will es bewiesen haben, nicht behauptet:
- **Ein alter Test geht erst,** wenn der neue denselben eingebauten Fehler findet (Gegenprobe, `ci/counter-check.sh`).
- **Ein zweiter Agent, der die neuen Tests nicht geschrieben hat, baut Fehler ein,** auch geschickte: um einen Pixel daneben, eine Ecke nur im Dunkeln falsch, Tastatur
  beim falschen Fenster nur mitten in einer Animation, eine Animation, die nie endet, eine, die den Bildschirm wach hält, eine falsche Reihenfolge zweier Ereignisse,
  nur in 4K sichtbar. Er schreibt vorher auf, welcher Test rot werden muss. Was durchrutscht, ist ein fehlender Test. Gezählt wird ehrlich: gefunden von eingebaut.
- **Kein Zufall:** hundertmal hintereinander grün, auch wenn der Rechner nebenher arbeitet.
- **Vorher und nachher** in Sekunden: Gate ganz und jeder umgezogene Teil.
