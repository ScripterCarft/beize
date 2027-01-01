# Beize

Ein eigenes Betriebssystem auf dem Linux-Kernel: **so konsequent wie macOS, so frei wie Windows,
technisch so offen wie Linux.** Kernel und Basis kommen aus Upstream und werden selbst gebaut;
Compositor, Shell und Dienste sind eigener Rust-Code.

## Wofür

Ein Rechner, auf den man sich verlässt: Er tut immer dasselbe, sofort, und sagt es, wenn etwas
nicht geht. Der Besitzer will ihn täglich benutzen, danach andere. Daran misst sich jede Arbeit:

- **Ganz oder gar nicht.** Fertig ist etwas, wenn auch Fehlschlag, Zurücknehmen und Neustart
  stimmen. Was fehlt, steht in STATUS, nicht hinter einem Knopf, der nichts tut.
- **Sofort und klein.** Eingaben wirken im nächsten Bild, Dienste sind da, bevor man sie braucht,
  im Leerlauf arbeitet nichts. Um einzelne MiB geht es erst, wenn das System steht.
- **Keine App erreicht viel,** auch keine feindliche. Gefragt wird, was wichtig ist, und sonst nie.

## Wie wir arbeiten

- **Selbst entscheiden und weiterarbeiten,** mit Vorbild (macOS, Windows, GNOME …) und Begründung, auch
  bei der Gestaltung. Fragen nur, wenn es wirklich der Besitzer entscheiden muss.
- **Erst die Ursache belegen,** dann an der Wurzel beheben. Keine Pflaster, keine festen Wartezeiten.
- **Der einfachste Weg zum guten Ergebnis.** Neue Architektur braucht vorher ein ADR.
- **Ein unabhängiger Agent prüft,** wenn ein Teil fertig ist (`.claude/agents/`), bei Rechten und fremdem Code immer.
- **Deutsch**, verständlich, ehrlich über Schwächen. Code und Commits englisch.
- **Doku:** ersetzen, nicht anhängen; jede Sache an einer Stelle; vor dem Aufhören `docs/STATUS.md` aktuell.

## Jede Änderung

1. `./bz check`. Eine neue Prüfung zählt erst mit **Gegenprobe**: ohne den Fix aus dem richtigen Grund rot. Sie läuft **ohne VM**, wenn Beize
   selbst entscheidet, rechnet oder zeichnet; in die VM kommt nur, was ein echtes System braucht (`docs/werkbank.md`).
   Ein Test baut nichts, was es schon gibt, und wartet auf ein Zeichen statt auf die Uhr; das Gate misst Zeit **und Rechenzeit** und hält den Push an.
2. Commit mit Begründung (`Fixes #N`).
3. **`./bz gate`** vor jedem Push auf `main`, außer bei Doku. Nicht pushen, solange dort ein Lauf der CI eines Pushes
   läuft; danach die CI ansehen, zu Beginn der Arbeit den Nachtlauf.

**Rot heißt: erst die Ursache lesen.** Nichts ist „bekannt“ oder „einmal rot“.

## Grenzen

- Commits und Pushes auf `main` sind freigegeben. **Nur Beize anfassen:** andere Projekte auf dem Rechner und Docker sind tabu.
- **Nie signieren oder veröffentlichen:** kein `op`, `bz secureboot`, `sign`, `release`, `install`.
- **Upstream sendet ein Mensch;** Claude bereitet vor, und jeder Patch geht erst durch einen Review-Agenten (`docs/upstream.md`).
- **Ein Messbau kommt über GitHub auf den PC, nicht vom Stick** (`docs/hardware.md`).

## Wo was steht

Zuerst `docs/STATUS.md`: was gilt, was offen ist, was als Nächstes kommt. Den Rest erst, wenn man ihn braucht:

| Bei | lesen |
| --- | --- |
| größeren Entscheidungen | `docs/VISION.md`, `docs/adr/` |
| Rezepten, Code, Aufbau des Repos | `docs/regeln.md` |
| Befehlen, Tests, WSL, CI, seltsamen Fehlern | `docs/werkbank.md` |
| Patches und Berichten an Upstream | `docs/upstream.md` |
| echter Hardware, Messbau | `docs/hardware.md` |
| Gestaltung | `docs/adr/0033-formensprache.md`, `docs/facelift.md` |

Kommt man damit nicht zurecht: `docs/alt/` hat die früheren, längeren Fassungen. Sie gelten nicht mehr.
