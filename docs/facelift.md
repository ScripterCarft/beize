# Phase D: das Facelift

Der Auftrag für den Chat, der Beize gestaltet. Der Besitzer schreibt nur: „Phase D. Lies
CLAUDE.md, docs/STATUS.md und docs/facelift.md.“ Alles Weitere steht hier. Die Datei wird
gelöscht, wenn Phase D abgeschlossen ist.

## Der Auftrag

Du übernimmst Beize wie ein Projekt, das funktioniert, aber nie als Ganzes gestaltet wurde. Deine
Aufgabe: daraus ein Betriebssystem machen, das morgen verkauft werden könnte. Du bist
Design-Direktor (CLAUDE.md) und entscheidest selbst: Werte, Farben, Formen, Abläufe, Kürzel,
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
- Du entscheidest, ob du Sperrbildschirm, Mitteilungen und Ähnliches gleich mitbaust, damit neue
  Knöpfe und Flächen eine echte Wirkung haben und alles nahtlos verbunden ist. Frag dich je Teil:
  Wo sieht es der Nutzer? Wie löst es macOS? Was bringt es Beize?
- Neues, das fehlt (Knöpfe, Kacheln, Anzeigen, Kürzel), ist erlaubt und erwünscht, wenn es den
  Maßstab erfüllt.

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
3. **Gegenprobe, erst nach dem Entwurf:** Lies jetzt die Erinnerung `beize-facelift.md`. Sie
   nennt, was dem Besitzer heute schon besonders gefällt. Hast du davon etwas geändert, begründe
   es dort ausdrücklich. Vorher nicht lesen: Du sollst das Gute selbst erkennen.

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
SwiftUI; kein Wackeln, kein Hüpfen. Gute Quellen: Apple HIG (Bilder @2x), Newsroom-Pressepakete,
Apple Design Resources. „Sift“ heißt Beizes Dateimanager.
