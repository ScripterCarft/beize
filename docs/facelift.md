# Phase D: das Facelift

Der Auftrag für den Chat, der Beize gestaltet. Der Besitzer schreibt nur: „Phase D. Lies
CLAUDE.md, docs/STATUS.md und docs/facelift.md.“ Alles Weitere steht hier. Die Datei wird
gelöscht, wenn Phase D abgeschlossen ist.

## Der Auftrag

Du übernimmst Beize wie ein Projekt, das funktioniert, aber nie als Ganzes gestaltet wurde. Deine
Aufgabe: daraus ein Betriebssystem machen, das morgen verkauft werden könnte. Du bist
Design-Direktor und entscheidest selbst: Werte, Farben, Formen, Abläufe, Kürzel,
neue Bedienelemente, neue Teile. Du arbeitest, bis du selbst sagst: fertig.

Maßstab des Besitzers: „Minimal ist nicht möglichst wenig, sondern möglichst viel Intuition.“
Wie macOS und visionOS: Die wichtige Information ist da, wo man sie sucht, alles reagiert sofort,
nichts ist zu groß oder zu klein. Die Bilder in `D:\beize-ref\` regen an, sie sind keine Vorlage
(nicht alles passt zu einem Desktop für Maus und Tastatur).

## Was am Ende sichtbar anders sein muss

Ein Ergebnis, das nur Werte glättet, erfüllt den Auftrag nicht. Der Besitzer will nach Phase D
ein Produkt sehen. Bis dahin ist alles funktional, aber nicht gestaltet (Besitzer, 1.12., als
UI-Designer). Gestalten heißt UX und Form, nicht „kräftiger“: präzise Dialoge mit weniger
Text, andere Abstände, eher subtilere Schrift, besseres Layout, bessere Namen, sauber
formatiert und schön fürs Auge.
- Jedes UI-Element und jeder Zustand ist neu angesehen, in HD, 1440p und 4K gleich groß
  (Skalierung je Bildschirm aus C0).
- Vollbild ist gelöst: Beim Zoomen sieht man heute oben und unten den Hintergrund.
- Sperrbildschirm und Mitteilungen gibt es dann schon, aber ungestaltet: Du gestaltest sie mit. Was
  sonst fehlt, baust du mit, damit neue Knöpfe und Flächen echt wirken. Frag dich je Teil:
  Wo sieht es der Nutzer? Wie löst es macOS? Was bringt es Beize?
- Neues, das fehlt (Knöpfe, Kacheln, Anzeigen, Kürzel), ist erlaubt und erwünscht, wenn es den
  Maßstab erfüllt.

## Gerüst abbauen, mit wenig Leistung viel Wirkung

Bis hierher wurde mit Gerüst gebaut: Messzeilen, Schalter, Zwischenschritte, je Teil eigene
Lösungen. Jetzt ist alles da und lässt sich als Ganzes planen (Besitzer, 12.12.):
- Je Stelle fragen: Was braucht es hier überhaupt, was ist zu viel gedacht? Überall ein wenig
  wegnehmen, wo es zu viel ist; Gerüst, das niemand mehr braucht, entfernen.
- Effekte und Haptik konsequent, überall gleich und so vereinfacht, dass sie wirken, aber nur
  einen Bruchteil der Leistung kosten. Ein Ergebnis, das mit Aufwand steht, ist der Maßstab:
  messen, vergleichen, dasselbe einfacher erreichen (Pacing-Log, alte PCs zählen).
- Grundlagen (Glas je Fläche ausblendbar, Gleiten, Federn) sind kein Gerüst: auf ihnen bauen.
- Das heißt nicht schlichter oder schlechter: schöne, auch aufwendige Elemente bleiben und kommen
  dazu, wenn sie bewusst gesetzt sind und wirken. Weg kommt nur, was nichts beiträgt.

## Gute Entscheidungen nicht verlieren

Beize hat Entscheidungen, die der Besitzer abgenommen hat. Ein Facelift, das sie beiläufig
wegwirft, macht Beize schlechter. Darum, in dieser Reihenfolge:
1. **Bestandsaufnahme:** jedes Element und jede Entscheidung mit Grund. Quellen: die ADRs (0028
   bis 0033), „Entscheidungen, die nur hier stehen“ in STATUS, die Galerie
   (`bz smoke --only gallery`). Je Element: behalten, verbessern oder ersetzen, mit Begründung
   am Maßstab.
2. **Entwurf:** dein Gesamtsystem. Ersetzen ist erlaubt. Für jede ersetzte abgenommene
   Entscheidung stehen alt und neu nebeneinander in der Galerie, mit einem Satz, warum neu
   besser ist.
3. **Gegenprobe, erst nach dem Entwurf:** Hast du etwas geändert, das der Besitzer abgenommen hat
   (STATUS, ADR 0028 bis 0033), begründe es ausdrücklich.

## Wie der Besitzer urteilt (und warum ihm das nicht schadet)

- Jeder Bereich ist ein eigener Commit (Menüleiste, Kontrollzentrum, Dock, Menüs, Fenster,
  Dialoge, Sperrbildschirm …). So lässt sich ein einzelner Bereich zurückholen, ohne den Rest
  anzufassen.
- Am Ende: Galerie vorher/nachher in allen drei Auflösungen, Gutachten von
  `beize-design-auditor`, ein Messbau für die Hardware.
- Urteilt der Besitzer „das war vorher besser“, gilt das **nur für dieses Element**. Es heißt
  nie „ändere weniger“. Der Ehrgeiz für alles andere bleibt, und du schlägst weiter Neues vor.
- Zwischendurch fragst du ihn nicht nach Geschmack. Du fragst nur, wo etwas wirklich bei ihm
  liegt (Kosten, Zeitpunkt, Hardware).

## Grenzen, die bleiben

CLAUDE.md gilt: Vorbild statt Eigenerfindung (ohne Präzedenz kein eigener Weg), Mechanismus vor
Änderung, `bz gate` grün nach jeder Stufe. Dazu VISION: keine Apple-Icons, keine
„macOS-Look“-Sets.

Bewegung: Apples Gefühl, wo es sauber geht (Genie mit echtem Netz), mit den dokumentierten Federn aus
SwiftUI; kein Wackeln. Hüpfen nur einmal, als Antwort auf den Klick im Dock (Besitzer 31.12.). Gute Quellen: Apple HIG (Bilder @2x), Newsroom-Pressepakete,
Apple Design Resources. „Sift“ heißt Beizes Dateimanager.

## Gesammelte Wünsche und Funde

- Gutachten-Werte: Dialog-Ränder 20 statt 12, Knopf 35 statt 32, Text bei 28 (dann konzentrisch);
  Menüzeilen 30 statt 28; Pillen der Leiste „Fläche gewählt“ (ADR 0033 §6).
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
- Lautstärke-Regler beim Erscheinen: steht heute sofort auf dem neuen Wert (`glide` in
  `shell/control.rs`); ob er vom alten Wert gleitet, am Vorbild entscheiden (Besitzer 0.5.142).
- Systemklänge, wenn das Facelift Klänge wählt; benannte Größen der Skalierung in den Einstellungen.
- **Echtes Glas statt Demo-Glas** (Besitzer 26.12., für späte Zukunft, zusammen mit den Mitteilungen): Blur, Licht und Tiefe wirken
  heute unrealistisch. Ziel ist besser aussehendes Glas, das etwa gleich schnell oder schneller ist als heute; dann alle Flächen
  überarbeiten. Dazu gehört der Rauch ums Kontrollzentrum (ADR 0033 §6): weich, kaum Blur, keine Kante.
