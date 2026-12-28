# 0038 – Voller Speicher: komprimiert auslagern, dann eine App beenden

Status: Angenommen · 2026-12-25 (Besitzer: „alles wie vorgeschlagen“; „App ohne Nachfrage beenden, nie den Desktop“)

## Kontext

Bisher hatte Beize keine Auslagerung. Füllt eine App den Speicher, wirft der Kernel zuerst alles weg, was er
von der Platte wieder lesen kann, auch das Programm, das gerade läuft: Der Rechner steht minutenlang, die Maus
bewegt sich nicht. Am Ende beendet der Kernel irgendeinen Prozess; das kann der Compositor sein, und mit ihm geht
die ganze Sitzung. Mit Browser, Spielen und Compilern wird das alltäglich (#34).

| System | Auslagern | Wenn es nicht reicht |
|---|---|---|
| Fedora | zram, so groß wie der Speicher, höchstens 8 GiB | systemd-oomd beendet eine App (80 % Druck, 20 s) |
| SteamOS | zram, dazu eine Datei | Kernel |
| macOS | komprimiert im Speicher, dann Platte | fragt, welche App enden soll |
| Windows | komprimiert im Speicher, dann Platte | Kernel, einzelne App |

## Entscheidung

1. **zram** (`beize-zram.service`, `dev-zram0.swap`): Swap in komprimierten Speicher (zstd), so groß wie der Speicher, höchstens
   8 GiB. Kein Swap auf der Platte: Der bremst, nutzt die SSD ab und brächte Speicherinhalt dorthin. `swappiness` 180,
   weil komprimierter Speicher schneller ist als die Platte; `page-cluster` 0.
2. **systemd-oomd beendet eine App**, nur aus `app.slice` und der Slice der Apps vom Hersteller (`user-<uid>-apps.slice`, ADR 0039, dieselben Werte): wenn alles dort 20 s lang zu 80 % nur auf Speicher
   wartet, oder wenn der Swap zu 90 % voll ist und Apps zu warten beginnen. Ohne Nachfrage: Der Rechner ist in dem Moment
   zu langsam für einen Dialog. Gewählt wird die App, die am meisten auslagert.
3. **Nie der Desktop.** Compositor, Shell, Sperre und Greeter liegen in `session.slice`, das oomd nicht
   ansieht. Greift der Kernel doch selbst ein, nimmt er zuerst Apps (`OOMScoreAdjust` 200 gegen 100),
   und davon nur den einen Prozess (`OOMPolicy=continue`, wie GNOME bei seinen Terminals): eine Seite statt des Browsers, den Compiler statt
   des Terminals. Bei schnell wachsendem Speicher ist er vor oomd da (VM, 28.12.: jedes Mal).
4. **Keine App verschwindet wortlos** (ADR 0040 §4): Was oomd beendet, sagt dessen Signal `Killed` der Shell; endet eine App vom Hersteller, weil
   der Kernel ihr gerade einen Prozess nahm, sagt es ihr Starter `beize-app` (`memory.events` ihrer Gruppe).

## Folgen

- Läuft im Terminal ein Compiler Amok, endet er allein, wenn der Kernel eingreift, und das Terminalfenster mit allem darin, wenn oomd es tut.
- oomd wacht einmal in der Sekunde auf. Seine Prüfung des Swaps mit `ManagedOOMSwap=` täte es siebenmal; dafür steht
  die Regel `beize-full.oomrule`.

## Verworfen

- **zswap** (Kompression vor einem Swap auf der Platte): braucht den Swap auf der Platte.
- **Nur der Kernel:** Er greift erst ein, wenn gar nichts mehr geht, Minuten zu spät.
