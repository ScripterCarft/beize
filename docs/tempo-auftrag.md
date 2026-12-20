# Rettungsplan: was noch fehlt

Übergabe an den nächsten Chat (20.12.2026). Der Besitzer schreibt nur: „Rettungsplan weiter. Lies
CLAUDE.md, docs/STATUS.md und docs/tempo-auftrag.md.“ Der Plan ist freigegeben, es wird selbständig
weitergearbeitet. Diese Datei geht, wenn die Abnahme steht; das Ergebnis steht in `docs/werkbank.md`.

**Ziel (Besitzer):** ein Testsystem, auf das man stolz ist: Fremde können darin nichts falsch machen, es
ist selbst so gut wie nie schuld, keine knappen Zeiten, nichts von Hand gezählt, Rot ist verständlich.
Schneller heißt nie: eine Falle mehr. Keine Prüfung fällt ohne Begründung weg.

**Wie gearbeitet wird:** Je Schritt eigener Commit, Gegenprobe, `./bz gate`. Pushes **sammeln** und den
Besitzer fragen, wenn er am Rechner ist: 1Password fragt jedes Mal ihn. Während das Gate misst, läuft
nichts daneben. Nach zwei Umbauten ohne Gewinn den Plan ändern. Keine neuen Funktionen vor der Abnahme.

## Fertig

Stufen 1 bis 4 (verlässlich, `bz` lügt nicht, Einzelversuch billig, Gate schnell), 5 geprüft und verworfen,
6 (CI) am Ziel. Aus 7b: gescheiterte Gastbefehle sind rot, keine Pause ohne Grund, kein Zählen von Hand,
Kontrollzentrum, Menüs und Dock nach Namen, Tippen ohne Verlust, Gegenprobe merkt, wenn neben ihr gebaut
wird, nächtliche Selbstprüfung und Galerie, Anleitung in der Werkbank. Gate: vorher 410 s und rot,
jetzt um 240 bis 255 s.

## Als Nächstes, in dieser Reihenfolge

1. **Dauerlauf statt Zufall.** Am 20.12. war das Gate viermal rot, jedes Mal wegen des Zeitpunkts: ein
   echter Fehler in iwd, ein zu schnell tippender Test, zwei zu strenge Prüfungen (alle behoben). So etwas findet man
   bisher nur nebenbei. Ein Befehl fährt N volle Gates ohne Aufsicht, hört bei Rot nicht auf und legt am
   Ende jede Ursache einmal mit Log und Häufigkeit hin. Über Nacht laufen lassen, alles Gefundene auf
   einmal beheben. Zehn grüne in Folge sind zugleich der erste Teil der Abnahme.
2. **Den ersten Nachtlauf der CI** nach dem Push lesen: Ob `self` und `pictures` auf den Runnern laufen,
   ist nur lokal belegt (dort root, 4 CPUs, Overlay im Container).
3. **Rest von 7b:** Leistenmenüs (`menu bar menus:` hat keine Namen) und Fensterknöpfe nach Namen; Rot sagt
   immer „Beize“ oder „Testsystem“; Fristen an einer Stelle; `sleep` in Gastbefehlen und Schritte vor
   `&&` oder einer Pipe erfasst noch keine Regel; ein Versuch mit fester Zeitgrenze, ob die VM die echte
   Grafikkarte nutzen kann (`/dev/dri/renderD128` in WSL), sonst bleibt der Prozessor, begründet.
   Das Gate soll unter 250 s bleiben.
4. **Offener Fehler:** Die Lautstärke-Anzeige bleibt selten aus (STATUS, „Offen“). Beim nächsten Rot
   zuerst die Zeilen `sound routes:` lesen.
5. **Upstream-Patches** (`docs/upstream.md`). Befunde eines Review-Agenten, jeder erst am Quelltext prüfen:
   - BlueZ 0005 (sdpd): fertig, nur Wortlaut.
   - Kernel 0006: die andere Reihenfolge (Abbruch fertig, dann Connection Complete, `conn` schon weg) lässt
     die Verbindung weiter stehen; nur trennen bei `conn->abort_reason` und gültigem Handle; dieselbe Regel
     für LE und SCO bauen oder begründen; `Fixes: 16e3b6429159`; neu aus bluetooth-next; Tests in mgmt-tester.
   - BlueZ 0004 (Emulator): `match_acl_remote()` trifft auch LE-Verbindungen; `bool bredr` in
     `struct btdev_conn`; Beschreibung und Spec-Stelle (Vol 1 Part F 2.11) berichtigen; Tests.
   - iwd 0004: braucht noch den Review-Agenten. In allen Patches der volle Name des Besitzers.
6. **21 Issues** einzeln: beheben, begründet schließen oder einer Stufe zuordnen. Anfangen mit #10, #39, #41
   (Eigenheiten der VM), #4, #5, #22; #12, #13, #20, #21 gehören zu Upstream; die übrigen stehen in STATUS.

## Abnahme

Zehn volle Gates nacheinander ohne unerklärtes Rot. Dann misst **ein frischer Agent** nach und baut Fehler
ein, auch die aus der Tabelle unten, **und sucht nach Fallen** (Besitzer): altes Abbild, falscher Stand im
Bericht, verlorene Logs, Reste nach einem Abbruch, Dateien, die sich VMs teilen, Tests, die grün sind,
ohne etwas geprüft zu haben. Noch ohne Gegenprobe: der genannte Stand im roten Bericht und der Hinweis von
`bz debug --machine smoke-…`. Was durchrutscht, wird behoben und neu geprüft. Danach: diese Datei und
`~/scratch/tempo` löschen; `~/hw-logs` und `~/upstream` nur nach Rückfrage. Zuletzt beginnt der Besitzer den
Chat „Überblick“ (STATUS, Punkt 0).

## Was am 19.12. aufgehalten hat (für die Abnahme)

| Was | Folge | Ursache |
| --- | --- | --- |
| Jede kleine Frage braucht einen ganzen VM-Lauf | 2,5 bis 5 min je Versuch | `--only` baut das Abbild, installiert neu (28 s) und fährt das Szenario von vorn |
| `hanging-restart` mehrmals rot | fünf Läufe für eine Ursache | Der Wächter löste aus, aber QEMU konnte sich nicht beenden (es wartete selbst auf die angehaltene Platte). Gezeigt hat es erst `-trace enable=tco_*`; das hätte der erste Schritt sein müssen |
| Mitschnitt nach `~/scratch` | zwei Läufe verloren | Der Smoke läuft abgeschottet und sieht nur den Projektordner; die Meldung war nur „did not finish booting within 120s“ |
| `test-medium.erofs` fehlte | Desktop-Szenario rot nach 0 s | Wettlauf im Testwerkzeug: Jedes Szenario baute dieselbe Datei neu. Behoben (`vm/machine.rs`, einmal je Lauf); kann frühere unerklärte rote Läufe erklären, unbelegt |
| Gegenprobe lief mit altem Compositor | vier Läufe mit falschem Stand | `bz` erkennt Änderungen am Inhalt, cargo am Datum. Zurücklegen mit `cp -a` behält das alte Datum: cargo baut nicht neu, und `bz` legt das alte Programm unter dem Stempel des neuen Quelltexts ab; ein späteres `touch` hilft dann nicht mehr. Ohne `-a` zurücklegen; sonst die Stempel `beize-*`, `step-usr-*`, `step-initrd` und `step-image-*` in `build/work/stamps/` löschen (auch `/usr` vergleicht nur den Quelltext, nicht das gebaute Programm). Besser: `bz` so ändern, dass das nicht geschehen kann |
| Ein Lauf zeigt nur den ersten Fehler | Gegenprobe für verlorene Tasten musste eigens wiederholt werden | Ein Szenario endet beim ersten roten Punkt |
| Koppel-Test an falscher Stelle rot | ein Lauf | Koppelt das Gerät selbst, bleibt das Kontrollzentrum offen; der Test nahm „zu“ an |
| Gegenproben sperren den Arbeitsbaum | alles nacheinander | Sie ändern den echten Baum; Gate und Bau müssen warten |
| Windows und WSL gemischt | Lesefehler, verlorene Starts | Node nur unter Windows; `\\wsl.localhost` lief einmal in ein Zeitlimit, danach fehlte ein Skript |
| Ein Wettlauf von Millisekunden, geprüft mit ganzen Szenarien | etwa 20 min für vier Versuche (dreimal `sound`, ein Gate) | Das Koppeln ist ein kleiner Teil von `sound`, davor und danach läuft jedes Mal alles andere. Richtig wäre: eine VM, nur dieser Teil, fünfzigmal hintereinander; besser noch ein Unit-Test, der die Signale in jeder Reihenfolge einspielt |
| Warten im Vordergrund | Chat stand still | Claude wartete auf Läufe, statt Unabhängiges zu tun |

**Testlücken aus der Prüfung von 2b (19.12.):** `hanging-restart` ruft `beize-hang-ends` von Hand
auf und verkürzt die Wächterfrist auf 20 s; ungeprüft sind der Aufruf durch `systemd-shutdown` und
ein guter Neustart mit laufendem Wächter. `lost_key` erzwingt die Wettläufe nicht: Antwort auf
`RemoveDevice` vor dem Entfernen des Geräts, `AlreadyExists`, bluetoothd endet mitten im Koppeln, und `Pair` ohne Antwort (19.12. einmal
im Gate: die Zeile blieb bei „Pairing…“; seitdem endet das Koppeln am Signal „Paired“, der Fall trat
seither nicht wieder ein). In BlueZ vergisst `device_bonding_complete` (`device.c:7571`) die
Anfrage, wenn das Gerät schon gekoppelt ist: nach einem Beleg ein Fall für Upstream.
