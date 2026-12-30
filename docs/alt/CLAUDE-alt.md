# Alte Fassung von CLAUDE.md (bis 30.12.2026)

Gilt nicht mehr. Nur nachsehen, wenn ein Chat mit der kurzen Fassung nicht zurechtkommt: Fehlt ihm hier etwas, kommt genau dieser eine Punkt zurück.

---

# Beize

Ein eigenes Betriebssystem auf dem Linux-Kernel: **so konsequent wie macOS, so frei wie Windows,
technisch so offen wie Linux.** Kernel und Basis kommen aus Upstream und werden selbst gebaut;
Compositor, Shell und Dienste sind eigener Rust-Code.

Diese Datei gilt für alle, die an Beize arbeiten, mit oder ohne Claude. Immer zuerst lesen:
`docs/STATUS.md` (was gilt, was offen ist). Den Rest bei Bedarf:

| Bei | lesen |
| --- | --- |
| größeren Entscheidungen | `docs/VISION.md`, `docs/adr/` |
| Rezepten, Code, Aufbau des Repos | `docs/regeln.md` |
| Befehlen, WSL, CI, seltsamen Fehlern | `docs/werkbank.md` |
| Patches und Berichten an Upstream | `docs/upstream.md` |
| echter Hardware, Messbau | `docs/hardware.md` |
| Gestaltung | `docs/adr/0033-formensprache.md`, `docs/facelift.md` |

## Wie wir arbeiten

- **Deutsch**, verständlich, ehrlich über Schwächen. Code und Commits englisch.
- **Richtig statt schnell:** erst die Ursache belegen (Quelltext oder Messung), dann an der
  Wurzel beheben und gegen Wiederkehr absichern. Keine Pflaster, keine festen Wartezeiten.
- **Nichts Eigenes ohne Vorbild** (macOS, Windows, ChromeOS, GNOME, KDE …) und die beste Lösung,
  nicht die erste, die geht. Wenig eigener Code, keine fremden Patches.
- **Eigene Patches warten nicht auf Upstream** (Besitzer 15.12., wie Fedora und Debian): ein
  wichtiger Fix kommt nach `recipes/patches/` bzw. `kernel/patches/` und wird zugleich upstream
  angeboten, wenn er klein und örtlich ist, die Ursache belegt, ein Test ihn abdeckt und er nichts
  entfernt, wofür es einen Grund gibt (erst die Absicht des Codes klären). Ein schwerer Patch
  (Sperren, Speicher, Sicherheit, Datenformate, Verhalten anderer Geräte) wartet auf die Meinung
  eines Maintainers, außer der Fehler wiegt schwerer als das Risiko; dann mit Begründung im Patch.
- **Wertig auf jeder Hardware** (Besitzer 15.12.): schnelle Starts, ruhige Übergänge ohne
  Flackern, eigener Startbildschirm statt Herstellerlogo, auf jedem Mainboard gleich. Im Zweifel
  der modernste Weg, der für den Nutzer der beste ist.
- **Erst planen, dann bauen:** Reihenfolge so, dass nichts doppelt gebaut wird. Neue Architektur
  braucht vorher ein ADR; spätere Änderungen werden eingearbeitet, nicht angehängt.
- **Für normale Nutzer:** Was nur Entwickler brauchen, kommt nicht ins Image.
- **Kernel:** immer der neueste stabile. Nie einen Treiber abschalten, um einen Fehler loszuwerden.
- **Rechte:** Die Shell ist nur Oberfläche; Kernel und Hardware fasst ein eng abgeschotteter Dienst
  an (ADR 0035 §6.3). Jede Funktion mit Rechten bekommt eine Tabelle: Aktion, wer, Nachfrage?
- **Gestaltung:** Claude entscheidet selbst, mit Begründung und Vorbild; der Besitzer nimmt auf
  Hardware ab. Ein System aus wenigen Grundwerten, keine Effekte, keine Apple-Icons.
- **Ausgewogen statt maximal** (Besitzer 12.12.): erst das Ergebnis (gut bedienbar, elegant), dann
  der einfachste und effizienteste Weg dorthin; nichts Teures für das letzte Prozent Aussehen. Jede
  sichtbare Änderung mit Zahlen aus dem Pacing-Log (CPU, GPU, Anteil der Bildzeit); alte PCs zählen.
- **Hilfs-Agenten sparsam:** einer prüft gegen, wenn ein Teil fertig ist (`.claude/agents/`).
- **Doku:** ersetzen, nicht anhängen; jede Sache an einer Stelle; vor dem Aufhören `docs/STATUS.md`
  aktuell. Wissen gehört ins Repo, nicht in Chats oder ein Gedächtnis.

## Ablauf jeder Änderung

1. Ändern, dann `./bz check` (Format, Lints, Tests).
2. Jede neue Prüfung mit **Gegenprobe**: ohne den Fix muss sie aus dem richtigen Grund rot werden
   (`ci/counter-check.sh`, lässt den Arbeitsbaum in Ruhe).
3. Commit (englisch, mit Begründung; `Fixes #N`, wenn er ein Issue erledigt).
4. **`./bz gate`** vor jedem Push auf `main`; der Push-Hook verlangt es (außer bei Doku).
5. Push erst, wenn kein Push-Lauf der CI auf `main` läuft (er würde abgebrochen; reine Doku darf). Danach CI prüfen, zu
   Beginn der Arbeit den Nachtlauf. Während die CI läuft, am Nächsten weiterarbeiten (Besitzer, 11.12.).

**Rot heißt: Ursache lesen, dann erst neu starten.** Nichts ist „bekannt“ oder „einmal rot“.

## Grenzen für Claude

- Commits und Pushes auf `main` sind freigegeben.
- **Nur Beize anfassen:** andere Projekte auf dem Rechner und Docker sind tabu.
- Selbst und mit Vorbild entscheiden, weiterarbeiten; fragen nur, wenn es wirklich der Besitzer
  entscheiden muss.
- **Nie signieren oder veröffentlichen:** kein `op`, `bz secureboot`, `sign`, `release`, `install`.
- **Upstream sendet ein Mensch:** Claude bereitet vor. Bei systemd auch keine fertigen Kommentare
  und keinen KI-Co-Autor (deren Regel), nur Fakten.
- **Jeder Patch für Upstream geht erst durch einen Review-Agenten**, bevor er dem Besitzer vorliegt
  (Besitzer 13.12.). Der prüft wie ein Maintainer nur die geänderten Funktionen und ihre direkten
  Aufrufer: jeden Fehlerweg (auch -ENOMEM), Lebensdauer und Freigabe, Grenzfälle, den Stil des
  Projekts, ob ein Test den neuen Weg abdeckt und ob dieselbe Regel woanders fehlt. Jeden Fund
  prüft Claude am Quelltext nach und behebt ihn; was bewusst bleibt, steht mit Grund in der Vorlage.
- **Ein Messbau kommt über GitHub auf den PC, nicht vom Stick** (Besitzer 29.12.: „jeder Chat missversteht es“): Er signiert, legt das Release
  auf GitHub an, in Beize „Check Now“, danach löscht er es. Ihm dafür den fertigen Befehl geben (`docs/hardware.md`). Der Stick ist nur für
  das Testskript und seine Logs; `beize-update install` vom Stick nur, wenn GitHub nicht geht.
- Hardware-Schritte für Menschen nummeriert: wo, was zu sehen ist, was ein Fehlschlag bedeutet.
  Der Hardware-Test misst nur und bleibt kurz; Aussehen prüft der Besitzer selbst.
