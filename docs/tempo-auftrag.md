# Rettungsplan: das Fundament, auf dem Beize gebaut und geprüft wird

Für einen eigenen Chat (Besitzer 19.12.2026). Beize ist ein eigenes OS und wird gebaut wie eines:
Eine Änderung ist schnell gemacht, schnell und sicher geprüft, und ein Fehler zeigt seine Ursache
sofort. Heute braucht jede Änderung zu viele und zu lange Prüfungen, und das Werkzeug macht eigene
Fehler. **Das kommt zuerst; alles Weitere (Anmeldung, Sperre, Updates, Design) baut darauf.**

**Ziel:** Bauen, Prüfen, CI und der Weg zum Release sind so gut, dass man damit veröffentlichen
könnte, und sie wachsen mit: doppelt so viele Tests bedeuten nicht doppelt so lange Wartezeit. Gilt
für Menschen, die testen, und für KI. Danach ist auch das Alte geschlossen: Fehler,
Dokumente, offene Punkte. Nicht Teil des Auftrags: neue Funktionen (Anmeldung und Sperre fertig
bauen, dann Updates, folgen auf diesem Fundament) und ein Release veröffentlichen (das macht der
Besitzer).

**Kein Zeitdruck (Besitzer 19.12.):** Das wird einmal gemacht, dafür gründlich. Schnell werden soll
das Werkzeug, nicht die Arbeit daran.

## Ablauf

1. **Verstehen, nur lesen und messen.** `CLAUDE.md`, `docs/STATUS.md`, `docs/werkbank.md`,
   `docs/durchsicht-2026-12.md`, ADR 0020 bis 0022 und 0025, `tools/bz`, `ci/`, die Workflows.
   Messen, wo die Zeit bleibt (Bau, Abbild, Installation, Szenarien, CI). Nachsehen, wie es die
   Großen lösen: Chromium und ChromeOS, Fedora (openQA), NixOS, Android.
2. **Plan im Planmodus**, den der Besitzer freigibt: so viele Stufen wie nötig, jede für sich fertig und
   nützlich, mit Ziel in Zahlen, Risiko und Rückweg. Dazu, was bleibt, was ersetzt und was gelöscht
   wird. Nicht um Kaputtes herumbauen: Trägt ein Teil nicht, wird er ersetzt. Was gut ist, bleibt;
   kein Neubau um des Neubaus willen.
3. **Gründlich umsetzen**, Stufe für Stufe, selbständig; der Besitzer soll möglichst nichts tun müssen.
   Nach jeder Stufe: gemessen, gepusht, CI grün, zwei Sätze an den Besitzer.
4. **Offenes schließen**, sobald das Fundament steht: jeden offenen Punkt in `docs/STATUS.md`, in
   `docs/durchsicht-2026-12.md`, in den ADRs und in den Issues einzeln durchgehen. Jeder wird
   behoben (mit Gegenprobe), mit Begründung verworfen oder gehört zu einer benannten späteren Stufe.
   Dokumente gegen den Code prüfen, Veraltetes löschen. Was nur der Besitzer kann (am PC messen,
   Upstream senden, Entscheidungen), steht am Ende in **einer** kurzen Liste.
5. **Abnahme** durch einen frischen Agenten, der die Zahlen nachmisst und bekannte Fehler absichtlich
   einbaut: Findet das neue System sie alle?

**Reihenfolge, wenn nichts dagegen spricht:** erst richtig (`bz` prüft nie ein altes Programm, keine
Wettläufe, Fehler zeigen ihre Ursache), dann schnell, dann skalierbar, dann das Offene schließen.

**Grenzen:** nichts Schweres. Kein Dienst und keine neue Abhängigkeit ohne klaren, gemessenen Gewinn;
lieber löschen als dazubauen. Nach zwei Umbauten ohne Gewinn den Plan ändern statt weitermachen.
Agenten und Planmodus sind erlaubt. Wenn fertig: Ergebnis nach `docs/werkbank.md`, diese Datei löschen.

**Freie Hand (Besitzer 19.12.):** Was aufhält oder nicht zusammenpasst, darf der Chat ändern,
ersetzen oder ergänzen: Werkzeug, Tests, CI, Abläufe und Doku, auch entgegen den Vorschlägen unten.
Er entscheidet selbst und begründet es im Commit. Bedingung: Nichts wird schlechter, weder
Sicherheit noch Stabilität noch das, was die Prüfungen finden. Die Regeln in `CLAUDE.md` zu
Signieren, Veröffentlichen, Upstream und fremden Projekten bleiben.

**Fehlerquellen beseitigen, nicht nur aufschreiben:** Jeder Fehler aus der Tabelle unten soll danach
nicht mehr möglich sein, weil das Werkzeug ihn verhindert, nicht weil jemand daran denkt. Was
man sich heute merken muss, macht `bz` selbst. Zuerst:

- Eine Gegenprobe ist ein Befehl: Korrektur in einer Kopie herausnehmen, Szenario fahren, erwartete
  Fehlermeldung vergleichen. Der Arbeitsbaum bleibt unberührt.
- Ein altes Programm kann nie unter dem Stempel eines neuen Quelltexts liegen.
- Startet eine VM nicht, steht QEMUs eigene Meldung sofort da; Mitschnitte gehen über einen Schalter.
- Szenarien teilen nichts, was eines von ihnen ändert.
- Am Ende eines Laufs steht kurz da: was rot ist, warum, welcher Stand, welches Log.

## Was am 19.12. aufgehalten hat

Punkt 2b war im Code weitgehend fertig; das Belegen dauerte danach über eine Stunde.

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

## Zahlen (19.12., Rechner des Besitzers)

- Gate 362 s, davon Smoke 352 s; 5 VMs nebeneinander, 23 Szenarien.
- Die längsten: `desktop` 263 s, `greeter-start` 226 s, `sound` 220 s, `animations` 125 s.
  Untere Grenze heute: Installation 28 s + `desktop` 263 s = **291 s**. Die
  längsten zuerst zu starten brachte nichts (352 s vorher und nachher); warum, ist nicht untersucht.
- CI je Push 8 min 46 s (19.12., Kernel dabei neu gebaut; der Push davor 10 min 54 s): der Bau läuft
  jetzt neben `check`. Der Kernel-Cache (vorher 47 s je Push) wirkt ab dem Push danach.
- Nicht gemessen: wie lange der Bau des Abbilds nach einer kleinen Änderung braucht, und wie viel
  eines langen Szenarios reines Warten ist. **Damit anfangen.**

## Vorschläge, größter Nutzen zuerst

1. **Nur prüfen, was betroffen ist.** Heute fährt das Gate für jede Änderung alles. Aus den
   geänderten Pfaden die Szenarien ableiten (Vorbild: Chromiums Commit Queue); ist die Zuordnung
   unklar, alles. Der volle Satz läuft jede Nacht in der CI und vor jedem Release. Erst belegen:
   an den letzten roten Läufen zeigen, dass die Auswahl jeden dieser Fehler vor dem Push gefunden
   hätte. Gelingt das nicht, bleibt das volle Gate, oder der Besitzer entscheidet.
2. **Lange Szenarien teilen.** `desktop`, `greeter-start` und `sound` in unabhängige Teile, die alle
   von der fertigen Installation starten. Zuerst nachsehen, welche Wartezeiten echte Fristen sind
   (Sperre nach fünf Passwörtern, polkit 26 s) und ob sie sich im Test kürzer stellen lassen.
3. **Installation wiederverwenden.** Gleiches Abbild, gleiche Installation: bei `--only` die vom
   letzten Lauf nehmen (Schlüssel: Hash des Abbilds). Spart etwa 28 s je Versuch.
4. **Gegenproben in einer Kopie.** Ein eigener `git worktree` mit eigenem Bauordner, damit der
   Arbeitsbaum frei bleibt und nichts zurückgelegt werden muss. Platz und Bauzeit vorher messen.
5. **Mehr Fehler je Lauf.** Prüfungen, die nichts verändern (Journal, Zeiten, Warnungen), sammeln
   statt abbrechen; ein Lauf zeigt dann alle.
6. **QEMU-Fehler sofort melden.** Endet QEMU vor dem Start, dessen Meldung zeigen statt „did not
   finish booting“.
7. **Doppeltes streichen.** Was mehrere Szenarien prüfen, einmal prüfen; was ohne VM geht, als
   Unit-Test. Jede gestrichene Prüfung begründen.
8. **Weniger vCPUs** für Szenarien ohne Desktop (`docs/durchsicht-2026-12.md`, B4), dann mehr VMs
   nebeneinander. Nur wenn die Zeitprüfungen stabil bleiben.

**Für Menschen, die testen:** den Weg vom fertigen Stand bis zum Ergebnis eines Hardware-Tests
(`hw-test.sh` auf dem Messzweig) einmal durchgehen: jeden Handgriff zählen, kürzen, und am Ende
auf dem Bildschirm sagen, was grün ist und was fehlt.

**Platz (Besitzer 19.12.):** etwa 75 GB auf Windows, davon 60 GB in WSL belegt (`~/beize` 27 GB, davon
`build/` 16 GB; `~/upstream` 19 GB; `~/hw-logs` 4 GB; `~/scratch` 4 GB). Klären, was davon gebraucht
wird; `bz` räumt Wiederherstellbares (alte Releases, Stempel, rote Logs) nach klaren Regeln selbst
auf. Messdaten und Upstream-Arbeit nur nach Rückfrage löschen. Die WSL-Platte wird nicht von selbst kleiner.

**Beize auf Beize bauen:** das Ziel nach den Updates (ADR 0004: das Werkzeug hängt nicht an WSL). Jetzt
nur: nichts bauen, was WSL voraussetzt, und aufschreiben, was auf Beize noch fehlt.

**Für KI:** `docs/STATUS.md` ist über 500 Zeilen lang und wird in jedem Chat ganz gelesen. Auf
Stand, nächste Schritte und offene Punkte kürzen; Verlauf gehört in Git.

## So arbeiten, bis das gebaut ist

- Vor dem zweiten Lauf mit demselben Fehler: Mitschnitt oder Log, keine Vermutung.
- Mehrere unabhängige Gegenproben in einen Lauf legen, aber nicht zwei in dasselbe Szenario.
- Skripte liegen im Scratchpad, Ausgaben für den Smoke unter `build/work/`.
- Läufe in den Hintergrund; währenddessen nur, was weder Baum noch CPU braucht.

## Fertig, wenn

Vorher und nachher gemessen: Gate nach einer kleinen Änderung, ganzes Gate, ein `--only`-Versuch,
CI je Push. Ziel als Vorschlag, nicht belegt: kleine Änderung unter 2 min, ganzes Gate unter 4 min.
Zehn volle Gates nacheinander ohne unerklärten roten Lauf, und jede gestrichene Prüfung begründet.
