# Auftrag: die Anmeldung gestalten

Übergabe an den nächsten Chat (20.12.2026). Der Besitzer schreibt nur: „Anmeldung weiter. Lies CLAUDE.md,
docs/STATUS.md und docs/anmeldung-auftrag.md.“ Die Datei geht, wenn der neue Greeter abgenommen ist.

**Ziel (Besitzer):** Das Anmeldebild sieht man bei jedem Einschalten zuerst. Es soll sich immens schnell und
fortschrittlich anfühlen. Der heutige Greeter funktioniert, aber er findet ihn hässlich.

## Stand (20.12. abends): Entwurf liegt vor, wartet auf die Freigabe

Bilder, Übersichten (`*-SHEET-*`) und Quelle in `~/scratch/anmeldung` (`design.html` hat alle Maße, `wall.mjs`
rechnet den Hintergrund aus `backdrop.frag` nach). Drei Richtungen, je 17 Zustände, hell und dunkel;
`beize-design-auditor` hat sie geprüft, seine Funde sind eingearbeitet. **Empfohlen: A.** Gebaut ist nichts.

- **A, zwei ruhige Punkte:** Datum und Uhr oben (Uhr 12,8 % der Höhe), unten Bild 80, Name, leise Zeile; das Feld
  (Kapsel 240 × 36, dichtes Glas, ohne Fokusring) kommt genau an die Stelle der leisen Zeile. Ein Ausschalter unten
  rechts mit Menü; in der Sperre muss er nachfragen. B: alles an der linken Kante. C: Uhr mittig, Anmeldung als Karte.
- **Tinte nach dem Hintergrund:** Weiß hält auf dem hellen Bild stellenweise nur 1,2 : 1. Die Leiste des Desktops
  bleibt dort weiß: beim Anmelden aus- und neu einblenden, nie umfärben. Für fremde Bilder je Block messen.
- **Angemeldet:** Leiste, Konto und Feld gehen sofort, die Uhr bleibt stehen, bis der Desktop da ist (Vorschlag).
- **Gesperrt:** Feld gedimmt, eigener kurzer Satz statt dem von PAM, danach von selbst frei.
- **Glas:** nach dem Code geht `beize_glass_v1` im Greeter (`trust.rs`, `glass.rs`); Kosten noch nicht gemessen.
- **Vor dem Bau in ADR 0033:** Anzeigegrößen für Uhr und Datum, „frei auf dem Bild = Kapsel“.

## Ablauf

1. **Entwurf als Bild, kein Code:** zwei oder drei Richtungen, dieselben Zustände (unten), auf hellem und
   dunklem Hintergrund, 2560×1440. Eine Empfehlung mit Begründung. `beize-design-auditor` prüft sie vorher.
2. **Der Besitzer gibt eine frei.** Vorher wird nichts gebaut.
3. Bauen, mit Smoke und Gegenprobe. Danach die Sperre (`beize-lock`) mit derselben Ansicht, dann Startbild und
   Übergänge (ADR 0036, STATUS 1.3 bis 1.5).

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

## Was heute da ist

`os/beize-login-ui/src/main.rs` (`draw`, Maße als Konstanten oben):
- Datum 22 und Uhr 96 in flachem Weiß, oben mittig.
- Unten in einer Säule: Kreis mit Anfangsbuchstabe, Name, Passwortfeld (immer da), Hinweis, direkt darunter
  Restart und Shut Down als zwei Kreise. Fünf Dinge auf engem Raum: daher wirkt es voll.
- Keine Leiste, kein Netz, keine Tastaturbelegung, kein Überfahren der Knöpfe, kein Übergang (`done` leert das Bild).
- Den Hintergrund zeichnet der Compositor dahinter.
- In der Galerie (`gallery.rs`) kommt der Greeter nicht vor: mit dem Bau ergänzen.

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

## Nicht vorher nötig

Architektur 5 (das Passwort erreicht kein PAM-Sitzungsmodul, also keinen Schlüsselbund für Brave und 1Password)
muss vor dem Bau der Sperre mit dem Besitzer geklärt sein, nicht vor dem Entwurf.
