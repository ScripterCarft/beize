# Prüfung von ganz Beize: Last und Größe (22.12.2026)

Nur gelesen. Nichts gebaut, keine VM gestartet, nichts geändert.

- Code: Baum `~/scratch/last/f1b`. Zeilennummern gelten dort.
- Abbild: `~/beize/build/work/variant-desktop/usr-tree/usr`.
- Hardware: `~/hw-logs/results-20261221-191012` (0.5.146, RTX 3070 Ti, 2560×1440, 240 Hz). Ruhe: `~/hw-logs/idle-1.txt`, `idle-2.txt` (Oktober, noch ohne Desktop).

So sind die Zahlen markiert:
- **GEMESSEN**: steht in einem Log oder in einer Datei.
- **GERECHNET**: die Rechnung steht dabei.
- **SCHÄTZUNG**: nicht belegt. Vor dem Bau messen.

F0 bis F5 aus `bericht.md` wiederhole ich nicht.

## 1. Kurz

- In den gelesenen Teilen gibt es in Ruhe **kein Pollen**. Die größten neuen Funde liegen beim **Start**, bei der **Anmeldung** und beim **Speicher je Programm**.
- Größter Gewinn: **etwa 2 s beim Start**, durch eine Udev-Regel nur für das initrd (Fund 1).
- Bei der Anmeldung (heute 1,06 s) sind etwa **0,25 s** doppelte oder vergebliche Arbeit (Funde 2 und 3).
- Jedes Programm mit Vulkan lädt auch **lavapipe und LLVM**, obwohl eine GPU da ist (Fund 4).
- Das Abbild hat **207,3 MiB**. Davon sind 95,8 MiB Firmware und etwa 34 MiB lavapipe mit LLVM. Beides hat einen Grund. Ohne Verlust gehen nur wenige MiB weg.

## 2. Funde, geordnet nach Nutzen je Aufwand

| Nr. | Fund | Gewinn | Sicherheit | Aufwand | Sichtbar |
|---|---|---|---|---|---|
| 1 | initrd wartet auf die USB-Erkennung | etwa 2 s je Start | Wartezeit gemessen, Gewinn gerechnet | klein | nein, nur schneller |
| 2 | Eingabegeräte vergeblich geöffnet | etwa 0,17 s je Anmeldung | gemessen | klein | nein, nur schneller |
| 3 | Vulkan-Instanz zweimal erzeugt | etwa 0,08 s je Anmeldung | gemessen | klein | nein, nur schneller |
| 4 | lavapipe und LLVM in jedem Programm | mindestens 0,9 MB RAM je Programm, 4–12 ms je Fensterstart | geladen: belegt; RAM: gerechnet | klein bis mittel | nein |
| 5 | `systemd-nsresourced` läuft ohne Nutzen | 6 Prozesse, 5,7–6 MB RAM | gemessen | sehr klein | nein |
| 6 | Zweiter Hintergrund dauerhaft im Grafikspeicher | 14,7 MB, bei 4K 33,2 MB | gerechnet | klein | nein |
| 7 | Bluetooth-Firmware ohne ihren Treiber | 5 MiB im Abbild, oder Bluetooth auf neuen Laptops | belegt | klein | nur als neue Funktion |
| 8 | `compositor-check` prüft meist doppelt | 0,22 s Rechenzeit je Start | gemessen | klein bis mittel | nein |
| 9 | Bild ohne Änderung wird trotzdem abgegeben | ein GPU-Auftrag und ein Aufwecken je Fall | Weg belegt, Häufigkeit offen | mittel | nein |
| 10 | Drei UI-Programme mit gleichem Code | etwa 7 MB installiert, 4 MiB im Abbild | gerechnet | mittel | nein |
| 11 | Seltene Zeichensätze (gconv) | bis etwa 3,5 MiB im Abbild | Größe gerechnet | klein | Funktion fällt weg: Entscheidung des Besitzers |

### Fund 1: Das initrd wartet auf die USB-Erkennung

- **Ort:** systemd, `rules.d/50-udev-default.rules`: die Zeile für `SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device"` mit `IMPORT{builtin}="usb_id"`. `images/initrd.toml` nimmt die Datei ins initrd.
- **Was passiert:** `usb_id` liest das Attribut `product`. Der Kernel hält dafür die Sperre, solange er am selben Hub noch Geräte erkennt. udevd kann erst enden, wenn der letzte USB-Anschluss fertig ist.
- **Wie oft:** jeder Start.
- **Kosten: GEMESSEN 2,05 s.** `system-journal.log`: Stopp von udevd bei 3,297 s, Ende bei 5,345 s. Der letzte USB-Anschluss (1-14) kommt bei 5,326 s. Der frühere Lauf in den Docs hatte 1,7 s.
- **Bekannt und neu:** Die Ursache steht in `docs/hardware.md`, die Korrektur im Kernel wurde abgelehnt. Neu ist der Weg bei uns.
- **Lösung:** Das initrd bekommt eine eigene Fassung der Regeldatei ohne diese Zeile (Zeile 20). Was sie liefert, nutzen im initrd nur Regeln, die dort nichts bewirken, etwa für Drucker (`50-udev-default.rules:21` und `:91`, `99-systemd.rules:64`). Die Regeln für Platten rufen `usb_id` selbst auf. Nach dem Wechsel ins System löst udev alle Geräte noch einmal aus, dann mit der vollen Regel.
- **Vorbild:** dracut passt Udev-Regeln für sein initrd an.
- **Gewinn: GERECHNET etwa 2 s.** Das Warten könnte teilweise ins System wandern. Dort läuft es aber neben dem Start von nouveau, der selbst etwa 2 s dauert.
- **Risiko:** klein. Prüfen: Start von einem USB-Stick, Entsperren mit einer USB-Tastatur.
- **Beweis:** Abstand zwischen „Stopping Rule-based Manager“ und „systemd-udevd.service: Deactivated“ im initrd, dazu die Zeit bis zum Greeter.

### Fund 2: Die Anmeldung öffnet alle Eingabegeräte vergeblich

- **Ort:** `os/beize-compositor/src/main.rs`, `run()`: `udev_assign_seat` läuft vor der Frage `session.is_active()`. Zweites Mal: `state/session.rs`, `activate`.
- **Was passiert:** Der Compositor des Kontos startet im Hintergrund. Er öffnet jedes Eingabegerät über logind. Jedes scheitert, weil die Sitzung noch nicht vorn ist („not using input device“). Danach legt er libinput schlafen. Beim Umschalten öffnet er alle Geräte noch einmal.
- **Wie oft:** jede Anmeldung.
- **Kosten: GEMESSEN 174 ms** (`user-journal.log`, 48,278 bis 48,452 s). Das zweite, nötige Öffnen dauert nur 20 ms.
- **Lösung:** Den Seat erst beim ersten `activate()` zuweisen. libinput verträgt ein `resume` ohne Seat.
- **Vorbild:** ADR 0036 §1.4 verlangt es selbst: „Die Eingabegeräte ruhen bis dahin.“
- **Gewinn:** etwa 0,17 s von 1,06 s.
- **Risiko:** klein. Prüfen: Tasten direkt nach dem Umschalten, Abmelden, Sperren, Bereitschaft.
- **Beweis:** Abstand zwischen „starting“ und dem Öffnen der GPU, dazu die Zeit bis „desktop shows“.

### Fund 3: Die Anmeldung erzeugt die Vulkan-Instanz zweimal

- **Ort:** `os/beize-compositor/src/gpu.rs`: `preparable()` erzeugt eine Instanz, fragt die GPUs ab und wirft sie weg. `vulkan()` macht dasselbe noch einmal.
- **Wie oft:** jede Anmeldung.
- **Kosten: GEMESSEN 81 ms** für den zweiten Durchgang (48,584 bis 48,665 s).
- **Lösung:** Instanz und gewählte GPU von `preparable()` an `vulkan()` weitergeben.
- **Vorbild:** Der Greeter von Beize macht es nur einmal.
- **Risiko:** klein. Der Weg ohne `/dev/udmabuf` muss bleiben, der Smoke prüft ihn.
- **Beweis:** nur noch eine Zeile „Created new instance“ je Anmeldung.
- **Dazu, unsicher:** Beim ersten Umschalten fragt `rescan` die Anschlüsse erneut mit Probe ab (`scan(true)`). Das dauert etwa 36 ms (GEMESSEN, 48,984 bis 49,020 s). Vielleicht genügt `scan(false)` wie in `start`. Zu prüfen ist ein Monitor, der gerade dann eingesteckt wird.

### Fund 4: Jedes Programm lädt lavapipe und LLVM

- **Ort:** `os/beize-ui/src/gpu.rs:56–69` und `os/beize-compositor/src/gpu.rs` (`check`, `preparable`, `vulkan`).
- **Was passiert:** Der Vulkan-Loader öffnet beim Erzeugen der Instanz jeden Treiber aus `/usr/share/vulkan/icd.d`, also auch lavapipe. lavapipe zieht LLVM mit (74 MB installiert). Im ganzen Baum schränkt das nichts ein.
- **Wie oft:** Compositor, Shell, Sperre und jedes Terminal-Fenster. Mit den Treibern aus F0 kommen je Programm weitere dazu.
- **Kosten:**
  - **RAM, GERECHNET: mindestens 0,9 MB je Programm.** Rechnung: 513 KB (LLVM) und 356 KB (lavapipe) in `.data.rel.ro`, die beim Laden beschrieben werden. Dazu kommt ein Teil von 710 KB `.bss`. Mein Tipp ist 1,5–2,5 MB (SCHÄTZUNG).
  - **Zeit, GEMESSEN:** Instanz erzeugen 4–12 ms, kalt etwa 100 ms (6,741 bis 6,841 s). Welcher Teil auf lavapipe fällt, ist nicht getrennt gemessen.
- **Lösung:** Zuerst ohne lavapipe versuchen (`VK_LOADER_DRIVERS_DISABLE=*lvp*`). Findet sich keine GPU, noch einmal mit allen Treibern. Eine gemeinsame Stelle für Compositor und Beize UI.
- **Vorbild:** Chromium nimmt SwiftShader erst, wenn die Hardware ausfällt.
- **Risiko:** mittel. In der VM und ohne GPU-Treiber muss lavapipe weiter kommen. Fremde Apps erben die Einstellung nicht, wenn sie nur im eigenen Prozess gilt.
- **Beweis:** `grep -c libLLVM /proc/PID/maps` ist 0. `Private_Dirty` aus `/proc/PID/smaps_rollup` vorher und nachher.

### Fund 5: `systemd-nsresourced` läuft immer, ohne etwas zu können

- **Ort:** `images/base/system.preset` schaltet es nicht ab. `images/base/running-units.txt:72–73` führt es unter „nutzt in Beize noch nichts“.
- **Was passiert:** Der Dienst verteilt UID-Bereiche für Container. Die Abfrage der Benutzer weckt seinen Socket bei jedem Start. Danach bleibt er. Er meldet selbst: „Not setting up BPF subsystem, as functionality has been disabled at compile time“ (5,780 s).
- **Kosten: GEMESSEN** 6 Prozesse und 5,7–6 MB RAM (`idle-1.txt`). Dazu kommt das Laden des Moduls `overlay` beim Start. In Ruhe weckt er die CPU nicht.
- **Lösung:** `disable systemd-nsresourced.socket` und `disable systemd-mountfsd.socket`, mit Begründung nach ADR 0013. ADR 0018 (Zeile 101) nennt beide als späteren Weg für Container. Sie kommen dann mit dieser Funktion zurück.
- **Risiko:** klein. `running-units.txt` und `security.toml` müssen mit. Prüfen: Anmeldung und Kontenliste.
- **Beweis:** `systemd-cgtop -b -n1 -m`. Der Dienst fehlt.

### Fund 6: Der Hintergrund der anderen Darstellung bleibt im Grafikspeicher

- **Ort:** `os/beize-compositor/src/state/frame.rs:248–263` (`backdrop_spare`), Bildformat in `render/mod.rs:158`.
- **Was passiert:** Der Compositor zeichnet Hell und Dunkel voraus und behält beide. So muss ein Wechsel nur wählen. Gewechselt wird aber selten.
- **Kosten: GERECHNET.** 2560 × 1440 × 4 Byte = 14,7 MB, bei 4K 33,2 MB, die ganze Sitzung lang. Bei Intel-Grafik ist das normaler RAM. Greeter und Desktop haben je ein eigenes Paar.
- **Lösung:** Nur die gemessene Helligkeit behalten, das Bild freigeben. Beim Wechsel das Bild neu zeichnen, so wie heute schon beim Start: ein Durchgang.
- **Risiko:** klein. Die Schriftfarbe der Menüleiste stimmt sofort, weil die Messung bleibt. Das erste Bild nach dem Wechsel kostet einen Durchgang mehr. Diese Zeit auf UHD 2018 messen.
- **Beweis:** Speicher des Compositors vorher und nachher, dazu die Zeile „late frame“ beim Wechsel.

### Fund 7: Bluetooth-Firmware liegt da, ihr Treiber fehlt

- **Ort:** `recipes/linux-firmware.toml` (`runtime = intel/ibt-*`) und `kernel/beize.config:1334` (`CONFIG_BT_INTEL_PCIE` ist aus).
- **Was passiert:** Die Dateien `ibt-*-pci.*` braucht nur der Treiber für Bluetooth über PCIe. Der ist nicht gebaut. Neue Intel-Laptops (BE2xx über PCIe) haben deshalb kein Bluetooth.
- **Kosten: GERECHNET** 6,4 MB installiert, etwa 5 MiB im Abbild (eigene zstd-Probe). Ein kleiner Teil (`iml`) wird auch über USB gebraucht.
- **Lösung:** Den Treiber als Modul einschalten. Das passt zur Regel, keinen Treiber wegzulassen. Dann ist die Firmware nicht mehr unnütz. Das Abbild wird dadurch nicht kleiner.
- **Vorbild:** Soweit ich weiß, liefern große Distributionen den Treiber mit. Nicht nachgeprüft.
- **Risiko:** klein. Der Rechner des Besitzers hat Bluetooth über USB, der Test braucht andere Hardware.

### Fund 8: `beize-compositor-check` beweist meist, was der Greeter schon beweist

- **Ort:** `os/beize-compositor/beize-compositor-check.service`, `system/usr/lib/beize/boot-health`.
- **Was passiert:** Bei jedem Start zeichnet ein Extra-Programm zur Probe. Auf dem Rechner des Besitzers traf es lavapipe, weil nouveau noch lud. Später zeigt sich der Greeter mit dem echten Compositor. `beize-login.service` gilt erst dann als gestartet, und `boot-health` wartet darauf.
- **Kosten: GEMESSEN 0,22 s** (6,741 bis 6,962 s), dazu das Lesen von LLVM von der Platte. Das läuft neben nouveau. Ob der Greeter dadurch später kommt, ist nicht gemessen.
- **Lösung:** Die Probe nur machen, wenn kein Bildschirm da ist. Nur dann beweist der Greeter nichts.
- **Risiko:** mittel. Es geht um die Rückkehr zur alten Version nach einem schlechten Update. Beide Fälle testen: ohne Monitor und mit kaputtem Compositor.
- **Reihenfolge:** erst nach Fund 4. Ohne LLVM für den Greeter spart es dann auch das Lesen.

### Fund 9: Ein Bild ohne Änderung wird trotzdem abgegeben

- **Ort:** `os/beize-ui/src/window.rs:514–549` und `renderer.rs`, `draw`.
- **Was passiert:** Seit F1 zeichnet Beize UI nur, was sich ändert. Ändert sich nichts, gibt es trotzdem einen Auftrag an die GPU und ein Bild mit einem Pixel Schaden ab. Der Compositor wacht dafür auf.
- **Wie oft:** nicht bekannt. In Ruhe zeichnet niemand, dort kostet es nichts.
- **Kosten:** je Fall klein (SCHÄTZUNG: unter 0,2 ms).
- **Lösung:** Vor dem Holen des Bildes vergleichen und dann nichts abgeben.
- **Vorbild:** GTK und Smithay überspringen ein Bild ohne Schaden.
- **Risiko:** mittel. Wer auf den nächsten Frame-Callback wartet, darf nicht stehen bleiben. Deshalb **erst zählen, dann bauen**: die Debug-Zeile „submission N … 0.000 MP“.

### Fund 10: Shell, Terminal und Anmeldung tragen denselben Code dreimal

- **Ort:** `beize-shell`, `beize-terminal`, `beize-login-ui`.
- **Was passiert:** Text (etwa 1,6 MB), Symbole (etwa 0,75 MB), Wayland und Beize UI stecken in jedem Programm. Eigener Code der Anmeldung: nur 61 KB.
- **Kosten: GERECHNET.** Etwa 3,4 MB gemeinsamer Code je Programm, zweimal zu viel: etwa 7 MB installiert, etwa 4 MiB im Abbild. Im RAM teilen sich die Programme den Code heute auch nicht.
- **Lösung:** Ein Programm mit drei Namen.
- **Vorbild:** BusyBox und toybox.
- **Risiko:** mittel. Die Rechte hängen an der Unit, nicht am Programm, das passt. Eine Änderung am Terminal ändert dann aber auch das Programm der Anmeldung. **Nicht eilig.**

### Fund 11: 255 Umwandler für Zeichensätze

- **Ort:** `recipes/glibc.toml:78`, `usr/lib/gconv`.
- **Kosten:** 8,2 MB installiert, etwa 3,7 MiB im Abbild (GERECHNET, zstd-Probe).
- **Lösung:** Nur die häufigen behalten (UTF, ISO-8859, Windows).
- **Vorbild:** Fedora und Debian trennen die seltenen in ein Extra-Paket ab.
- **Folge:** `iconv` kann seltene Zeichensätze nicht mehr. Das ist ein Verlust an Funktion. Darum **nicht ohne den Besitzer**. Ich rate ab.

## 3. Bekannt, jetzt mit Zahl

- **Textkonsole beim Start der GPU: GEMESSEN 133 ms** (7,945 bis 8,078 s). Der Greeter wartet darauf: „no GPU starts any more“ kommt bei 8,083 s. ADR 0036 §1.1 plant `FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER=y` zusammen mit `quiet`. Gebaut ist es nicht. Es ändert, was beim Start zu sehen ist.
- **TPM-Messung je Anmeldung:** 36–43 ms, obwohl sie übersprungen wird („NvPCR 'login' is not initialized“). Die Ursache (Speicher des TPM voll) ist bekannt.
- **Updates laden alles neu:** etwa 245 MB je Version. Deltas stehen in ADR 0020 als offen. Firmware und LLVM sind zusammen mehr als die Hälfte des Abbilds und ändern sich selten. Ein Delta würde hier viel bringen.
- **ntpd-rs** versucht es ohne Netz jede Sekunde erneut. Das ist gemeldet.

## 4. Größe

### Summen (GEMESSEN)

| Teil | Größe |
|---|---|
| `/usr` installiert | 451,97 MiB (5186 Dateien, 832 Links) |
| `usr.erofs` | **207,3 MiB** (217.415.680 Byte) |
| Verity-Daten | 1,7 MiB |
| UKI | 29,4 MB (Kernel 9,2, initrd 10,9, Microcode 8,1, Rest) |

### Was im Abbild am meisten Platz braucht (komprimiert)

| Teil | MiB | Anteil |
|---|---|---|
| Nvidia-Firmware (davon GSP 65,3) | 66,7 | 32 % |
| LLVM | 31,1 | 15 % |
| Intel-WLAN-Firmware | 15,6 | 8 % |
| Intel-Bluetooth-Firmware | 13,5 | 7 % |
| Vier eigene Programme | 10,5 | 5 % |
| nouveau-Vulkan (NVK) | 3,3 | 2 % |
| lavapipe | 2,8 | 1 % |

### Die größten Pakete installiert (MiB)

| Paket | MiB | Paket | MiB |
|---|---|---|---|
| Firmware | 159,7 | coreutils | 10,6 |
| LLVM | 73,8 | file | 10,5 |
| Mesa | 29,3 | PipeWire | 9,1 |
| systemd | 26,6 | Compositor | 7,8 |
| Shell, Terminal, Anmeldung | 16,2 | Kernel-Module (146) | 7,1 |
| hwdb | 13,2 | OpenSSL | 7,0 |
| glibc | 12,9 | ntpd-rs | 5,6 |

### Bewertung

- Überflüssige Dateien (Header, Doku, statische Bibliotheken, Debug-Symbole) habe ich nicht gefunden.
- Die ältere GSP-Firmware (535) ist schon weggelassen: 59 MiB gespart.
- LLVM ist schon auf X86 und die nötigen Teile gekürzt. Nur lavapipe braucht es. Ganz weg geht es nur mit einem anderen Rückfall ohne GPU. Einen gleichwertigen kenne ich nicht.
- `panic=abort` würde etwa 0,4 MB Tabellen und vielleicht 1 MB Code sparen (SCHÄTZUNG). Vorher muss klar sein, dass sich Absturzberichte nicht ändern. Geringer Nutzen.
- Stärkere Kompression ist gemessen: Stufe 15 spart 3 MiB und packt 26 s länger. LZMA spart 6 MiB und startet 0,45 s später. Die heutige Wahl ist gut.

## 5. Verworfen

- coreutils als ein Programm: gemessen 3,7 MiB kleiner, aber jeder Aufruf 12–29 % langsamer.
- `INIT_ON_FREE`: bewusste Entscheidung des Besitzers.
- userdbd und nsresourced wecken die CPU regelmäßig: stimmt nicht, ihre festen Helfer laufen nicht ab.
- GSP-Firmware kürzen: geht nicht, sie ist signiert. Laden dauert höchstens 0,12 s.
- `magic.mgc` und hwdb verkleinern: im Abbild nur 0,4 und 2,1 MiB.
- Firmware einzeln komprimieren: das macht schon erofs.
- Schriften liegen je App im RAM: stimmt nicht, sie sind eingeblendet und werden geteilt.
- Doppelte Rust-Crates: fast nur im Bauwerkzeug.
- Kopien der Szene je Bild (`window.rs:394–422`): vorhanden, aber zu klein (SCHÄTZUNG 0,1 ms).
- Vier Bilder je Vollbild-Fläche bei Sperre und Greeter: GERECHNET 88 MB, bei 4K 199 MB. Aber nur, solange sie da ist, und wegen der Latenz so gewählt. Erst messen.

## 6. Was schon sparsam ist

- Ruhe der Basis: 99,99 % Leerlauf über 3 Stunden (GEMESSEN im Oktober, ohne Desktop).
- Der Compositor zeichnet nur bei Änderung. Verdeckte Fenster bekommen einen Callback je Sekunde.
- Die Uhr weckt einmal je Minute. WLAN, Bluetooth, Ton und Helligkeit melden sich, niemand fragt ab.
- Dienste für Geräte, WLAN, Helligkeit, Konten und Updates starten erst auf Anfrage.
- Das Terminal zeichnet nur bei Änderung und fasst Ausgabe zusammen.
- Glas wird nur neu berechnet, wenn sich dahinter etwas ändert.
- Module und Firmware sind nach Bedarf gewählt.

## 7. Was nur die Hardware sagen kann

Den Desktop in Ruhe gibt es in keinem Log. Das ist die wichtigste Lücke. Bitte 5 Minuten nach der Anmeldung messen, ohne Eingaben:

1. **RAM je Dienst:** `systemd-cgtop -b -n1 -m`
2. **RAM je Programm:** `grep -E 'Pss|Private_Dirty' /proc/PID/smaps_rollup` für Compositor, Shell und Terminal
3. **Aufwachen in Ruhe:** `grep ctxt /proc/PID/status`, 60 s warten, noch einmal. Die Differenz durch 60 ist die Zahl je Sekunde. Ebenso `/proc/interrupts`.
4. **lavapipe geladen (Fund 4):** `grep -c libLLVM /proc/PID/maps`
5. **Start (Fund 1):** `journalctl -b -o short-monotonic | grep -E 'Rule-based Manager|systemd-udevd.service: Deactivated'`
6. **Anmeldung (Funde 2 und 3):** im Journal des Benutzers „starting“, „not using input device“, „Created new instance“, „desktop shows“
7. **Leere Bilder (Fund 9):** mit Debug-Log die Zeilen „submission … 0.000 MP“ zählen, während man Menüs öffnet und tippt
8. **Schwache GPU:** Fund 6 auf einer UHD von 2018. Vorher braucht es F0.

## 8. Nicht oder nur teilweise geprüft

- Shell: Hauptschleife und Zeichnen gelesen. Die Module für Ton, WLAN und Bluetooth nur nach Timern und Threads durchsucht.
- Compositor: `frame.rs` ab Zeile 760, `pacing.rs`, `idle.rs` und `keyboard.rs` nicht ganz gelesen.
- Kernel-Konfiguration: nur einzelne Punkte, keine volle Durchsicht.
- Den Inhalt des initrd habe ich nur nach Größe angesehen. Ein klarer Fund war nicht dabei.

## 9. Vorschlag für die Reihenfolge

1. Fund 1 allein, mit Messung auf der Hardware.
2. Funde 2 und 3 zusammen, beide am Start des Compositors.
3. Fund 5.
4. Fund 4, am besten zusammen mit F0. Danach Fund 8.
5. Funde 6 und 7.
6. Fund 9 erst nach dem Zählen. Fund 10 bei Gelegenheit. Fund 11 nur, wenn der Besitzer es will.

## 10. Nach dem Bau (nach 0.5.147, auf Hardware ungemessen)

- Start: Das initrd wartet nicht mehr auf USB (`without` in `images/initrd.toml`); VM mit 21 USB-Geräten:
  udevd endet in 11 statt 1.880 ms, Greeter nach 5,2 statt 7,2 s. Auf dem PC gemessen waren es 2,05 s.
- Anmeldung: Eingabegeräte erst mit der Sitzung vorn (0,17 s), Vulkan einmal (0,08 s), Bildschirme nur neu
  gefragt, wenn udev etwas meldet (bis 0,04 s). Messbau 2: Passwort → Desktop, vorher 1,06 s; die Quirks von
  libinput (~11 ms) laden jetzt nach dem Umschalten.
- Speicher: lavapipe mit LLVM nur ohne GPU (1,7 MB und 6 ms je Programm), `systemd-nsresourced` aus (6 MB).
- Beize UI zeichnet kein Bild, das aussieht wie das letzte (117 von 834 im Greeter).
- `CONFIG_BT_INTEL_PCIE` ist an, nie erprobt.
- Verworfen: der zweite Hintergrund im Grafikspeicher bleibt (ohne ihn zwei späte Bilder beim Wechsel
  hell/dunkel, `0737df3`); `beize-compositor-check` bleibt bei jedem Start (Teil des Rückfalls, läuft neben
  nouveau); gconv bleibt. Später: ein Programm für Shell, Terminal und Anmeldung (~4 MiB).
