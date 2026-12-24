# Start und Anmeldung fertig machen: der Plan (freigegeben 24.12.2026)

Vom Besitzer freigegeben, dazu: Agenten dürfen jederzeit helfen; Intel- und AMD-Treiber kommen erst mit dem Release;
sein Tastatur-Empfänger bleibt am ST100. Danach kommen Updates und Apps, bis dahin muss das hier stimmen. Die Datei geht,
wenn alles daraus erledigt ist. „Belegt“ heißt: am Quelltext oder Log nachgeprüft. Zeiten in Sekunden ab dem Kernel (0.5.155).

## 1. Herunterfahren

- [x] **USB 0012:** ein totes Gerät hält Neustart und Ausschalten nicht mehr 83 s auf. Statt des Reboot-Notifiers `system_state`
      prüfen (`SYSTEM_HALT` bis `SYSTEM_RESTART`, gesetzt vor `device_shutdown`). In die Beschreibung: Die Sperre des Hubs darüber
      ist auch gehalten; nicht abgedeckt sind `usb_reset_device()` an einem bekannten Gerät und ein Treiber, der beim Probe hängt.
      Tests: Neustart, Ausschalten, ein heiler Stick leert seinen Puffer noch.
- [x] `beize-hang-ends`: `hung_task_check_interval_secs=10`; ohne ihn sind „60 s“ in Wahrheit 60 bis 120.
- [x] **Grenze beim Beenden 45 s** (`-Ddefault-timeout-sec=45 -Ddefault-user-timeout-sec=45`, wie Fedora) statt 90.
- [x] **Apps enden vor dem Compositor:** Sie hängen an `graphical-session.target`, der Compositor endet mit `beize-session.target` und
      wartet nicht auf sie (`beize-systemd/src/apps.rs:59`).
- [x] **Fehler sagen:** `beize-shell/src/menus.rs` `choose` schreibt nur ins Journal, wenn Abmelden, Schlafen, Neustart oder
      Ausschalten nicht geht. `Dialog::info`, wie Greeter und Sperre.
- [x] **Bild beim Herunterfahren:** Der Desktop blendet zum Zeichen auf Schwarz aus, dem Bild des nächsten Starts. Danach `CLOSEFB`, und
      die Karte bleibt offen: `FileDescriptorStorePreserve=yes` bei `beize-login`, ein kleiner Halter (dasselbe Programm wie das
      Startbild, `@` in `argv[0]`) über das letzte Töten. Sonst schaltet der Kernel mit dem letzten Schließen auf die Konsole um
      (`drm_file.c:406`). Dauert es länger, steht da, worauf gewartet wird.
- Kein Patch an nouveau (`NVKM_POWEROFF`): erst upstream fragen.
- **Berichtigt:** pstore geht auf dem PC (rund 16 Protokolle vom 23.12.). Der Neustart mit 122 s war das Warten, keine Panik. Die Panik,
  die der Besitzer sah (Pinguin, „kernel panic“), kam vermutlich beim Ausschalten nach dem Test; Protokoll in
  `/var/lib/systemd/pstore` auf dem PC, der nächste Messbau holt es.

## 2. Start

- [x] **Mount-Grenze von systemd** (belegt in drei Starts): fünf Ereignisse je Sekunde, danach warten alle Mounts bis zum Ende der Sekunde
      (`/boot` von 4,55 bis 5,50; `/sysusr/usr`, `/sysroot/usr`, `local-fs.target`). `SYSTEMD_DEFAULT_MOUNT_RATE_LIMIT_BURST=100` als
      `ManagerEnvironment=` in initrd und System (`docs/ENVIRONMENT.md` von systemd). Test: PID 1 meldet nie „entered rate limit state“.
- [x] **Grafiktreiber aus dem eingehängten `/usr`, schon in der initrd** (ab 2,2 statt 3,86): `beize-gpu.service` in initrd und System, gebaut wie
      `beize-splash` (`DefaultDependencies=no`, `IgnoreOnIsolate=yes`, `@`), `modprobe -d /sysusr` je Gerät der PCI-Klasse 0x03 (und
      `virtio*` darunter), `firmware_class.path=/sysusr/usr/lib/firmware`; nach dem Wechsel gilt `/lib/firmware`. Nicht über udev (das Beenden
      von udevd wartet auf den Worker), nicht `async_probe`. Optionen aus `modprobe.d` mitgeben (`nouveau atomic=1`).
- [x] **Wann der Greeter startet** (`beize-devicesd/scan.rs`, `gpus_turn`): je GPU nach dem Zustand ihres Moduls statt „udev hat zu
      tun“, höchstens 10 s (GDM). **Anders als geplant:** Er wartet weiter auf alle GPUs, nicht nur auf die, die die Firmware nutzte: Der
      Monitor kann an der anderen hängen, und beim Start der ersten ist das noch nicht zu wissen.
- [ ] **Greeter vorbereiten, während der Treiber lädt:** Benutzermanager früh (0,2 s). Erst nach dem Messbau: Der Treiber lädt jetzt
      früher, vielleicht wartet niemand mehr darauf. `notify_ready` vor dem Umschalten entfällt: Der Greeter bereitet sich hinter dem
      Licht vor und stellt keinen Modus mehr um.
- [x] **udev liest die Namen von USB-Hubs nicht mehr** (`recipes/patches/systemd/0006`): Hubs halten sonst alle Geräte dahinter auf. In C
      statt als Regel, damit sie ihre IDs behalten. Die Kette ist Tonchip → `usb1` → alles darunter, nicht Geschwister untereinander.
- [x] `SKIP_IFACE_SETUP` für `0b05:1a52` (`kernel/patches/0013`): Ton 0,7 statt 5,2 s nach dem Erkennen. Die 1,9 s, die seine Firmware für die
      Beschreibung braucht, bleiben.
- [x] `beize-compositor-check` nur ohne Bildschirm (0,23 s; er prüft auf dem PC lavapipe, nicht die GPU).
- [x] `systemd-pcrlogin@` weglassen, solange es den NvPCR `login` nicht gibt (38 ms je Anmeldung).
- [x] `systemd-pcrnvdone` ist vor dem Entsperren fertig. Ursache: Die Reihenfolge gilt nur mit `cryptsetup-pre.target` im Start, und
      das holte niemand (bei systemd tun es nur die Units für sysext und confext).
- Ziel: Greeter nach etwa 4,5 statt 6,55. Die Tastatur des Besitzers bleibt bei etwa 6,6 (drei Hubs tief, hinter dem Tonchip).

## 3. Ladebildschirm

- [x] Das Zeichen steht still, bis der Grafiktreiber da ist. `beize-splash` nimmt dann die echte Karte (nach Treibername, nie nach Nummer),
      stellt **einmal** den endgültigen Modus ein und lässt das Licht dort laufen, zwei Puffer mit Page Flip. Kommt kein Treiber, läuft es
      auf dem Bild der Firmware.
- [x] Übergabe an den Greeter wie beim Abmelden: Er bereitet sich dahinter vor; auf „vorbereitet“ hält `beize-login` die Karte, das Startbild
      macht `CLOSEFB`, gibt den Master ab und endet, dann wird umgeschaltet. Der Greeter führt das Licht dort weiter, wo es war.
- Fallen: Jedes letzte Schließen der Karte stellt die Konsole her, auch eines Render-Knotens; ein fremder Master gibt logind `EBUSY`;
  gleicher Modus nur mit gleichem CRTC, also eine gemeinsame Funktion für Anschluss, Modus und CRTC (`output.rs:131`).
- nouveau muss einmal umschalten (kurz schwarz). i915/xe und amdgpu (eDP) behalten das Bild, wenn der Modus gleich ist.

## 4. An- und Abmelden

- [x] **Der Zeiger ist vom ersten Bild an da** (belegt: `state/frame.rs:464-469` zeigt ihn erst nach dem Einblenden, rund 0,85 s stand oder
      fehlte er). Nur in `Veil::Black` verborgen; die Zeigerebene gehört in den ersten Commit.
- [x] **Er bleibt, wo er war** (Besitzer 24.12., ersetzt „Mitte“ vom 21.12.): der neue Master liest `CRTC_X/Y` der Zeigerebene. Ebene aus: Mitte.
- [x] **Fläche vor dem Umschalten bauen** (`gpu.rs`, `VulkanAllocator`, 73 ms): braucht keinen Master. Hat sich der Bildschirm geändert, neu.
- Verworfen: erst das Bild, dann die Eingabegeräte (44 ms). Das erste Bild sieht aus wie das stehende; danach stünde die
      Bewegung 44 ms still. So wie jetzt stehen sie vor der Bewegung, und Tippen geht früher.
- [ ] Wayland-Socket vor dem Compositor, damit die Shell parallel startet (bis 0,18 s): nach dem Messbau (STATUS 1.5).
- [x] **Eine Bewegung beim Anmelden** (Besitzer 24.12.: „erst geht login weg, dann wartet er, dann zoomt er“): Die Anmeldung steht, bis das erste
      Bild des Desktops da ist. Punkte im Feld ab 1 s.
- [x] `beize-login-ui` `power()` ruft logind auf der Bildschleife (25 s gegen `WatchdogSec=20`): auf einen eigenen Thread.
- [x] `beize-login/main.rs:308`: Zähler der Verbindungen bleibt nach einem Fehler stehen; Guard.
- Ein gemeinsamer Compositor für Greeter und Sitzung: nein, er liefe als Systembenutzer mit den Apps des Kontos.

## 5. Sperre und Schlafen

- [x] **Schlafen wird schwarz** (Besitzer 24.12.: die Sperre dabei „verwirrt“), die Sperre entsteht dahinter.
- [x] **Der Schlaf wartet auf die Sperre** (belegt: „locked before sleep“ kam 6 ms, bevor ihr Programm startete; `lock.rs` `sleep_may_come`). Vorbild GNOME `_syncInhibitor`. Smoke: „panel shown lock“ vor „suspend entry“.
- [x] **Einschaltknopf: Schlaf** (`HandlePowerKey=suspend`; belegt: nichts gesetzt, logind schaltet aus).
- [x] Beim Aufwachen geht der Bildschirm an, und die Leerlaufzeit beginnt neu (`PrepareForSleep(false)` → `input_came`).
- [x] Uhr von Greeter und Sperre: der Zeitgeber der Shell (`beize-shell/clock.rs`, `CANCEL_ON_SET`) statt des eigenen.
- [x] Halb getipptes Passwort weg bei Schlaf und Bildschirm-aus (Fokus weg → `put_away`).
- [x] Gesperrt geht der Bildschirm nach 60 s aus (Windows 60, GNOME 30), entsperrt nach 10 min.
- [ ] Fehlt nach dem Schlaf ein USB-Eingabegerät, sagt es die Sperre oder der Greeter. Nicht gebaut: Der Kernel sucht nach dem
      Aufwachen sekundenlang weiter, ein sofortiger Hinweis wäre oft falsch, und ein Vorbild gibt es nicht (STATUS).
- [x] `follow_logind` gibt nach einem Verbindungsfehler auf: neu verbinden. Zeiger auf der Sperre verborgen, bis er sich bewegt.
- Schlaf bei Leerlauf gibt es nicht; später, mit den Einstellungen.
- Aufwachen dauert 4,0 bis 4,3 s, das meiste ist USB: Der Controller verliert in S3 seinen Zustand, 16 bis 18 Geräte nacheinander.

## 6. Abschluss

- [x] Jede Prüfung mit Gegenprobe (12), volles Gate, CI, unabhängiger Prüf-Agent, ADR 0036/0020 und STATUS berichtigt. Dabei gefunden und
      behoben: Nach einem abgebrochenen Herunterfahren stand der Desktop; der Greeter kam manchmal, bevor das Licht die Karte losließ, und
      startete zweimal; das Zeichen beim Herunterfahren gab manchmal auf.
- [x] Messbau 0.5.156, vom Besitzer getestet; was daran falsch war, ist geändert (STATUS).
- [ ] Messbau 0.5.157: der schwarze Moment beim Start, und die Änderungen am PC sehen.
