# Werkbank: Umgebung, Befehle, Fallstricke

## Umgebung

- Windows 11 mit **WSL2 `Ubuntu-26.04`**, Repo in WSL unter **`~/beize`**, nicht auf NTFS (ADR 0004).
  Von Windows aus `\\wsl.localhost\Ubuntu-26.04\home\<benutzer>\beize`.
- Git in WSL nutzt das `ssh.exe` von Windows (1Password-SSH-Agent): Scheitert oder hängt ein
  Push, ist 1Password gesperrt. Es fragt je Terminal neu, und nur wer am PC sitzt, kann zustimmen;
  die App vorher zu entsperren hilft nicht. Also nicht wiederholen: lokal committen, weiterarbeiten,
  am Ende einmal fragen und dann alles zusammen pushen. `gh` nur unter Windows (`-R ScripterCarft/beize`), in WSL nicht anmelden.
- **WSL-Home, nur diese vier Ordner**, keine losen Dateien:
  - `~/beize`
  - `~/hw-logs`: Hardware-Ergebnisse; ausgewertete gepackt in `archiv/`.
  - `~/upstream`: `antworten/` (Mails zum Senden), `vorgaenge/<name>/` (Patch und Bericht),
    `quellen/<projekt>` (je Projekt **ein** Quellbaum mit unseren Zweigen, auch zum Lesen).
    Gesendet: Entwurf weg, Patch bleibt bis zur Antwort. Angenommen oder abgelehnt: alles weg.
    Bauordner weg, wenn der Punkt erledigt ist.
  - Upstream-Tests: systemd-Integrationstests mit mkosi aus `~/upstream/mkosi` (Klon); in WSL
    vorher die tote `resolv.conf` im Tools-Tree durch eine leere Datei ersetzen und
    `/mnt/wsl/resolv.conf` über den Link `/etc/resolv.conf` kopieren (`~/upstream/werkzeuge/cs-test70.sh`).
    iwds Autotests unter UML: Kernel `~/upstream/linux-uml` (v7.3-rc6, regulatory.db per
    `CONFIG_EXTRA_FIRMWARE_DIR`), hostapd aus Beizes Testbau mit Wrapper
    (`~/upstream/werkzeuge/iwd-test.sh`), `-S` ohne `.py`; `tools/hwsim` (mehr als zwei Adressen) und
    `tools/run-tests` (Python 3.14: `fork`) brauchen lokale Änderungen (git stash
    `local-test-hacks` in `quellen/iwd`), nie committen.
  - `~/scratch`: Wegwerf-Arbeit. Worauf ein Dokument zeigt, liegt nie dort: Berichte mit offenen Punkten in
    `docs/berichte/` (weg, wenn alles daraus erledigt ist), Skripte für Upstream in `~/upstream/werkzeuge/`.
- **Platz:** `tools/platz.ps1` (unter Windows, Aufruf im Kopf) zeigt, wie groß Beize und seine Chats
  sind und was weg kann; `-Aufraeumen` löscht nur das. Nach jedem großen Schritt. Alte Bildschirmfotos
  löschen, nur das aktuelle bleibt. Chats älter als 7 Tage sind entbehrlich.
- Die WSL-Disk schrumpft nicht von selbst: `wsl --terminate Ubuntu-26.04; wsl --manage Ubuntu-26.04
  --compact`, nur wenn dort nichts läuft. Docker bleibt unberührt.
- **Claude Code unter Windows:**
  - Befehle als `WSL_UTF8=1 wsl.exe -d Ubuntu-26.04 -- bash -l -s <<'EOF' … EOF`. In `bash -lc '…'`
    gehen Backslashes und `$` verloren, verschachtelte Heredocs zerreißen: lieber ein Skript schreiben und über `/mnt/c/…`
    starten (aus Git Bash mit `MSYS_NO_PATHCONV=1`). Python gibt es nur in WSL.
  - Edit/Write über den Windows-Pfad setzt den Modus auf 644: vor dem Commit `git diff --summary`.
  - Die Agenten des Repos sieht es dort nicht: ein allgemeiner Agent, der zuerst die Rollendatei liest.

## Befehle

```sh
./bz check · ./bz gate · ./bz smoke [--quick] [--only desktop] · ./bz build
./bz gate --times 10                       # Dauerlauf: zehn volle Gates ohne Aufsicht (~45 min), Rot beendet ihn nicht
#   Am Ende jede Ursache einmal, mit Häufigkeit und Logs: build/work/logs/series.txt (nach jedem Gate neu).
#   Solange nichts im Repo ändern, auch keine Doku: verschiedene Stände sind keine Reihe, er hält dann an
./bz smoke --only desktop --part frames    # nur, wann Bilder erscheinen: ~107 s statt ~180 s nach einer Änderung
./bz smoke --only bluetooth --repeat 10    # was vom Zufall abhängt, N-mal in derselben VM
./bz smoke --only hanging-restart --trace 'tco_*'   # QEMUs Ereignisse ins .qemu.log
ci/counter-check.sh -w 'TEXT' -e 's/a/b/' DATEI -- ./bz smoke --only privileges
#   Gegenprobe: baut den Fehler in einem Overlay ein und verlangt Rot mit TEXT; mehrere zugleich gehen
#   Quellen werden beim Start kopiert, Bearbeiten daneben stört nicht. Baut `./bz` daneben neu, sagt sie
#   "PROVES NOTHING" und gilt nicht. Höchstens drei zugleich: Jede fährt zwei VMs (mit und ohne Fehler).
#   TEXT ist wörtlich, kein Muster. "NOT FOUND" heißt: Der Test prüft nicht, was er sagt. Ihr eigener Test: ci/counter-check-test.sh (15 s)
ci/self-check.sh                          # das Testsystem prüft sich selbst: neun eingebaute Fehler, alle müssen gefunden werden (~4 min)
#   --only TEXT nur einer · --fits nur, ob sie noch zum Code passen (in `bz check`)
./bz smoke --only gallery                 # jeder Zustand hell/dunkel als PNG, je Bildschirm: build/gallery/{hd,1440p,4k}/ (~5 min)
#   (Beleg für den Design-Gutachter; nicht im Gate)
./bz smoke --only control-center          # nur das Kontrollzentrum hell/dunkel (1440p), in build/gallery/control-center/: zum Ansehen einer Änderung, ~2 min
./bz debug 'journalctl -b -p warning' …    # Root-Shell einer VM; --machine <smoke-…> nimmt die
#   liegengelassene Maschine eines roten Laufs; '@wait N' '@screendump build/x.png'
#   '@keys ctrl+alt+t' '@click X Y' · --screen 2560x1440
./bz run · ./bz verify · ./bz outdated · ./bz cve · ./bz package <name> · ./bz -v …
./bz boot-times|hw-check ~/hw-logs/journal
./bz exec <befehl>                         # im Buildroot, z. B. cargo, ci/fuzz.sh
```

- **Echtzeit nur auf Hardware:** In der VM zeichnet lavapipe auf den vCPUs, vblank ist ein Timer.
  Nichts Großes über die serielle Konsole: ihre Interrupts hielten eine vCPU 21 s (#41; `serve::receive`). Smoke prüft Reihenfolge und Ergebnis, nie Takt; Fristen
  großzügig (`DEADLINE` 60 s). Takt misst der Messbau.
- **Ratschen:** `sizes.toml` (> 3 % bricht; größer mit Grund im Commit), `security.toml` (jede
  Abweichung bricht), `running-units.txt` (genau diese Units), `deny.toml` (Crate-Schichten).
- Ausgabe knapp: bei Fehler die letzten 40 Zeilen; Logs `build/work/logs/<paket>.log`,
  Konsolen `build/work/logs/boot/NN-<maschine>.log`, Journal je Start `.journal.json` (mit
  Shell: `.journal.txt`, läuft mit), QEMUs Worte `.qemu.log`; Rotes bleibt in `logs/failed`. Am Ende
  steht, was rot ist, warum, bei welchem Stand und wo das Log liegt. Ein roter Desktop-Check gibt Warnungen ins Konsolen-Log; die Maschine bleibt liegen.
- Zeiten: nichts geändert 0,1 s; eine Datei in einer eigenen Crate ~35 s (Cargo-Target bleibt je
  Rezept); Einzelversuch mit `--only` ab ~12 s (nimmt die Installation des
  letzten Laufs, solange Abbild und Installationstest gleich sind; das Gate installiert immer neu); Smoke und `bz gate` ~6,5 min (unter WSL 6 VMs zugleich, sonst bis 11,
  so viele Speicher und CPUs tragen: `Room` in `machine.rs`; mit 15 am 24.12. nicht schneller, aber zwei Prüfungen
  des Bildtakts und der Menüs fielen durch); am längsten `notifications` und `desktop-lock`, gut zwei Minuten (`time:` je Teil); Bau von null ~10 min. Wer Zeiten misst, lässt nichts daneben laufen.
- **Das Gate fährt immer alles.** Eine Auswahl nach geänderten Pfaden ist zweimal durchgerechnet. 30.12.: gebaut und gemessen, voll 375 s, nur der
  Kern (Desktop, Anmeldung, Sperre, Rechte, Update) 133 s und Installation. Aber über die letzten 77 Pushes brauchten 79 % trotzdem alles, im Schnitt
  321 statt 354 s; dafür zeigten sich Zufallsfehler erst nachts. Zurückgebaut (Besitzer).
- **Das echte Bild prüft nur die VM** (gemessen 19.12.): Bauen 45 s, Installation und Anmeldung 47 s, die
  Bildprüfung selbst 8,5 s. Ohne VM fehlt ein Bildschirm (WSLs Kernel hat kein `vkms`); ein nachgebauter
  prüfte den Nachbau, nicht den Weg über KMS, in dem die Fehler lagen. Dafür gibt es `--part`.
  **Entscheidungen** (wer ist vorn, wer hat die Tastatur, was folgt auf einen Absturz) gehören getrennt vom Rechner
  und werden ohne VM in jeder Reihenfolge geprüft: Vorbild `os/beize-login/src/bin/beize-login/logic/walk.rs`.
- **Keine Messung am alten Stand:** `smoke`, `run`, `debug` und `gate` bauen immer zuerst. Das Gate
  merkt sich den Stand vom Anfang; was sich währenddessen ändert, lehnt der Push-Haken ab. Nur
  `bz debug --machine smoke-…` zeigt einen alten Stand, und sagt es.
- **Szenarien teilen nichts, was eines ändert:** Jede VM hat eigene Platte, TPM und einen eigenen Ordner für
  Bilder (`logs/boot/<maschine>/`). Bis 19.12. lagen alle Bilder in einem Ordner: ein Test konnte das
  Bild einer anderen VM prüfen.
- **Langsamer wird gesagt:** Das Gate nennt Prüfen, Bauen und Smoke getrennt; gebaut wird, was sich
  geändert hat. **Zu langsam hält den Push an** (Besitzer 30.12.): Braucht das Ganze über ein Zehntel oder ein Szenario über ein Drittel und 10 s länger als
  in `smoke/usual.txt`, läuft das langsame Szenario noch einmal allein. Ist es wieder so langsam, ist der Push trotz Grün gesperrt, bis jemand nachgesehen hat: `./bz gate --slower "URSACHE"` (gesammelt in
  `logs/slower.txt`). Die Zahlen dort höher nur mit Grund im Commit.
  **Dasselbe gilt für die Rechenzeit** (Besitzer 1.1.), zweite Zahl je Zeile: je Szenario die seiner VMs, `beside` alles neben den VMs, das Ganze
  ab einem Fünftel mehr. Die Dauer verschweigt sie: Bis 1.1. packte jeder Lauf `/usr` dreimal neu (je 130 s), auch wenn sich nur ein Test geändert
  hatte, und niemand sah es. Deshalb: **Was ein Test braucht und schon gebaut ist, nimmt er** (Stempel, `test_release` in `smoke/updates.rs`); was er nur
  einmal startet, packt er schnell (`Packing::Quick`). Mehr Funktionen heißen mehr Szenarien; sie laufen nebeneinander, die längsten zuerst
  (nach den Zeiten des letzten ganzen Laufs, `smoke-times`; bis 24.12. fest gereiht, das längste lief 55 s allein: 291 statt 240 s). Die
  Dauer ist die Summe aller Szenarien durch die Plätze. Davon sind je Start 5 bis 13 s Firmware; wer kürzen will, spart Starts, und
  was alle Desktop-Szenarien brauchen (`sign_in`), prüft nur eines (`sign_in_checked`).
- **Messbau für den Test-PC:** `ci/measure.sh start 0.5.N` (eigener Ordner `~/beize-mess` mit eigenem Bau,
  darin ein Zweig von `main` mit `hw-test.sh` und `kernel/measure` des letzten; `~/beize` bleibt frei) → dort `hw-test.sh` auf das kürzen, was dieser Bau
  misst, Messzeilen `MEASURE 0.5.N` einbauen → `ci/measure.sh finish` (Tag, Bau, Smoke,
  Stick-Dateien) → Besitzer: dort `./bz release`, dann das Release auf GitHub (`docs/hardware.md`), in Beize „Check Now“ → für das Testskript
  `ci/measure.sh stick` (nur auf den USB-Stick
  BEIZE an D:, verglichen mit dem, was der Stick selbst hält: `ci/stick-hashes.ps1`). Am Ende des Tests steht, was grün, rot und nicht gemessen ist;
  `ci/hw-verdict.sh ~/hw-logs/results-*` sagt es auch hier. Ergebnisse: `D:\beize-test\results-*` nach `~/hw-logs`. Messcode
  kommt nie auf `main`.
- **CI** (`.github/workflows/ci.yml`): Buildroot-Image in GHCR; `./bz check` je Push; auf `main`
  `ci/system.sh` mit KVM: jeder Push `SMOKE=quick`, Basis und Desktop auf je einem Runner;
  nachts/manuell voll, die Szenarien auf vier Runner verteilt (`bz smoke --share 2/4`), dazu die
  Selbstprüfung und die Galerie auf je einem;
  wöchentlich voll von null, mit verify und Fuzzing. Jede Nacht `bz cve` als eigener Job („Known
  vulnerabilities“: NVD + RustSec; rot = aktualisieren oder bewerten, nicht kaputt).
  Nur-Doku-Pushes bauen nichts. Release nur von einem Commit mit grünem vollem Lauf. Runner
  4 vCPU/16 GB.

## Ein Szenario schreiben

Muster zum Abschreiben: `key_while_menu_fades` (`desktop/animations.rs`) und `greyed_network`
(`sound.rs`). Regeln mit **(baut nicht)** oder **(Test)** hält das Testsystem selbst ein.

0. **Braucht es die VM?** Was Beize entscheidet (wann ein Punkt zum Balken wird, wie lange eine Mitteilung bleibt, wer die Tastatur bekommt), prüft ein
   Unit-Test, dem man die Zeit übergibt: `now` als Parameter, nie `Instant::now()` in der Entscheidung. In die VM kommt nur der Weg durch Kernel,
   systemd, PAM, Busse, Geräte, Rechte und Bildschirm, und davon ein Durchgang, nicht jeder Fall. `app-from-vendor` wuchs so in zwei Tagen von 29 auf
   157 s. Muss eine Frist in der VM ablaufen, stellt das Szenario sie kürzer und prüft vorher den ausgelieferten Wert (Muster: `shorter_watchdogs`).
1. **Tun und warten ist eins:** `until_shell_says`, `until_compositor_says`, `until_session_says`. Liegt
   etwas dazwischen: `shell_mark`/`compositor_mark`, danach `again()`. Nie „zum dritten Mal“ **(baut nicht)**.
2. **Klicken nach Namen** (`controls.rs`): `control`, `slider`, `rows`, `menu`, `shell_menu`, `tile`,
   `open_control_center`. Fehlt ein Name, sagt ihn das Programm; gerechnet wird nicht. Noch offen:
   Leistenmenüs (nach Platz) und Fensterknöpfe.
3. **Keine Pause ohne Grund** **(Test)**: `pause.rs` hat je Grund eine. Fenster enden mit dem Test, nicht
   nach Sekunden **(Test)**.
4. **Tippen:** `keys` nimmt nur, was der Kernel puffert (zehn Tasten), sonst Fehler; Längeres mit `type_text`.
5. **Befehle im Gast:** `capture` wird rot, wenn ein Schritt scheitert. Darf er das, steht es da
   (`|| true`), oder `attempt` gibt den Status zurück. Nicht gesehen wird ein Schritt vor `&&` oder einer
   Pipe. Was es vielleicht noch nicht gibt, sucht `| found`, nicht `| grep` **(Test)**: nichts gefunden
   ist eine Antwort, kein Fehler. Eigene Programme mit `-p SyslogIdentifier=NAME` starten. Warteschleifen enden mit
   `sleep 0.2; [ $i -lt N ]; done` (wird geprüft).
6. **Die Voraussetzung beweisen:** Prüft ein Test etwas „während“ oder „trotz“, zeigt er, dass es so war.
7. **Gegenprobe**, sonst zählt die Prüfung nicht. Das Szenario dazu: den Text der Prüfung unter
   `tools/bz/src/vm/smoke` suchen, dann in `desktop/mod.rs`, welcher Teil ihre Funktion ruft. Den Fehler
   dort einbauen, wo die Prüfung hinsieht.
8. **Neue Art von Falle:** ein Fehler mehr in `ci/self-check.sh`.

## Bekannte Fallstricke

- WSL: nach OOM instabil → `wsl --shutdown`; ohne angehängte `wsl.exe`-Sitzung wird die Distro
  beendet (lange Jobs im Hintergrund mit Meldung, Logs nach `~`). `%USERPROFILE%\.wslconfig`
  `kernelCommandLine = preempt=full` (ohne: Free Page Reporting hielt CPUs bis 141 ms; `bz smoke`
  warnt). Der Stick D: ist in WSL nicht eingehängt: `sudo -n mount -t drvfs D: /mnt/d`.
- `./bz build` liest stdin: in Skripten `</dev/null`. `qemu -serial stdio` ebenso.
- Host-`cargo check` linkt nicht: fehlende C-Symbole (z. B. `sd_network_*`) erst in `bz build`.
- CI rot, lokal grün: Runner (4 vCPU, root, ohne Service-Manager, von null).
- Bit-gleiche Bauten: Zeiten über `SOURCE_DATE_EPOCH`/`BUILD_EPOCH`.
- systemd-Konsolenzeilen mit ANSI-Codes mitten im Text (`strip_ansi`); der Kernel schreibt auch
  mitten in Zeilen (`whole_line`).
- Smoke tippt über QMP echte Tasten: vor dem Öffnen von tty1 gehen sie verloren (`PASSWORD_PAUSE`);
  Haltezeiten mit `console::hold`, nicht `@keys`; gleiche Mausposition ist kein Ereignis.
- `bz debug` überschreibt `logs/boot`; `--machine` bootet die Disk der liegengelassenen Maschine.
- Rust: `fs::copy` schreibt sparse Dateien voll (`copy_sparse`); `Command::output()` setzt stdin
  auf null; per `kill` geschicktes SIGSEGV verpufft (SIGABRT nehmen).
- Vulkan: die `Instance` muss das Gerät überleben. Keine Validation-Layer im Image.
- systemd: an sd-event gehängte Verbindung schließt mit der Schleife; nach `StartUnit` auf
  `JobRemoved` warten; `ProtectHome=yes` sperrt `/run/user`; `systemctl is-active` ist bei
  „deactivating“ ungleich 0; `StateDirectory=` und `PrivateTmp=yes` ordnen nach tmpfiles (früh
  laufende Units: `ReadWritePaths=`, `PrivateTmp=disconnected`). run0 kann die letzte Ausgabe
  verlieren (262.1, `ptyfwd.c` `drained()`): im Test über eine Datei lesen.
- Smithay: `DrmCompositor` hält Client-Puffer nicht bis zum Flip; Popup-Grabs lassen erst beim
  nächsten Ereignis los (`let_go_of`).
- nouveau/NVK: Flip-Ereignisse wiederholen manchmal den vblank davor; ~100-ms-Stau der GSP;
  keine GPU-Priorität; nach Leerlauf braucht die GPU ~1,5 s bis zum vollen Takt.
- Terminal-Fehler: erst prüfen, was bash/readline linkt (ncurses), dann das Terminal.
- Ubuntu 26.04 hat uutils: `tail -n 3`, nicht `tail -3`.
- `hw-test.sh` in `bz debug`: Enter mit Pausen hineinleiten (`{ printf "\n"; sleep N; …; } | bash …`),
  Ausgabe in eine Datei.
- Cargo geht nach Dateizeiten: `./bz` setzt sie vorher nach dem Inhalt (`ci/source-times.sh`). Wer cargo
  an `./bz` vorbei aufruft, kann nach `cp -a` oder `mv` ein altes Programm bekommen.
