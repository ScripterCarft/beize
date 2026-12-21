# Auftrag: die Anmeldung gestalten

Übergabe an den nächsten Chat (20.12.2026). Der Besitzer schreibt nur: „Anmeldung weiter. Lies CLAUDE.md,
docs/STATUS.md und docs/anmeldung-auftrag.md.“ Die Datei geht, wenn der neue Greeter abgenommen ist.

**Ziel (Besitzer):** Das Anmeldebild sieht man bei jedem Einschalten zuerst. Es soll sich immens schnell und
fortschrittlich anfühlen. Der heutige Greeter funktioniert, aber er findet ihn hässlich.

## Stand (20.12.2026): A ist freigegeben und gebaut, noch nicht auf Hardware gesehen

Entwürfe in `~/scratch/anmeldung`, die Bewegung zum Anklicken in `bewegung/motion.html`. Der Besitzer dazu:
„A ist sehr gut“, sauber wie bei Apple, **Datum und Uhr immer weiß**, falsch = kurz wackeln und leicht rot, und ein
Übergang mit Wirkung. Neues schnell, wiederverwendbar und nur das Nötige; Glas mit Lichtbrechung später.

- **Ansicht:** `os/beize-login-ui/src/look.rs` (Maße oben), Verhalten in `main.rs`. Das Feld kommt mit Klick,
  Leertaste, Eingabe oder dem ersten Zeichen, das schon darin steht; Escape räumt es weg.
- **Bewegung:** `os/beize-compositor/src/animation/cover.rs` (ADR 0032, Tabelle), stehendes Bild `Gpu::standing`.
- **„Bereit“** heißt weiter: gezeichnet. Ein Weg hinein ist der Greeter auch ohne sichtbares Feld, denn jede Taste holt es.

**Offen:** Zahlen vom PC des Besitzers (Pacing-Log beim An- und Abmelden, Kosten des Glases) · Kontrast von Weiß
auf dem hellen Hintergrund · der Greeter kennt das Erscheinungsbild des Kontos nicht, er ist hell (Ablage der
Konten, §1.3) · gesperrt bleibt das Feld bedienbar und zählt nicht herunter · Platz für Mitteilungen, sobald es
welche gibt · Zeichen beim Abmelden, dass der Klick ankam · die Ansicht als Bibliothek, wenn die Sperre kommt.

## Ablauf

1. ~~Entwurf als Bild~~ (fertig): zwei oder drei Richtungen, dieselben Zustände (unten), auf hellem und
   dunklem Hintergrund, 2560×1440. Eine Empfehlung mit Begründung. `beize-design-auditor` prüft sie vorher.
2. ~~Der Besitzer gibt eine frei~~ (A, 20.12.).
3. Bauen, mit Smoke und Gegenprobe (fertig); Abnahme auf dem PC des Besitzers. Danach die Sperre
   (`beize-lock`) mit derselben Ansicht, dann Startbild und Übergänge (ADR 0036, STATUS 1.3 bis 1.5).

## Was er will (17. und 19.12.)

- Mehr Gewicht, eine echte Komposition statt „alles steht überall“.
- Oben die Leiste des Desktops, nur Anzeige: Netz, Tastatur-Kürzel mit Symbol (nur hier), später Akku.
- Uhr und Datum groß, Tage abgekürzt.
- Unten zuerst nur das Profil. Das Passwortfeld kommt mit Klick, Leertaste oder Tippen.
- Ausschalten und Neustarten auffindbar, ohne zu stören. Platz für Mitteilungen.
- An- und Abmelden mit einem Übergang, der Gewicht hat; beim Abmelden ein Zeichen, dass der Klick ankam.

**Vorbilder** (`D:\beize-ref\`, macOS 26, Anregung und keine Vorlage; keine Apple-Icons):
- `Sperrbildschirm.jpg`: in Ruhe. Datum klein über sehr großer Uhr, oben mittig, die Ziffern nehmen die Farbe des
  Hintergrunds an. Unten mittig nur Bild, Name und eine leise Zeile. Oben rechts Tastatur und WLAN.
- `sperrbildschirm-pinjpg.jpg`: mit Passwortfeld, einer schmalen Pille an der Stelle der leisen Zeile. Sonst
  bewegt sich nichts. Das ist der Kern: zwei ruhige Punkte und viel Bild dazwischen.

## Zustände, die jeder Entwurf zeigt

Ruhe · Passwortfeld offen · tippt, mit Feststelltaste · PAM prüft · falsch · gesperrt nach fünf Versuchen (langer
Satz) · zweite Frage von PAM · mehrere Konten · Ausschalten und Neustarten · kein Netz · Desktop kam nicht.

## Fallen

- **Feld erst auf Klick gegen „bereit“:** Der Greeter gilt erst als Weg hinein, wenn `beize-login-ui` gezeichnet
  hat; ohne Passwortfeld übernimmt die Konsole, und der Start gilt als schlecht (ADR 0036 §1.4, Smoke
  `greeter-broken`). Neu festlegen, was „bereit“ heißt, wenn das Feld in Ruhe fehlt. Das erste getippte
  Zeichen muss im Feld landen, nicht nur es öffnen. Die Leertaste öffnet nur; Passwörter mit Leerzeichen am
  Anfang müssen danach gehen.
- **Dieselbe Ansicht für die Sperre:** gleich so bauen, dass `beize-lock` sie nimmt (Bibliothek, §1.5).
- Das Bild des Kontos und sein Hintergrund brauchen die Ablage `/var/lib/beize/accounts` (§1.3, §2), die es
  noch nicht gibt. Der Entwurf muss auch ohne Foto gut aussehen.
- Glas im Greeter: vor dem Entwurf am Code prüfen, ob `beize_glass_v1` dort geht und was es kostet.
- Formensprache: ADR 0033, Bewegung: ADR 0032. Oberfläche englisch. Jede sichtbare Änderung mit Zahlen aus
  dem Pacing-Log.

## Schnell

Gemessen (0.5.145): Kernel bis Anmeldebild 8,8 s, es wartet auf nouveau; Passwort bis Desktop 1,08 s; Abmelden
bis Anmeldebild 0,78 s. Am meisten liegt im Start (STATUS 1.5). Dem Übergang beim Anmelden darf die Gestaltung
keine Wartezeit hinzufügen: Er läuft, während der Desktop ohnehin startet.

## Entschieden für die Sperre

Der Schlüsselbund (Brave, 1Password) geht mit dem Passwort der Anmeldung auf und bleibt gesperrt offen (Besitzer
21.12., ADR 0036 §1.5). Gebaut wird er mit den Apps, die Sperre wartet nicht darauf.
