# Durchsicht Beize: Tests, Dauer, VMs, Fehler im System (17.12.2026)

Nur gelesen: kein Build, keine VM, nichts im Repo geändert. Gelesen wurden Code, die 50 Logs in
`build/work/logs/failed/`, die CI-Läufe seit 2.12. (gh) und ein Teil der Mesa-26.3.1-Quellen aus
`build/cache/mesa-26.3.1.tar.xz`. Was ich gesehen habe und was ich daraus schließe, ist getrennt
gekennzeichnet: **bewiesen** (Quelltext und Log zeigen es), **wahrscheinlich** (Zahlen passen,
der letzte Beweis fehlt), **Vermutung**.

---

## 1. Kurzfassung: der „platte Reifen“, nach Gewicht geordnet

1. **Auf lavapipe wartet der Compositor bei jedem Bild auf die fertige GPU-Arbeit, und zwar in
   seiner einzigen Ereignisschleife (bewiesen).** `export_frame` holt sich den Fence des Bildes
   als sync_file (`vkGetFenceFdKHR`). Lavapipe kann keine echten sync_files und ruft dafür
   `vk_common_DeviceWaitIdle` auf (Mesa `lvp_pipe_sync.c:272-277`, Kommentar: „wait for lavapipe
   to finish rendering“). Der Schritt `sync` im Pacing-Log ist deshalb in jeder VM genau so lang
   wie die GPU-Zeit des Bildes (217,51 gegen 217,45 ms, 226,73/225,06, 245,35/245,31). So lange
   liest der Compositor weder Eingaben noch Wayland-Nachrichten. Jedes VM-Ergebnis, das von
   Eingabe- oder Bildzeiten abhängt, misst also „Renderzeit von lavapipe“ und nicht Beizes Takt.
   Auf NVK gilt das nicht. Die Tests prüfen damit einen Weg, den echte Hardware nie nimmt.
2. **Getippte Tasten gehen im Kernel verloren, weil der Compositor zu lange nicht liest
   (wahrscheinlich, die Zahlen passen genau).** Der evdev-Puffer einer AT-Tastatur fasst 64
   Ereignisse; ein Tastendruck samt Loslassen braucht 6 davon. Nach rund 10 Tasten läuft er
   über. Dann verwirft der Kernel alles, was im Puffer steht, und meldet `SYN_DROPPED`; libinput
   holt den Tastenzustand nach, die Zeichen sind weg. Im Tipp-Wackler stand der Compositor
   581 + 253 + 182 ms fast am Stück (drei späte Bilder hintereinander, 16,26–16,99 s). In der
   Zeit kamen etwa 15 Tasten, und genau 15 fehlen („eize-terminal-s“). Die 5 zusätzlichen „b“
   sind die Tastenwiederholung des Clients (500 ms Verzögerung, dann alle 30 ms), weil das
   Loslassen von „b“ erst nach dem Stau ankam. libinput meldet `SYN_DROPPED` nur auf
   Info-Ebene, und der Compositor zeigt nur Fehler: im Log ist davon nichts zu sehen. Der
   Smoke zählt IRQ-1-Bytes. Damit beweist er nur, dass die Bytes beim i8042 ankamen, nicht dass
   sie beim Compositor ankamen.
3. **Das Testwerkzeug belastet den Gast stark, genau dort, wo es Zeiten misst (bewiesen, wie
   stark es wirkt, ist eine Vermutung).** Fast jedes Warten fragt alle 200 ms über die serielle
   Konsole, und meist läuft dabei `journalctl --user -b -u … -o cat` über das ganze Journal der
   Sitzung, dessen Ausgabe komplett durch den UART geht. Pro Lauf sind das 250–320
   journalctl-Aufrufe und 0,4 MB (Desktop) bis 1,6 MB (Sound) serielle Ausgabe, ohne den
   Fehler-Dump. Ein UART-Byte kostet einen VM-Exit, unter WSL2 sogar einen verschachtelten
   (machine.rs/console.rs sagen das selbst). Das kostet CPU im Gast auf denselben 4 vCPUs, auf
   denen lavapipe zeichnet, und zwar während Animationen gemessen werden.
4. **Der Wirt ist mit vCPUs überbucht, und der Gast sieht das (wahrscheinlich).** In 13 der 50
   roten Logs steht „clocksource: Watchdog remote CPU N read timed out“. Eine vCPU des Gasts hat
   dann nicht rechtzeitig auf einen IPI geantwortet, sie lief also auf dem Wirt gerade nicht.
   Das Gate startet 5 VMs × 4 vCPUs = 20 vCPUs auf 24 WSL-vCPUs (die selbst Hyper-V-vCPUs
   sind, verschachtelt), dazu bz, QEMU-Threads, swtpm und gegebenenfalls einen Build daneben.
   `parallel_vms` hält nur die CPUs einer VM frei.
5. **Der Bluetooth-Wettlauf ist ein echter Logikfehler der Shell, den der Testaufbau
   hervorruft (wahrscheinlich).** Beide „Geräte“ (hci0 = Beize, hci1 = Gegenseite) hängen am
   selben bluetoothd. Nach dem Neustart verbindet hci1 von sich aus Profile mit hci0
   (`ext_connect() Hands-Free unit … 00:AA:01:00:00:00`). Darauf kommt bei hci0 eine
   Sicherheitsänderung für ein Gerät, das die Shell gerade per `RemoveDevice` vergessen hat
   („Device Security Level Changed for unknown device“). Ein paar ms später ruft die Shell
   `Pair`, und das scheitert mit `AuthenticationFailed`. `pair_found` prüft nur `!paired &&
   doing.is_none()`, nicht ob gerade eine Verbindung oder Kopplung von der Gegenseite läuft.

Daneben, und für die Dauer wichtig: **Das Gate startet das längste Szenario (Sound, 195 s) erst
als zehntes.** Es beginnt erst nach etwa 118 s und bestimmt allein das Ende (≈ 313 s gegen
303 s gemessen). Und: **Die Fehlermeldung eines roten Szenarios steht nicht im aufbewahrten
Log.** Deshalb lassen sich Gegenproben und echte Wackler im Nachhinein nicht auseinanderhalten.

---

## 2. Befunde

### B1. lavapipe: der Compositor wartet synchron auf die GPU (DeviceWaitIdle in der Ereignisschleife)

**Beleg**
- `os/beize-compositor/src/render/submit.rs:301-303`: `finish_frame` → `export_frame`, die Zeit
  zählt als `spent.sync`. `submit.rs:322`: `get_fence_fd(SYNC_FD)`.
- Mesa 26.3.1 `src/gallium/frontends/lavapipe/lvp_pipe_sync.c:266-295`
  (`lvp_pipe_export_sync_file`): `vk_common_DeviceWaitIdle(...)`, Kommentar: „since we cannot
  properly support sync files from userspace, what we will do instead is wait for lavapipe to
  finish rendering“. Ohne `native_fence_fd` (llvmpipe) folgt danach noch `fence_finish(...,
  OS_TIMEOUT_INFINITE)`, und zurück kommt `-1`.
- Der Compositor hat eine einzige calloop-Schleife (`main.rs:174, 273`); gezeichnet wird in
  ihr, Eingaben (libinput) und Wayland laufen in derselben.
- Zahlen aus `failed/1797538724-04-smoke-desktop.log` (Zeilen 7707, 7801, 7814, 7922):
  „sync 217.51 … on the GPU 217.45“, „sync 226.73 / GPU 225.06“, „sync 223.53 / 223.43“,
  „sync 245.35 / 245.31“. Auch die kurzen Bilder zeigen das: „sync 22.44 / GPU 22.02“,
  „sync 67.86 / GPU 63.01“.
- Im Tipp-Wackler `failed/1797539746-27-smoke-desktop-menus.log`:639–642 kommen drei späte
  Bilder hintereinander mit „on the GPU 506.82 / 217.74 / 133.24 ms“.

**Einschätzung:** bewiesen, dass die Schleife steht, solange lavapipe rendert. Offen ist, warum
einzelne Bilder 200–500 ms GPU-Zeit brauchen (siehe B5).

**Billiges Experiment:** Im Compositor die Zeit zwischen zwei Durchläufen der calloop-Schleife
loggen, sobald sie 50 ms übersteigt (gibt es schon fast: `pacing`). Erwartung: Jedes späte Bild
mit großem `sync` erscheint dort als gleich lange Lücke. Gegenprobe ohne VM: dasselbe auf NVK,
dort sollte `sync` unter 0,1 ms liegen.

**Richtung (nicht gebaut):** Auf Treibern ohne echte sync_files (lavapipe meldet sich per
`VkPhysicalDeviceDriverProperties`) den Fence nicht exportieren, sondern den Timeline-Wert in
einem Hilfsthread abwarten und per eventfd in die Schleife melden, oder den Commit erst
ausführen, wenn der Thread fertig meldet. So machen es wlroots/Mutter bei Software-Rendering:
Der Haupt-Thread wartet nie auf die GPU.

### B2. Verlorene Tasten: der evdev-Puffer läuft über (SYN_DROPPED)

**Beleg**
- Kernel `drivers/input/evdev.c`: Puffer = max(Ereignisse pro Paket × 8, 64), auf 2er-Potenz
  gerundet. Für eine AT-Tastatur ergibt das 64. Bei Überlauf verwirft `__pass_event` die ganze
  Schlange und legt `SYN_DROPPED` hinein. (Quelle aus dem Gedächtnis, nicht im Repo
  nachgelesen; zum Nachprüfen `linux-obj`/Quellen in `build/work`.)
- Rechnung: 64 Ereignisse / 6 pro Taste ≈ 10,7 Tasten. Der Smoke tippt eine Taste etwa alle
  40–60 ms (`console.rs:533-537`: `send-key` mit `hold-time 20`, dann `sleep(40)`). Etwa 1 s
  Stau (B1, Zeilen 639–642) entspricht also ≈ 15–20 Tasten.
- Ergebnis „/run/t/bbbbbbample“ statt „/run/t/beize-terminal-sample“: Es fehlen genau 15
  Zeichen „eize-terminal-s“, und 5 Wiederholungen von „b“ passen zu 500 ms Verzögerung + 4×30 ms
  (`state/mod.rs:124`, GNOMEs Werte).
- Alle 64 Bytes kamen an: `KEYBOARD-BYTES 73 → 137` (Zeilen 504/507). Der Smoke prüft damit die
  falsche Schicht (`session.rs:243-261`); sein Kommentar kennt die 16-Byte-Schlange von QEMU,
  aber nicht den Puffer von evdev.
- In den Logs steht kein `SYN_DROPPED`, weil libinput es mit Info-Priorität meldet; sichtbar
  sind nur „libinput error: … event processing lagging behind by 38ms“
  (`1797525239-04-smoke-desktop.log`:8494).

**Einschätzung:** wahrscheinlich. Der Ablauf erklärt alle drei Beobachtungen (Bytes
angekommen, Lücke mitten im Wort, Wiederholung davor), ein direkter Logbeweis fehlt.

**Billiges Experiment:** In einer `bz debug`-VM den Compositor mit `kill -STOP` 1,5 s anhalten,
dabei 20 Tasten per QMP schicken, dann `kill -CONT`. Erwartung: nur die letzten wenigen Tasten
kommen an. Zweite Gegenprobe: dasselbe mit nur 8 Tasten, dann kommen alle an. Dauerhaft: die
libinput-Logpriorität auf Info stellen, damit „SYN_DROPPED event … some input events have been
lost“ im Journal steht. Daraus wird ein Test, der rot wird, sobald der Compositor Eingaben
verliert.

### B3. Das Testwerkzeug fragt per serieller Konsole und belastet damit den Gast

**Beleg**
- `smoke/desktop/wait.rs`: `wait_for_shell_count`, `wait_for_compositor_count`, `placed`,
  `wait_for_dock`, `wait_for_configure`, `wait_for_shell_line` fragen alle 200 ms neu; jede
  Frage tippt einen Befehl über die serielle Konsole. `SHELL_SAID = "journalctl --user -b -u
  beize-shell.service -o cat"` (`desktop/mod.rs:261`) gibt bei jeder Frage das **ganze**
  Shell-Journal über den UART aus. Dazu kommen 90 Warteschleifen im Gast (`for i in $(seq
  300) … sleep 0.2`), 16 auf dem Wirt.
- Gemessen an den Logs (Gesamtgröße minus Start minus Fehler-Dump):

  | Log | journalctl-Aufrufe | Konsolenbytes fürs Fragen |
  | --- | --- | --- |
  | 1797538724-04-smoke-desktop | 250 | 401 284 |
  | 1797539293-04-smoke-desktop-menus | 285 | 395 269 |
  | 1797540185-31-smoke-sound | 316 | 1 603 743 |
  | 1797534423-32-smoke-sound | 320 | ~1,58 MB |

  Im Sound-Log steht „Bluetooth dialog: confirm 000000“ dutzendfach, weil jeder Aufruf das
  ganze Journal neu ausgibt.
- Ein UART-Byte kostet einen VM-Exit, sagt das Werkzeug selbst (`console.rs:36-40`: „a serial
  port costs a VM exit per byte, on the nested CI runner more…“). Für das Journal am Ende gibt
  es deshalb schon eine eigene Platte, fürs Fragen nicht. Schon einmal hing eine Gast-CPU „in
  the serial port's interrupts for up to 21 s“ (`machine.rs:209`, #41).

**Einschätzung:** Menge und Weg sind bewiesen. Dass das die Bildzeiten spürbar verschlechtert,
ist eine Vermutung: plausibel, denn die Fragen laufen im Gast auf denselben 4 vCPUs mitten in
Animationen, und `journalctl` über ein wachsendes Journal ist nicht billig.

**Billiges Experiment:** Ein Desktop-Smoke mit 1 s statt 200 ms Abfrage-Takt (eine Konstante)
und ein Lauf wie bisher, beide allein auf dem Rechner, `--only desktop`. Vergleichen: Anzahl
und Maximum der „late frame“-Zeilen und die Summe von `steal` aus `/proc/stat` im Gast. Sinken
die späten Bilder deutlich, ist der Befund belegt.

**Richtung:** Das Journal nicht mehr abfragen, sondern ihm folgen. Ein `journalctl -f -o json`
schreibt über einen eigenen virtio-serial-Port (`-device virtio-serial -chardev socket`), der
Wirt liest mit und wartet auf Zeilen. Das spart CPU im Gast, und eine Zeile wird sofort
gesehen statt bis zu 200 ms später. STATUS nennt das schon als „Nebenher“; es gehört nach vorn.

### B4. Überbuchte CPUs: vCPUs des Gasts stehen still

**Beleg**
- `machine.rs:199-214, 264-267`: `VM_CPUS = 4`, `parallel_vms = min(24/4 − 1, 15 GiB/2 GiB) = 5`.
  Das sind 20 vCPUs von 24, und die WSL-CPUs sind selbst nur vCPUs von Hyper-V; KVM läuft darin
  verschachtelt.
- „clocksource: Watchdog remote CPU N read timed out“ in 13 von 50 roten Logs (`1797507920`,
  `…08231`, `…09396`, `…09575`, `…09749`, `…14002`, `…21470`, `…21630`, `…21866`, `…23153`,
  `…27113`, `…29251`, `…39746`) und in 13 Boot-Logs des letzten Laufs. Dazu kommen CPU-Spitzen
  mitten in Bildern ohne GPU-Anteil, etwa „scene 19.71 / 23.82, damage 10.58, begin 4.30“
  (`1797539746`:641–642). Solche Schritte dauern sonst 0,02 ms.
- STATUS selbst: „Last der parallelen VMs“ und der 17.12.-Hinweis, dass auch eine einzelne VM
  220–290 ms wartet. Das stimmt mit B1/B5 überein: Die Last verstärkt das Problem, der Grund
  ist sie nicht.
- Kein `-overcommit`, kein CPU-Pinning, keine cgroup-Gewichtung für die Desktop-VMs; alle
  Szenarien bekommen 4 vCPUs, auch reine Start-Szenarien.

**Einschätzung:** wahrscheinlich ein Verstärker für alles Zeitabhängige; nicht der Grund für
B1/B2.

**Billiges Experiment:** Im Smoke am Ende `/proc/stat` lesen (Spalte `steal` je CPU). Gibt es
nennenswerte Steal-Zeit, ist es belegt. Zweitens ein Gate mit `parallel_vms = 3` gegen 5,
gezählt werden die Watchdog-Zeilen und die späten Bilder.

### B5. Warum ein Bild 200–1100 ms GPU-Zeit braucht (offen)

**Beleg:** In jedem neuen Compositor-Prozess (Login-Schleife im Desktop-Smoke, PIDs 4394,
4639, 4889 …) gibt es dasselbe Muster: das erste Bild mit 27 ms `scene` und 20 ms `record`,
dann ein Bild von 217–245 ms, wenn das erste Glas sichtbar wird (Menüleiste auf dunklem Grund,
0,37 s nach dem Start), und noch eins bei „animation: dialog appears“ (223 ms). Spätere Bilder
derselben Art im selben Prozess dauern 3–60 ms. Einmal waren es 1143 ms
(`1797531115-04`, Ende). „blur … max 213.64“ im Pacing-Bericht.

**Einschätzung:** Vermutung: llvmpipe übersetzt (JIT) Shader-Varianten beim ersten Einsatz.
Das kostet einmal pro Prozess und Zustand ~200 ms. Der Mesa-Disk-Cache
(`MESA_SHADER_CACHE_DIR=%C/beize-compositor`) hilft beim zweiten Login offenbar nicht, sonst
wäre das Muster ab dem zweiten Compositor weg. Das könnte am Schlüssel des Caches liegen oder
daran, dass llvmpipe nicht alles cacht. Echtes Zeichnen ist es eher nicht, denn
Blur-Median 1,5–3 ms.

**Billiges Experiment:** Im Gast `GALLIVM_DEBUG=perf` (gibt Übersetzungszeiten aus) für den
Compositor setzen, oder einfacher: im selben Compositor zweimal denselben Dialog öffnen und
beide Bilder vergleichen. Dazu `du -s ~/.cache/beize-compositor` nach dem ersten und dem
zweiten Login. Bleibt der Cache leer, liegt es am Cache.

### B6. Bluetooth `lost_key`: Pair während die Gegenseite schon verbindet

**Beleg**
- `failed/1797534423-32-smoke-sound.log`:7517–7518 und `1797540185-31-smoke-sound.log`:7924–7925:
  „Bluetooth: found again, pairing“, direkt danach „Pairing beize:
  org.bluez.Error.AuthenticationFailed“.
- Im System-Journal desselben Laufs (`1797534423`:38418–38425):
  `50.289 ext_connect() Hands-Free Voice gateway failed connect to 00:AA:01:01:00:01`,
  `52.022 Unable to get Hands-Free Voice gateway SDP record: Software caused connection abort`,
  `52.0228 Device Security Level Changed for unknown device 00:AA:01:01:00:01`,
  `52.046 Hands-Free unit failed connect to 00:AA:01:00:00:00`. bluetoothd versucht also nach
  seinem Neustart **auf beiden Seiten** selbst Profile zu verbinden; hci0 kennt das Gerät nicht
  mehr (RemoveDevice), bekommt aber eine Sicherheitsänderung dafür.
- `os/beize-systemd/src/bluez/mod.rs:297-314` (`pair_found`): Gekoppelt wird, sobald das Gerät
  `!paired && doing.is_none()` ist und eine Suche läuft. Eine laufende Verbindung oder
  Authentifizierung der Gegenseite fragt die Funktion nicht ab.
- Testaufbau `tools/bz/src/vm/smoke/sound.rs:951-967`: `systemctl stop bluetooth` und dann
  `start` startet auch die „Gegenseite“ neu, denn hci1 gehört zum selben bluetoothd. Echte
  AirPods sind ein eigener Rechner. Ihr Wiederverbinden ist zeitlich anders, aber ebenso
  möglich.
- Der Zeitstempel der Shell-Zeile fehlt in diesen Logs (`-o cat`). STATUS nennt 11 ms Abstand
  aus `~/scratch/lost-key-authfailed.log`; das habe ich nicht gelesen.

**Einschätzung:** Der Ablauf ist wahrscheinlich, die Zeitstempel von bluetoothd sind belegt.
Der Fehler sitzt in der Shell: `AuthenticationFailed` auf ein Pair, während die Gegenseite
schon koppelt oder verbindet, darf nicht das Ende sein. Der Test zeigt einen echten Fall, aber
mit einem Zufallstakt.

**Billiges Experiment:** Im Smoke vor `Discoverable b true` auf `Connected=false` und
„kein ACL zu 00:AA:01:01:00:01“ (`hcitool con` oder btmgmt) warten. Wird der Wackler dann
seltener, ist das Rennen bestätigt. Gegenprobe: hci1 per `busctl … Connect` absichtlich
zuerst verbinden lassen; das muss den Fehler jedes Mal auslösen.

### B7. Das Gate verschenkt 50–70 s durch die Reihenfolge

**Beleg:** `smoke/mod.rs:90-112`. Laut Kommentar läuft „the longest first“, die Liste beginnt
aber mit Update, InterruptedUpdate, KeyNotConfirmed, OwnerKeys, BrokenUpdate; Desktop steht an
Platz 6, Sound an Platz 10. Gemessene Dauern aus `build/work/gate.log` (12.12., ohne
GreeterStart): Sound 195 s, Desktop 141 s, Animations 120 s, BrokenUpdate 93 s, DesktopMenus
93 s, Update 82 s, OwnerKeys 77 s, InterruptedUpdate 74 s … Install 25 s. Durchgespielt mit 5
Arbeitern: Sound beginnt bei ≈118 s und endet bei ≈313 s (gemessen „passed after 303s“).
Summe aller Szenarien nach Install ≈1160 s, geteilt durch 5 ergibt ≈232 s; die untere Grenze
ist Install + Sound = 220 s.

**Einschätzung:** bewiesen (Rechnung aus Code und Messung). Mit Sound und Desktop vorn wären
es ≈240–250 s statt ≈305 s. Die Zahlen sind vom 12.12.; den heutigen Stand misst ein Gate.

**Experiment:** keins nötig. Bei jedem Gate die Dauern ins Log schreiben (tut es schon) und
die Reihenfolge aus dem letzten Lauf ableiten.

### B8. Rote Logs lassen sich nicht einordnen: die Fehlermeldung fehlt im Log

**Beleg:** `smoke/mod.rs:395-404`: `keep_failed(&log)` kopiert die Konsole, das `FAILED: …`
geht nur auf stdout (`say!`). In keinem der 50 Logs steht „FAILED:“ (grep). Bei mehreren
Starts in einem Szenario ist es nur die **letzte** Konsole (`LAST_CONSOLE`). Der Dump bei
Fehlern schneidet das User-Journal auf 600 Zeilen und lässt „pointer at“-Zeilen weg.

**Einschätzung:** bewiesen. Genau deshalb konnte ich die Gegenproben vom 17.12. nur über
Uhrzeit und Commits zuordnen (Abschnitt 7).

**Richtung:** Die Fehlermeldung, die Git-Revision und „Gegenprobe ja/nein“ (Umgebungsvariable)
in die erste Zeile der aufbewahrten Datei schreiben; alle Konsolen des Szenarios aufbewahren.

### B9. CI-Zeitbudget „system“: zwei Gruppen

**Beleg:** Lauf 50112477581: „FAILED: … system 4.07s (budget 4.00s)“. Der Desktop scheitert,
die Base im selben Lauf liegt im Budget. `ci/system.sh:22` loggt nur „4 CPUs, 15.6 GiB“, kein
CPU-Modell. Im grünen Lauf 50135732616 braucht Boot #1 des Desktops 4,70 s und Boot #2 2,77 s
in „system“. Die VM hat 4 vCPUs auf einem Runner mit 4 CPUs (`parallel_vms` = 1), neben ihr
laufen bz, QEMU-I/O und swtpm.

**Einschätzung:** Dass es am Runner liegt, ist wahrscheinlich (STATUS: jede Unit langsamer). Die
Zweiteilung passt zu verschiedenen CPU-Generationen der gehosteten Runner (Vermutung). Beizes
Anteil am Mehr seit Oktober ist nicht getrennt.

**Experiment:** `grep -m1 'model name' /proc/cpuinfo` und `nproc` in `ci/system.sh` ausgeben,
dazu `systemd-analyze blame` des zweiten Starts als Artefakt. Nach 10 Läufen nach Modell
gruppieren. Fällt die Grenze 2,8/3,8 s mit dem Modell zusammen, ist es der Runner; dann ein
Budget je Modell oder relativ zu einem Kalibrierlauf. Zusätzlich der VM nur 3 vCPUs geben,
damit der Wirt auf dem Runner eine CPU behält.

### B10. Weitere Kleinigkeiten, die durchlaufen

- **CI-Warnung in jedem Lauf:** „Error running rustup toolchain list, falling back to default
  toolchain only“ (alle fünf roten und die grünen Läufe). `Swatinem/rust-cache` sieht also die
  Toolchain nicht, und der Cache-Schlüssel enthält sie womöglich nicht. Ein Toolchain-Wechsel
  könnte einen alten Cache treffen. Nicht weiter geprüft.
- **Kernel bei jedem Push:** Im CI-Log von 50135732616 liegen 47 s zwischen „62 of 62 packages
  up to date“ und den Zeilen „Unpacking/Configuring/Building linux“. Der Kernel wird bei jedem
  Push neu ausgepackt, gepatcht und gebaut oder gelinkt (STATUS deutet an, warum: Testschlüssel).
  Ob das echt nötig ist, habe ich nicht geklärt.
- **„Failed to load cookie file from cookie: No such file or directory“** sagt die Shell bei
  jedem Start (Shell-Journal in allen Desktop-Logs). Das ist eine libpulse-Meldung (Vermutung:
  `sound/routes.rs`/pulse-Client ohne Cookie). Harmlos, aber Lärm in einem Journal, das die
  Tests komplett lesen.
- **„Failed to destroy old mode property blob: No such file or directory“** des Compositors
  beim Moduswechsel (`1797522767-04` u. a.). Das kommt aus smithay: Das alte Blob ist schon
  weg, wahrscheinlich nach dem Übernehmen des Modus vom Greeter. Prüfen, ob es nur Lärm ist.
- **„a frame failed: page flip: … /dev/dri/card0 (deleted) (No such device)“**
  (`1797509575-06`, letzte Zeile). Gewollt im Szenario (simpledrm geht), steht aber als Fehler
  im Journal.

---

## 3. Bereich 1: alle Tests und die Teststrategie

**Grundsätzlich (gilt für fast alle Desktop-Szenarien)**
- **Was die Desktop-Szenarien zeitlich beweisen, beweisen sie für lavapipe mit synchronem
  Warten (B1).** „Animationen halten weder Tasten noch Bilder auf“ (Szenario Animations) prüft
  damit eine Schleife, die bei jedem Bild steht. Grün sagt dann „lavapipe war schnell genug“,
  nicht „der Compositor blockiert nicht“. Es fehlt eine Gegenprobe, die zeigt, dass ein langsames
  Bild die Eingabe **nicht** aufhält (z. B. ein künstlich 300 ms langes Bild, dabei tippen).
- **Eingaben werden an der falschen Schicht gezählt (B2):** IRQ-1-Bytes statt
  „beim Compositor angekommene Tasten“. Fehlt: eine Zeile „key events: n“ des Compositors oder
  das libinput-`SYN_DROPPED` als Fehler.
- **Warten über Journalzeilen ist richtig gedacht** (Bedingung statt Uhr), aber teuer umgesetzt
  (B3). Es gibt noch etwa 45 feste Pausen (`thread::sleep`), entgegen der Regel „keine festen
  Wartezeiten“: `menus.rs:110,128,513,737,806`, `windows.rs:87,113,183,484,940,943`,
  `glass.rs:58,143`, `desktop/mod.rs:854,915,921`, `auth.rs:103,114`, `gallery.rs:142,176,184,260,458`,
  `radio.rs:241,670,686,942`, `session.rs:468,733,986,1340`, `frames.rs:23,287`. Dazu die
  Eingabe-Pausen in `console.rs` (40/60 ms um Klicks und Tasten, `PASSWORD_PAUSE` 500 ms). Einige
  sind begründet (polkit-Timeout 26 s in `auth.rs:106` ist ein echter Timeout-Test, kostet aber
  26 s jedes Gate; STATUS weiß das), die meisten sind Schätzungen, wann etwas „ruhig“ ist.
- **Zeitgrenzen:** `DEADLINE`/`SCREEN_TIMEOUT` 60 s, `COMMAND_TIMEOUT` 120 s,
  `wait_for_compositor_count` 300×200 ms. Großzügig und darum selten der Grund für Rot. Ein
  hängendes Szenario kostet dafür aber bis zu 2 min.

**Je Szenario (überflogen nach Titel, Code-Kopf und Log; nicht Zeile für Zeile geprüft)**

| Szenario | beweist wirklich | fehlt / doppelt / geraten |
| --- | --- | --- |
| Install (2 Starts) | Secure Boot, TPM-Bindung, Setup-Dialog, Budget des 2. Starts | Budget misst auch den Wirt (B9); läuft allein, das ist richtig |
| ChangedBoot, SecureBootOff, UnsignedUki, ForeignDb, SecureBootUpdate, OtherTpm | Sicherheitsketten des Starts, je mit eigener Kopie | gute Gegenproben-Logik (jede ist selbst eine); kurz |
| CorruptedUsr, KeyNotConfirmed, OwnerKeys | eigenes Image je Szenario | OwnerKeys baut ein Image (77 s), das ist das Teure |
| EmergencyGate, Recovery, Privileges, WithoutAdditions | Notzugang, run0 | – |
| Update, InterruptedUpdate, BrokenUpdate | A/B-Update, Stromausfall `/usr`/UKI | ESP-Stromausfall fehlt (STATUS weiß es) |
| Desktop | Greeter, Passwort, Sperre nach 5, 8× an/ab, Absturz → Greeter | zeitkritisch auf lavapipe (B1, B5); viele späte Bilder je neuer Compositor |
| DesktopMenus | Menüs, Dialoge, polkit, Terminal-Eingabe | Tippen ist der Wackler (B2); `menus.rs:513` 300 ms statt Fokus (STATUS) |
| GreeterStart | Sicherheitsnetze des Starts, 7 Gegenproben | – |
| Animations | Animationen, Bilder ohne Aussetzer | prüft auf lavapipe nur, dass lavapipe schnell genug war (B1) |
| Sound | ALSA/PipeWire/rtkit, Bluetooth (btvirt), WLAN (hwsim), MPRIS, Helligkeit, rfkill | längstes Szenario (195 s), läuft als zehntes (B7); `lost_key` mit beiden Seiten in einem bluetoothd (B6); 1,6 MB Abfrage-Ausgabe (B3); A2DP-Vorgabe nur im Unit-Test |
| Gallery, ControlCenter | Bilder, kein Test | – |

**Unit-Tests:** `#[test]`-Anzahl je Crate: tools/bz 150, compositor 85, shell 48, draw 38,
systemd 27, ui 24, tpm 24, devices 15, wireless 14, varlink 13, brightness 13, update 12,
setup 11, terminal 9, accounts 9, vulkan 4, login-ui 4, **login 4** (2400 Zeilen, die
Aufseher-Logik mit Phasen, VTs und Neustarts), session 2. Der Aufseher wird fast nur durch den
Smoke geprüft. Die Zustandsmaschine in `beize-login/src/bin/beize-login/main.rs` (Phasen,
`adopt`, `greeter_failed`, Logout doppelt) wäre gut als reine Funktion mit Unit-Tests
abzudecken; dann sind die Wettläufe, für die es „keine sicher rote Gegenprobe“ gibt (STATUS
A9), deterministisch prüfbar. Fuzzing: 6 Ziele (Requests der Dienste, Firmware, Update-Liste),
wöchentlich.

**Was doppelt läuft:** `bz check` ruft clippy zweimal auf (Workspace und Compositor allein) und
danach `cargo test`; `build_all` übersetzt dieselben Crates nochmals mit dem Sysroot-Toolchain.
Inhaltlich ist das gewollt (anderes Ziel), es kostet aber den Großteil der lokalen Zeit vor dem
Smoke (STATUS: `cargo --timings`, gemeinsames Target).

---

## 4. Bereich 2: warum alles so lange dauert

**CI-Push (≈ 9,5 min, Lauf 50135732616)**

| Teil | Zeit | Bemerkung |
| --- | --- | --- |
| Buildroot | 8 s | nur Prüfen |
| check-Job: Container 47 s, rust-cache 35 s, `bz check` 43 s | **132 s** | **`system` wartet darauf** (`needs: [buildroot, check, nightly]`) |
| system-Job: Container 34 s, Caches 28 s | 62 s | |
| └ Pakete prüfen | 17 s | |
| └ Kernel auspacken/patchen/bauen | **47 s** | bei jedem Push, siehe B10 |
| └ /usr Base zusammenstellen, Firmware | 11 s | |
| └ initrd packen (`zstd -19 -T0`) | **12 s** | `initrd.rs:195`; für Tests reicht `-3` |
| └ /usr-Image Base (erofs) | **20 s** | |
| └ Disk-Image, Smoke Base (Install + 2 Starts) | 12 s + 30 s | |
| └ Desktop: beize-ui/beize-login bauen | **112 s** | Rust neu übersetzt, weil geändert |
| └ /usr-Image Desktop (erofs) | **32 s** | |
| └ Smoke Desktop (Install + 2 Starts) | 33 s | |

Vorschläge (nicht gebaut): (1) `system` nicht auf `check` warten lassen, sondern parallel
starten und am Ende beide verlangen. Das spart ~2 min. Rot bleibt rot, nur früher sichtbar.
(2) Kernelschritt klären: warum 47 s, wenn nichts geändert ist. (3) initrd und erofs für
Testläufe mit schneller Kompression, für Releases mit voller. (4) Base und Desktop teilen
sich die Pakete; die Base-Smoke könnte nur nachts laufen. Das wäre eine Entscheidung des
Besitzers, weil ADR 0025 die Base als eigenständig prüft.

**Lokales Gate (≈ 320–365 s)**
- `bz check` (fmt, 2× clippy, test, deny), dann `build_all`, dann Smoke ≈ 303 s (12.12.).
- Smoke: Install allein 25 s, dann 5 Arbeiter. Mit Sound zuerst wären es ≈ 245 s statt ≈ 303 s
  (B7).
- Im Smoke selbst: jede Abfrage 200 ms Takt plus Rundlauf über die serielle Konsole (B3).
  Schnellere Reaktion durch Mitlesen statt Fragen spart pro Warten im Mittel ~100 ms plus die
  Zeit von journalctl. Bei Hunderten von Abfragen je Szenario sind das grob 30–60 s pro
  Desktop-Szenario (geschätzt).
- Feste Pausen: etwa 45 Stellen, zusammen grob 20–30 s je Desktop-Szenario (geschätzt), dazu
  26 s polkit-Timeout in DesktopMenus.
- OwnerKeys (77 s) und Update (82 s) bauen ein eigenes Image bzw. Release: kaum
  zwischenspeicherbar, weil sie den Weg testen.

**Einzelne Smokes 2–5 min:** jedes Mal Install + 2 Starts (≈ 25–30 s), dann das Szenario. Ein
`--only` könnte eine Installation vom letzten Gate wiederverwenden, wenn das Image gleich ist
(Hash des disk.img); das spart ~30 s je Lauf.

---

## 5. Bereich 3: die VMs, was konkret helfen würde

1. **Compositor auf lavapipe nicht mehr blockieren lassen (B1).** Das wichtigste. Ohne das misst
   jeder Desktop-Test die Renderzeit von lavapipe.
2. **Eingabeverlust sichtbar machen (B2):** libinput-Log auf Info, `SYN_DROPPED` als Warnung, der
   Smoke verlangt null davon. Experiment mit `kill -STOP` als feste Gegenprobe.
3. **Abfragen durch Mitlesen ersetzen (B3):** ein virtio-serial-Port mit `journalctl -f -o json`
   für Shell, Compositor und login; die serielle Konsole nur noch für Befehle. Der Wirt
   wartet auf Zeilen im Speicher.
4. **CPU-Plan je Szenario statt 4 für alle (B4):** Start- und Sicherheits-Szenarien brauchen
   keine 4 vCPUs dauerhaft. Vorschlag: Desktop, DesktopMenus, Animations, Sound mit 4 vCPUs, der
   Rest mit 2. Der Planer zählt dann vCPUs statt VMs und hält ≥ 4 CPUs für den Wirt frei (QEMU-I/O-
   Threads, swtpm, bz, WSL selbst). Optional `taskset` je VM auf getrennte Kerne, damit
   Desktop-VMs nicht mit Start-VMs um Kerne kämpfen.
5. **lavapipe-Threads:** `LP_NUM_THREADS` ist nirgends gesetzt. Jeder GPU-Client (Compositor,
   Shell, Terminal, Login-UI) startet so viele Raster-Threads wie CPUs, also 4 Prozesse × 4
   Threads auf 4 vCPUs. Für den Compositor passt das; für Shell und Terminal in der VM wäre
   `LP_NUM_THREADS=1` oder `2` ruhiger (nur in Test-VMs, per Credential/Drop-in). Experiment
   vor der Entscheidung: Late-Frame-Zahl mit/ohne.
6. **Shader-Cache warm halten (B5):** wenn das Experiment JIT bestätigt: den Cache-Ordner im
   Install-Schritt einmal füllen (Install startet ohnehin den Desktop nicht, also einen Lauf des
   Desktops im Install-Image) oder `MESA_SHADER_CACHE_DIR` für Greeter- und Nutzer-Compositor
   teilen (STATUS „gemeinsamer Pipeline-Cache“).
7. **Tastatur:** PS/2 ist für den Test in Ordnung (der Besitzer hat USB; das ändert evdev
   nicht). Wichtiger: zwischen zwei Tasten erst weitertippen, wenn der Compositor die vorige
   gemeldet hat, oder in Paketen von höchstens 8 Tasten tippen, bis B1 gelöst ist. Das wäre
   aber ein Pflaster; richtig ist 1.
8. **Timer:** Die Gäste laufen auf kvm-clock (bewiesen im Boot-Journal: „Switched to clocksource
   kvm-clock“). Die Watchdog-Meldungen sind ein Zeichen von CPU-Mangel, nicht von schlechter
   Uhr. `tsc=reliable` würde nur die Meldung verstecken; nicht empfehlen.
9. **Speicher:** `prealloc=on`, 1–1,5 GiB je VM, 5 VMs ≈ 9 GB von 15 GB. Das passt; kein
   Handlungsbedarf gesehen. `preempt=full` in WSL ist Voraussetzung (das Werkzeug warnt).
10. **Konsolen-Parsing und Timeouts:** robust (Marker `BZ-DEBUG-rc`, DCS/OSC-Filter). Schwach:
    alles hängt an einer seriellen Leitung, die auch Kernelmeldungen (`console=ttyS0`,
    `loglevel=4`) und die Ausgabe der Abfragen trägt. Ein eigener Kanal für Daten (Punkt 3)
    entlastet auch hier.
11. **CI:** CPU-Modell loggen (B9); der VM 3 statt 4 vCPUs auf dem 4-CPU-Runner geben.

---

## 6. Bereich 4: Fehler im System, die durchlaufen

Breit überflogen per grep (blockierende Aufrufe, `let _ =`, `unwrap`, `sleep`, Warten ohne
Grenze) und an Stellen gelesen. Nicht jede Datei gelesen.

**Compositor (`os/beize-compositor`)**
- B1: synchrones Warten auf lavapipe in der Ereignisschleife (bewiesen). Auf NVK nicht.
- `render/mod.rs:321` `device_wait_idle` beim Abbau des Renderers. Passt (einmalig).
- `beize-vulkan/src/device.rs:95` `wait_semaphores(…, u64::MAX)`: wartet ohne Grenze, wird beim
  Readback und als Rückfall in `export_frame` genutzt (`submit.rs:296, 331`). Bei einer
  hängenden GPU fängt der systemd-Watchdog (20 s) das ab; dann gibt es eine harte Beendigung
  statt eines Fehlerpfads. Vermutung: akzeptabel, aber benennen.
- libinput-Meldungen unter „error“ werden geloggt, Info nicht (B2).

**Beize UI (`os/beize-ui`) und Terminal (`os/beize-terminal`)**
- `window.rs:545` `device_wait_idle` beim neuen Swapchain (Größenänderung). Bei jeder
  Größenänderung wartet das Fenster also auf die GPU. Auf lavapipe sind das bis zu Hunderte ms
  pro Configure beim Ziehen am Rand (Vermutung zur Größe; der Code ist bewiesen).
- Wie Mesas WSI auf lavapipe `queue_present` umsetzt (Software-Kopie in wl_shm, also wartet
  der Client), habe ich nicht nachgelesen.
- Terminal: nur 9 Unit-Tests auf 2246 Zeilen. STATUS nennt „Schrift-Verzeichnis je Zelle neu
  gelesen (`beize-draw/src/text.rs:183`)“; diese Zeile ist heute `said_unseen`. Die Angabe in
  STATUS ist veraltet oder verschoben, nicht nachgeprüft.
- Die Tastenwiederholung macht der Client, korrekt nach Protokoll. Bei einem Stau im Compositor
  (B1) erzeugt sie Zeichen, die der Nutzer nie wollte. Das trifft echte Nutzer nur, wenn der
  Compositor auch auf Hardware stockt.

**Shell (`os/beize-shell`, `beize-systemd/src/bluez`)**
- B6: `pair_found` koppelt, ohne auf eine laufende Verbindung der Gegenseite zu achten;
  `AuthenticationFailed` wird nicht als „von der anderen Seite gekoppelt“ erkannt.
- „Failed to load cookie file“ bei jedem Start (B10).
- Der PipeWire-Client ohne Eigenschaften steht schon in STATUS.

**Login (`os/beize-login`, `os/beize-login-ui`)**
- Aufseher ruft systemd und logind **synchron** auf seiner Schleife (`call()` → `sd_bus_call`,
  18 Stellen in `bin/beize-login/main.rs`, z. B. 491, 625, 657, 684, 750, 779, 842, 946, 1039,
  1221, 1239, 1268). Standard-Timeout von sd-bus ist 25 s. Ist systemd beschäftigt (daemon-reload,
  viele Jobs beim Abmelden), steht der Aufseher so lange und antwortet weder dem Greeter noch
  den Compositoren. Vermutung zur Häufigkeit. Möglicherweise steckt hier der seltene „Greeter
  kam 60 s nicht“ (STATUS), unbelegt.
- Fehler werden an vielen Stellen verworfen (`let _ =`, 21×), u. a. `vt::text`,
  `vt::activate(GREETER)` in `greeter_failed` (1264–1266) und `StopUnit` (779). Schlägt
  `vt::activate` fehl, bleibt der Bildschirm auf einem toten VT, und nichts sagt es. Das
  widerspricht Regel 3 („kein stilles Aufgeben“).
- `pam.rs:235` `steps.recv()` ohne Zeitgrenze; das PAM-Modul selbst kann hängen (z. B.
  faillock auf langsamer Platte). Vermutung, wie wahrscheinlich.
- Nur 4 Unit-Tests für die Zustandslogik (siehe Bereich 1).

**Dienste**
- `beize-tpm/src/main.rs:144-146`: `power_off()` schläft für immer, wenn `reboot()` fehlschlägt,
  ohne Meldung. `main.rs:126-127`: 60 s feste Wartezeit, dann aus. Das ist gewollt (der Nutzer
  liest), aber ein fehlgeschlagenes Ausschalten bleibt stumm. STATUS nennt schon:
  Keyring-Fehler zählt als „TPM entsperrt“ (`main.rs:149` ff.), Recovery-Keys als `String`.
- `beize-brightness`: `allowed()` (main.rs:82-93) wartet in einer Schleife auf polkits Antwort,
  `bus.wait()` ohne eigene Grenze (sd-bus' 25 s greifen nur, wenn der Aufruf ein Timeout hat;
  nicht geprüft). `ddc::I2c::open` nimmt `file.lock()` ohne Grenze: Hängt ein anderer Prozess am
  I²C-Bus, wartet jeder weitere. Je Verbindung ein Prozess, darum betrifft es nur den Regler.
- `beize-devices`, `beize-wireless`, `beize-accounts`, `beize-update`: nur per grep überflogen.
  Auffällig sind die `unwrap/expect`-Zahlen außerhalb der Tests (varlink 41, accounts 35,
  wireless 27, devices 26, brightness 25, terminal 24); ein Teil sind sicher Mutex-`lock()`
  oder Konstanten, nicht einzeln geprüft. `beize-accountsd/main.rs:236`
  `thread::sleep(FAIL_DELAY)` im Dienst: bremst bei falschem Passwort; ob das alle Anfragen
  aufhält, hängt davon ab, ob der Dienst je Verbindung einen Prozess hat (nicht geprüft).

---

## 7. Die 50 roten Logs, eingeordnet

Die Fehlermeldung steht in keinem Log (B8). Zugeordnet habe ich über Uhrzeit, den letzten
Befehl, Commits und STATUS.

- **16.12. 22:32/22:34 greeter-start (2):** Entwicklung (u. a. `cp … rules.d … No such file`,
  „the greeter cannot start“). Kein Wackler.
- **17.12. 12:45–14:29 greeter-start (12):** Bau der Sicherheitsnetze mit sieben Gegenproben
  (STATUS). Gegenproben und Entwicklung.
- **17.12. 14:29 sound (37 KB):** bricht früh ab (`/sys/class/rfkill/rfkill*` fehlt). Ohne
  Meldung nicht einzuordnen.
- **17.12. 14:51 sound (1,4 MB):** „found again, pairing“, aber ohne `AuthenticationFailed`.
  Unklar; möglicherweise eine andere Stelle von `lost_key`.
- **17.12. 16:31–19:57 desktop (26) und 17:53/18:05 greeter-start (2):** Architektur 2
  („erst vorbereiten, dann umschalten“), drei Gegenproben. Überwiegend Entwicklung.
  `1797533621` mit „AUTHENTICATION FAILED“ von run0 gehört dazu (Test der Login-UI-Absturzes).
- **17.12. 20:07 sound `1797534423`:** **echter Wackler**, lost_key (B6).
- **17.12. 21:18 desktop `1797538724`:** wartet 60 s auf „smoke's desktop shows“, Status „the
  greeter prepares“. Commit 21:19 „Smoke: beize-login dies while a desktop starts“: Entwicklung
  des A3-Tests, wahrscheinlich eine Gegenprobe.
- **17.12. 21:28 desktop-menus `1797539293`:** letzter Befehl `exit` nach Abmelden. Commit 21:32
  „Restart and Shut Down at the greeter“, also wahrscheinlich Entwicklung.
- **17.12. 21:35 desktop-menus `1797539746`:** **echter Wackler**, Tippen (B1/B2).
- **17.12. 21:43 sound `1797540185`:** **echter Wackler**, lost_key (B6).

Echte Wackler vom 17.12. sind damit sicher 3. Das passt zu STATUS („zweimal in vier Gates“
lost_key, einmal Tippen).

---

## 8. Was ich nicht prüfen konnte

- Nichts ausgeführt: keine VM, kein Build. Alle Experimente sind nur beschrieben.
- Kernel-Quelltext zu evdev nicht nachgelesen (aus dem Gedächtnis: 64 Ereignisse, Verwerfen bei
  Überlauf). Vor einer Entscheidung in `linux-obj`/den Kernelquellen prüfen.
- Ob llvmpipe-Shader per Disk-Cache wiederverwendet werden (B5): nicht geprüft.
- Mesas Wayland-WSI für lavapipe (`queue_present` auf Software): nicht gelesen.
- `~/scratch/lost-key-authfailed.log` (STATUS) nicht gelesen; Zeitstempel der Shell beim
  lost_key nur aus STATUS.
- Aktuelle Szenario-Dauern: das letzte vollständige Gate-Log ist vom 12.12. (ohne GreeterStart,
  vor 8× an/ab im Desktop); die Rechnung in B7 gilt in der Größenordnung.
- CPU-Modelle der CI-Runner: stehen nicht im Log.
- Dienste beize-devices, beize-wireless, beize-accounts, beize-update und die Shell im Ganzen nur
  per grep überflogen. Beize UI und Terminal nur an den GPU-Wartestellen gelesen.
- Ob WSL selbst (Windows-Last, Hyper-V-Planung) zur Steal-Zeit beiträgt, ist von hier nicht
  messbar.
