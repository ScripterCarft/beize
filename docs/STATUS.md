# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs/results-*`. Hier wird ersetzt, nicht angehängt.

## Stand (29.11.2026)

- **M3 Compositor:** Desktop mit Shell (ADR 0028 (a)–(f)) läuft auf dem PC des Besitzers
  (RTX 3070 Ti, NVK, 2560×1440 @ 240 Hz). `main` ist 0.6. **Messbau 0.5.136**
  (Tag `measure/desktop-0.5.136`, lokal) ist am 29.11. getestet und ausgewertet (unten): der
  **letzte Messbau vor Phase D** (Besitzer, 29.11.).
- **Animationen (ADR 0032) fertig, auf Hardware abgenommen** (0.5.131: „viel besser“, 0.5.132:
  „sah schon gut aus“). Schließen animiert seit 0.5.132 auf Hardware (Beize-UI-Apps rissen beim
  Beenden die Verbindung ab, a716d2d). Alt+Tab-Ring 0,1 s (Besitzer, 28.11.).
- **Anmeldedialog (ADR 0031), Fokus (ADR 0030):** auf Hardware gut. run0 ohne 25-s-Grenze über
  den eigenen systemd-Patch 0002.
- **Updates 27.11.:** Linux 7.3.6 (Start ab Loader 8,5 s statt 13,6 s, #11 erledigt), Mesa
  26.3.1, LLVM 23.1.6, Vulkan 1.4.369, linux-firmware 20261124, neun Basis-Pakete, Rust-Locks.
  xkeyboard-config bleibt 2.48 (#20). Dependabot #45 (parley 0.13, skrifa 0.49, resvg 0.50,
  xkbcommon 0.9) rot: parleys API (`Layout::align`) – gehört zur Schrift im UI-Overhaul.
- **0.5.136 ausgewertet (29.11.,** `~/hw-logs/results-20261129-181215`**):**
  1. **Menüwechsel: gelöst.** 47 Wechsel entlang der Leiste, 3 späte Bilder in 250 ms danach
     (0.5.135: 49 späte bei 43 Schließen, „sieht aus wie 10 fps“). Das Umsetzen des Popups
     (9cf9036) trägt.
  2. **Skalierung auf Hardware:** EDID 600 × 340 mm → 108 ppi → Vorgabe 1, Zeiger 24 px.
     `BEIZE_SCALE=1.25` vom Besitzer angesehen: „alles richtig“, auf 1440p erwartungsgemäß
     groß (wie 125 % unter Windows dort zu groß) – die Vorgabe 1 stimmt.
  3. 11 späte Bilder in der Sitzung, keine Warnung: 2 beim Start des Compositors (Moduswechsel
     60 → 240 Hz im ersten Commit 76 ms, erste Szene 19 ms), 9 „GPU“ – die bekannte Zeit von
     `queue_submit` bis zum Beginn auf der leeren GPU (NVK/nouveau, 0.5.135 belegt: kein
     Client auf der GPU). Nicht weiter untersucht; Werkzeug wäre die Zeit von Submit bis zum
     ersten Zeitstempel je Bild in Mesa.
  4. B4-Abläufe (Ausblenden/Dock, Titel): vom Besitzer ohne Befund getestet.
- **Upstream:** `docs/upstream.md` (27.11. geprüft): nouveau GSP-IRQDEST in Mainline (7.4, Cc
  stable); systemd #44842 „needs-rework“, v2 und die run0-Fassung für main liegen in `~/upstream`.
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren.
- **CI:** schneller Lauf je Push, nachts voll; zuletzt alles grün. Push braucht entsperrtes 1Password.

## Als Nächstes: der Gesamtplan (28.11., Facelift 29.11.)

**Wo wir stehen (29.11.):** Phase A fertig, **Phase B fertig** (B1, B3.1–B3.4, B4; B2
entfallen). B4 gepusht (9cf9036, abbeae6, 296fc5b, a92cd7a). Das Gutachten zum Ende von B
(`beize-reviewer` über B3.2–B4) ist eingearbeitet: eine ausgeblendete App kommt auch über ihr
minimiertes Fenster zurück, Unmap vergisst „ausgeblendet“, ein umgesetztes Menü zeichnet erst
in neuer Größe, der Dock-Klick wieder wie macOS/GNOME.

**Nächster Schritt:** Phase C ohne eigene Oberfläche weiter, **C0 ist fertig**.
1. **Ton, Bluetooth und WLAN zusammen** (C2, #17, **ADR 0035**; Besitzer 29.11.: nativ,
   schnell, zuverlässig, Beize weiß selbst, ob Treiber/Firmware fehlen; AirPods schnell beim
   ersten Versuch; LAN bleibt sein Weg, WLAN als Option; Helligkeit gehört dazu).
   Board des Besitzers: ASUS ROG Strix Z790-F Gaming WiFi (ALC4080 per USB, AX211).
   - **Stufe 1 erledigt** (0004277): Kernel-Treiber (`70-sound.config`,
     `80-wireless.config`), Firmware-Regeln `descend`/`runtime` in `bz` (ADR 0015),
     wireless-regdb, `hw-check` mit USB (und wieder lauffähig). `/usr` +36 MB (Intel-Firmware).
     Offen aus Stufe 1: Die Gegenprobe für `runtime` ist nur ein Unit-Test; ob
     `intel/ibt-0040-0041` auf dem PC lädt, zeigt erst der Messbau.
   - **Stufe 2 erledigt** (89209a6, Buildroot 365924f, Schlüssel d1dc832…3c1e8d2): alsa-lib,
     alsa-ucm-conf, lua 5.5 (statisch, nur für WirePlumber), libsndfile (CMake), pulseaudio
     (nur libpulse), rtkit 0.14, pipewire 1.6.12, wireplumber 0.5.19; Sockets per
     `user.preset`, rtkit per D-Bus. Smoke `sound` (intel-hda, mit `beize-session` auf tty1):
     Karte gebunden, libpulse → pipewire-pulse → Karte läuft, Daten-Thread `SCHED_RR` über
     rtkit, keine Warnung. Belegt dabei: polkit entscheidet für PipeWire (außerhalb jeder
     Sitzung) nach der Display-Sitzung des Nutzers; PipeWire 1.6.12 schickt den rtkit-Aufruf
     ohne Antwort und sieht ein „Access denied“ nie (master behandelt die Antwort).
     Offen aus Stufe 2:
     - libsndfile 1.2.2 (2023, das letzte signierte Release): alle fünf NVD-Lücken bewertet
       (`recipes/libsndfile.toml`, Besitzer 29.11.). Zwei liegen in gebautem Code (IRCAM,
       IMA-ADPCM), erreichbar nur, wenn ein Programm im Image Dateien über libsndfile öffnet –
       neu prüfen, sobald eins das tut (etwa Systemklänge aus Dateien); oder ein neues Release.
     - Exposition wie die Units kommen (rtkit 7,0, pipewire 7,4, pipewire-pulse 6,7,
       wireplumber 7,4); eigene Härtung per Drop-in wäre ein eigener Schritt.
     - pipewire-alsa (eine reine ALSA-App) prüft der Smoke nicht: es gibt keine solche App im
       Image.
   - **4.4b erledigt** (1.12., Vorlage `D:\beize-ref\macos26-kontrollzentrum.jpg`): Module
     über dem Kontrollzentrum (ADR 0035 §5, `control_center::Module`): Bluetooths Geräte
     (Klick auf die Kachel neben dem Knopf) und die Ausgaben (Knopf am Ende der Ton-Kachel,
     auch bei einer Ausgabe), Titel + Zeilen an der Stelle des Rasters; schließt mit dem
     Kontrollzentrum. Ton-Kachel wie macOS 26: Titel „Sound“, kleiner Lautsprecher ohne
     Scheibe (Klick = stumm, Wert bleibt, wie Windows 11; stumm durchgestrichen), lauter
     Lautsprecher, Ausgaben-Knopf; Ecken `RADIUS_SURFACE` (konzentrisch zum Knopf). Smoke
     `sound` prüft den Stumm-Klick gegen `pactl` (Gegenprobe rot). Galerie: „drei Apps“
     entfällt (Besitzer), neu 17 Ausgaben-Modul. Bis zum Facelift funktional, nicht
     gestaltet (Besitzer: UX-Feinschliff dort, `docs/facelift.md`); fürs Facelift:
     Aufzoomen aus der Kachel, Schalter im Kopf des Bluetooth-Moduls, Hervorhebung unter dem
     Zeiger, Regler in Ruhe ohne Knopf (Kapsel beim Ziehen).
   - **Zuerst im neuen Chat (5.12.): alle Upstream-Antworten prüfen, vor 4.6.** Alles bis
     5315458 ist gepusht, Gate und CI grün. Der Eigentümer hat Mails von allen Stellen bekommen,
     an die gesendet wurde: logind (#44842), Greg KH (USB-Strings v2, mei/xHCI), nouveau (EDID),
     dazu viel Älteres. Vorgehen: Für jede Zeile in `docs/upstream.md` „Gesendet, wartet“ die
     Antworten lesen (GitHub über `gh`, Kernel über lore.kernel.org im Thread unter
     `~/upstream/*-thread`, `sent/`; Mails, die dort nicht stehen, legt der Eigentümer vor).
     Jede Antwort im Quelltext prüfen, dann antworten oder nacharbeiten (#44842: v2 in
     `~/upstream/systemd-logind-display/v2/` ist vorbereitet, offen sind Kompilieren und
     TEST-35). Jeder Stand kommt in `docs/upstream.md`. Senden geht nur mit der Freigabe des
     Eigentümers. Kein `op` und kein 1Password.
   - **Als Nächstes: 4.6 (Medien, MPRIS)** auf den geprüften Bausteinen (`follow`,
     `Following`, `polkit::Check`). Das Gutachten über Stufe 4 (`beize-reviewer`, 2.12.) ist
     ganz eingearbeitet: Block 1 (7fdcee7, 2c9c37d: Funde 1, 3, 4, 6, 7) und Block 2 (Funde
     2, 5, 8, 9: eine Schleife ohne Blockieren im Dienst, `polkit::Check` mit Abbruch, Shell
     ohne `flush`, `beize_systemd::follow`, `beize_varlink::follow`). Dabei gefunden und
     behoben: Kernel-Patch 0003 (MGMT Add Device bei aus, BlueZ #2879), PipeWire 0005
     (pulse-server „not ready“), A3 – Compositor-Marken „menu shown“, „panel shown“,
     „destroyed“ statt geratener Pausen im Desktop-Smoke. Der ShowPassword-„Hänger“ unter
     Last war der Test: das Journal der `varlinkctl`-Unit zeigte 60 s lang keine Zeile –
     nicht die Antwort, nicht `varlinkctl`s eigenen 45-s-Timeout (sd-varlinks Vorgabe,
     belegt) –, die Zeilen kamen spät, der Dienst hing nicht; der Test liest jetzt eine
     Datei des Dienstmanagers. Ebenso `frames` (ein Lauf, den ein vCPU-Stand teilt) und
     `closing` (10 s): sie warten jetzt auf die Bedingung. Offen nur: STATUS A3 –
     Journal-Leser auf dem Host, `cargo --timings`.
     4.5 ist fertig (a–d, unten Punkt 5); 4.5a (dbce545) und 4.5b (62bf3a2): polkit-Muster und `beize-wireless`, Smoke `sound` mit beiden Gegenproben rot
     aus ihrem Grund. Gefunden dabei: polkitd liest die uid des Subjekts nur als `i`
     (`polkitsubject.c`), Unit-Test hält den Typ. Exposition 0,8, 510 KiB.
   - **Stufe 3 erledigt** (3c2ee05): sbc 2.2, fdk-aac-free 2.0.3, liblc3
     1.1.3, BlueZ 5.88, ell 0.83, iwd 3.12 (Schlüsselbund `bluez`: Marcel Holtmann).
     PipeWire mit Bluetooth (SBC, AAC, LC3, eigenes HFP/HSP-Backend), WirePlumber mit
     Bluetooth. bluetoothd über `bluetooth.target`, iwd über eine eigene udev-Regel am
     Funkgerät (`ieee80211`); WLAN per networkd (`80-beize-wlan.network`, Metrik 600, Kabel
     jetzt 100). PKCS#8-Parser fest im Kernel statt iwds `modules-load.d` (sonst liefe
     `systemd-modules-load` bei jedem Start). Eigener PipeWire-Patch 0001: kein Fehler, wenn
     UPower fehlt (`docs/upstream.md`). `bz outdated` kennt `latest = { fedora = … }`.
     Smoke `sound` prüft auch: ohne Hardware läuft nichts; btvirt-Controller → bluetoothd an,
     A2DP und HFP bei BlueZ, SBC/AAC/LC3 geladen; hwsim-Zugangspunkt von iwd, Anmeldung mit
     gespeichertem Netz, DHCP mit Metrik 600 neben dem Kabel mit 100; keine Warnung.
     Offen aus Stufe 3:
     - Kein UPower: das Headset bekommt keinen Akkustand des Rechners (auf dem PC des
       Besitzers ohnehin keiner); mit Laptops neu prüfen.
   - **Stufe 4: die Shell, in Teilen** (Plan 30.11.; erst, was alle brauchen):
     1. **erledigt** (b8e21eb): `beize-systemd::bus` – Nachrichten als `Value`, asynchrone
        Aufrufe (Antwort per Cookie, Frist über `Bus::timeout`), Signale, exportierte
        Objekte (unbeantwortet fallen gelassen = Fehlerantwort). polkit, logind und der
        Manager laufen darüber. Die Shell muss `timeout()` und `wants_write()` in ihre
        Warteliste nehmen, sobald sie `call_async` nutzt (4.4).
     2. **erledigt** (30.11.): Geräte-Kette (ADR 0035 §6.3, ADR 0028 §5). `beize-shell`
        `devices` liest je Gerät aus `/sys` wie `lspci -k`: „No Driver“ (libkmod findet kein
        Modul), „Can't Start“ (Treiber da, Gerät nicht angemeldet – iwlwifi gibt es ohne
        Firmware frei, belegt in `iwl-drv.c`), „up“. Neu gelesen auf udev-Ereignisse
        (`beize-systemd::device`, sd-device-Monitor), nie per Timer. Bluetooth-Kachel und
        Ton-Zeile erscheinen mit der Hardware; ein offenes Kontrollzentrum wächst an seinem
        Platz. „Firmware fehlt“ zeigt die Shell bewusst nicht: steht nur im Kernel-Log.
        Sandbox der Shell: `AF_NETLINK`, ohne `PrivateNetwork=` (udev sendet nur im
        Haupt-Netz-Namensraum, Gegenprobe im Smoke rot) und ohne `ProtectKernelModules=`;
        Exposition 0,7 → 1,4. Smoke `sound`: AC'97 ohne Treiber, Testgeräte kommen, HDA
        per `unbind` „cannot start“, per `bind` wieder „up“. Die WLAN-Kette zeigt erst 4.5 in
        der Netz-Kachel. Nebenbei: `ci/buildroot/create.sh` legte Pakete mit Epoch unter
        falschem Namen in den Cache, apt lud 70 Pakete bei jedem Buildroot neu (eigener
        Commit).
     2b. **erledigt** (30.11.): Die Kette liest der Systemdienst **`beize-devices`**, nicht
        mehr die Shell (ADR 0035 §6.3). `os/beize-devices`: Bibliothek (Typen, Varlink
        `io.beize.Devices.Watch` mit `more`, Client `Watch` der Shell, Fuzz-Einstieg
        `devices_request`) und `beize-devicesd` (Scan, libkmod, sd-device). Ein Prozess je
        Verbindung wie systemds Varlink-Dienste, `DynamicUser=`, Exposition 0,8; die Shell
        wieder 0,7 (`PrivateNetwork=yes`, nur `AF_UNIX`, `ProtectKernelModules=yes`).
        Wartung: `varlinkctl call --more /run/beize-devices/io.beize.Devices
        io.beize.Devices.Watch '{}'`. Gegenprobe: Dienst mit `PrivateNetwork=yes` → Smoke
        `sound` rot („should see two Bluetooth controllers“). Nebenbei: das Rezept
        `beize-ui` nannte `os/beize-varlink` nicht (Änderungen dort bauten die Shell nicht
        neu); ein `bz`-Test prüft jetzt jedes Rezept gegen die Pfad-Abhängigkeiten seiner
        Crates. `sha2` 0.11.2 wurde zurückgezogen → 0.11.3 (eigener Commit).
     3. **erledigt** (1.12.): Ton (ADR 0035 §5). `beize-shell` `sound`: libpulse über einen
        `pa_mainloop_api`-Adapter auf `turn()` (wie `pa_glib_mainloop`, ohne Thread),
        Abonnement auf Sinks/Server/Karten, Ausgaben je Sink oder Anschluss wie GNOME,
        Lautstärke (beim Ziehen immer nur ein Wert unterwegs), Stumm, Vorgabe-Ausgabe; neu
        verbinden nur nach einer Verbindung, die bereit war. Kontrollzentrum: Regler mit
        Lautsprecher (stumm) und Pfeil, der die Ausgaben aufklappt. Tasten: der Compositor
        nimmt `XF86Audio…` mit jeder Umschalttaste (`beize_shell_v1.volume_key`), 1/16 je
        Druck wie macOS, lauter hebt Stumm auf. Smoke `sound`: Änderung von außen, Tasten,
        Klick auf den Regler, alles gegen `pactl`. Weil die Shell ab der Anmeldung mit
        pipewire-pulse spricht, startet PipeWire vor bluetoothd und in einer Sandbox: drei
        Upstream-Fixes (PipeWire 0002–0004, GLib 0001; `docs/upstream.md`), je mit Gegenprobe
        (ohne den Fix rot aus genau seinem Grund). Offen: gehaltene Lautstärketasten
        wiederholen nicht (kommt mit der Rückmeldung im Facelift); Systemklänge, wenn das
        Facelift Klänge wählt; der GLib-Fix braucht vor dem Senden einen Test in GLib.
     4. **erledigt** (1.12.): Bluetooth (ADR 0035 §2, §5). `beize-systemd::bluez`: BlueZ
        über seinen Busnamen verfolgt (nie aktiviert), ObjectManager + Signale, Agent1 als
        Standard-Agent (`KeyboardDisplay`, alle sechs Fragen als Dialog, eine nach der
        anderen), Koppeln → vertrauen → verbinden wie gnome-bluetooth, `AuthorizeService` nur
        für gekoppelte. `bus`: `Wait::Service` (ohne Frist, BlueZ' eigene Fristen),
        `add_match`. Shell `bluetooth`: Kachel-Knopf ein/aus, Rest öffnet die Liste („My
        Devices“ verbinden/trennen, „Nearby Devices“ koppeln, Windows-11-Vorbild); Suchen und
        Sichtbarkeit nur bei offener Liste. Das Kontrollzentrum hat jetzt eine allgemeine
        Liste unter ihrer Kachel (Ausgaben oder Geräte, eine zugleich). Rechte-Tabelle im ADR
        (wie Upstream: jeder lokale Nutzer, nie Passwort). Smoke `sound`: hci0 findet hci1,
        Koppeln per Druck mit Dialog, Gegenseite `beize-bluetooth-peer` (Test-Medium, wie
        BlueZ' Funktionstest), vertraut + verbunden, Knopf aus/ein; Gegenprobe ohne
        „vertrauen“ rot. Zwei eigene BlueZ-Fixes (0001/0002, `docs/upstream.md`, Gegenprobe:
        ohne sie die Fehler beim Ausschalten). Zwei bluetoothd-Fehlerzeilen nimmt der Smoke
        gezielt aus: zwei „PCs“ mit beiden Freisprech-Rollen (`TWO_PCS`, belegt in PipeWires
        `backend-native.c`), bei Headset/Handy unmöglich. btvirt gibt immer die Zahl 000000
        (`btdev.c`): der Smoke belegt, dass beide Seiten fragen, nicht den Zahlenvergleich.
        Shell +261 KiB (`sizes.toml`). Offen: „Gerät vergessen“ mit den Einstellungen; ein Gerät, das selbst koppelt (eingehend),
        prüft der Smoke nicht (die Gegenseite ist dort Standard-Agent); auf Hardware: AirPods
        im Messbau.
     5. **WLAN (ADR 0035 §7, Besitzer 1.12. freigegeben: Rechte-Tabelle und eigener Dienst).**
        Belegt: iwds Bus-Regel erlaubt `netdev`/`wheel` jede Methode, ohne polkit; DPP gibt
        die Passphrase des verbundenen Netzes heraus → nur `beize-wireless` spricht mit iwd.
        iwd fragt den Agenten des `Connect`-Absenders (`agent.c` `get_agent`) → ein Prozess
        je Verbindung reicht das Passwort durch. polkit 128 nimmt `unix-process` per pidfd.
        Teilschritte, je mit Smoke und Gegenprobe:
        a. **erledigt** (dbce545): polkit-Muster (`peer_pidfd`, `Value::Fd`, `polkit::check`).
        b. **erledigt** (62bf3a2): `beize-wireless` (`Watch`, `Scan`, `Connect` mit eigenem
           Agenten, `Disconnect`, `Forget`, `ShowPassword`). Offen: Der Smoke prüft nur den
           Admin; ein Standardnutzer (Vergessen fragt den Admin) kommt mit dem Konto-Smoke.
        c. **erledigt** (2.12.): `beize_varlink::Replies` (asynchrone Antworten, für
           `beize-devices`, networkd und WLAN). Das Netz: `Describe` asynchron statt 2 s
           blockierend in der Bildschleife; Auslöser bleibt sd-networks inotify (der
           geplante Umstieg auf networkds D-Bus entfiel: Links nennen dort keine Art,
           `networkd-link-bus.c`, und es wäre die dritte Bus-Verbindung); Kabel vor WLAN
           wie die Metrik. Shell `wifi.rs`: die Netz-Kachel zeigt Kabel oder WLAN mit Namen
           und öffnet das Modul „Wi-Fi“ (bekannte, dann andere Netze; Scan beim Öffnen),
           Klick verbindet/trennt, Passwort-Dialog; scheitert ein PSK-Netz, fragt er erneut
           (iwd sagt nur „Failed“, `station.c`). Smoke `sound` (`radio::wifi_join`, nach
           dem Bluetooth-Test): Kachel → Liste → falsches Passwort fragt erneut → richtiges
           verbindet. Gegenproben: ohne erneutes Fragen rot; Kabel-Vorrang nur im Unit-Test
           (in der VM steht das Kabel ohnehin zuerst). Offen: Einfügen und Caps Lock im
           WLAN-Dialog (mit dem Einfüge-Baustein aus `auth.rs`), Schloss-Symbol und
           Vergessen/Passwort ansehen in den Einstellungen (wie macOS), Enterprise/WEP
           „Not Supported“, Galerie-Zustand des Moduls fürs Facelift.
        d. **erledigt** (7e620f9, 8da62eb): rfkill. `SetRadio` (`.radio`, aktive Sitzung ohne Frage)
           schreibt `RFKILL_OP_CHANGE_ALL` auf `/dev/rfkill` (gsd-rfkill), systemd-rfkill
           speichert, iwd und BlueZ folgen. Schreibrecht über die Gruppe `rfkill` (udev-Regel
           wie `kvm`), Exposition 0,8 → 0,9. Ein gesperrtes Gerät hat bei iwd kein
           Station-Objekt: der Dienst geht jetzt vom Gerät aus („da, aus“). Netz-Kachel mit
           WLAN-Gerät = WLAN-Kachel (Knopf schaltet; darunter Netz oder „Ethernet“);
           Bluetooth-Knopf sperrt statt `Powered`. Smoke `sound` mit echtem Neustart: Geräte
           kommen gesperrt, „off-blocked“, „WLAN da, aus“, keine Warnung; vier Gegenproben
           rot aus ihrem Grund. Bekannt: Aus und Neustart binnen 5 s geht verloren
           (systemd-rfkill speichert nach 5 s Ruhe, `EXIT_USEC`; wie bei GNOME).
     6. Medien: MPRIS auf dem Sitzungsbus (dbus-broker läuft je Nutzer), Kachel 2 × 2.
     7. Helligkeit: logind `SetBrightness`; DDC/CI vorher libddcutil gegen eigenen Weg über
        `/dev/i2c-*` vergleichen.
     **`beize-reviewer` nach 4.5** (Besitzer 1.12.: dort, wo er am meisten hilft): Dann
     stehen alle neuen Muster der Stufe – Hardware nur über einen Systemdienst (4.2b),
     asynchrones D-Bus mit Agent in der Shell (4.4), das polkit-Rechte-Muster (4.5) –, und
     keines ist schon kopiert; 4.6 und 4.7 bauen auf geprüften Mustern. Kein zweites
     Gutachten am Ende von Stufe 4. Danach Stufe 5: ein Messbau (btmon, wpctl auf dem
     Messzweig).
   - Quellen zum Lesen in WSL `~/scratch/src` (pipewire, wireplumber, bluez, iwd,
     pulseaudio, alsa-ucm-conf, rtkit).
2. **Updates übers Internet** (C4, ADR 0020, #15): zuerst das Zurück-ADR.
3. **Apps installieren** (C3): der Besitzer möchte ein eigenes Format, aber jede App wie bei
   macOS installierbar (z. B. JetBrains Toolbox) – vor dem Bau gemeinsam besprechen.
   Was der Besitzer will (29.11.): kein Store mit Such-UI nötig, sondern ein verlässliches
   System in Beize – saubere Deinstallation, Updates überwacht, Sicherheitslücken erkannt,
   schnell; Beize hat die Oberhand und sieht jede App genau. Kein Einpflegen jeder App von
   Hand: die Pakete, die es im Netz schon gibt, nutzen. **Nur offizielle Quellen der
   Hersteller** (Besitzer, 29.11.: kein Flathub mit Fremd-Paketen von Nutzern). Seine Apps:
   Thunderbird, Brave Origin, JetBrains Toolbox, Prism Launcher, Bruno, 1Password, Docker.
   Dazu eine sehr gute Oberfläche, die sie perfekt einbindet. Ansatz zum Prüfen: App-Rezepte
   wie `recipes/*.toml` (gepinnte, signierte Quellen der Hersteller, release-monitoring),
   Sandbox und Identität je App über die App-Unit, SBOM/CVE wie `bz cve`; Docker ist ein
   Systemdienst, kein App-Fall. Vor dem ADR Optionen mit Abwägung vorlegen.
4. Mitteilungen bekommt das Facelift. Vor Phase D noch genau ein Messbau: Ton, Bluetooth, WLAN (Besitzer, 29.11.).
5. **AirPlay und AirDrop nativ** (Besitzer 2.12.: im iPhone steht „Beize“, ohne App auf dem
   Handy, kein Fremdprogramm, eigene Dienste; Hardware bis ~20 € darf gekauft werden). Nach
   C3/C4, eigenes ADR mit Belegen vorab. Vorbild: Pixel 10/9 (Nov. 2025) spricht AirDrop
   selbst, das iPhone nutzt sein normales AirDrop („Jeder für 10 Minuten“), Google in Rust.
   **Reihenfolge (Besitzer 2.12.): AirDrop zuerst und am wichtigsten, dann AirPlay
   senden, AirPlay empfangen zuletzt.** **Null Last, wenn nichts genutzt wird** (wie
   Apple): kein Prozess läuft, kein Funk ist offen; geweckt wird nur durch ein Ereignis.
   **Arbeitsweise:** nicht Berichten glauben, nichts als „geht nicht“ abhaken – selbst
   belegen (Quelltext, eigene Mitschnitte mit iPhone, eigene Tests) und Wege suchen, die
   Beize-Nutzern einen Vorteil geben.
   - **AirDrop:** BLE (BlueZ), AWDL-Funk, mDNS `_airdrop._tcp` auf `awdl0`, HTTPS
     (`/Discover`, `/Ask`, `/Upload`, rustls), Annahme als Dialog der Shell. Zu belegen,
     nicht anzunehmen: (1) was das iPhone in „Jeder für 10 Minuten“ wirklich prüft
     (Mitschnitt; „Nur Kontakte“ braucht Apples Belege – ob es einen anderen Weg gibt,
     etwa Kontakt über AirDrop-Austausch, untersuchen); (2) welcher Funk: AWDL auf dem
     AX211 neben der Verbindung (Monitor + Injektion, Kanalwechsel) oder zweiter
     USB-Stick (mt76, ~20 €, erst kaufen, wenn belegt) – und ob iOS 26 AirDrop auch über
     Wi-Fi Aware (NAN, EU-DMA; iwlwifi ab Linux 7.0) führt, selbst prüfen; (3) null Last:
     BLE-Filter im Controller (BlueZ `AdvertisementMonitor1`, Offload über Intels
     MSFT-Erweiterung) weckt per Bus-Aktivierung `beize-airdrop`, `awdl0` nur während
     einer Übertragung. Senden: nur, wenn der Nutzer teilt.
   - **AirPlay senden:** mDNS-Suche nur bei offenem Ausgabe-Menü, Ziel als PipeWire-
     Ausgabe in der Ton-Liste; Bildschirm später.
   - **AirPlay empfangen** zuletzt: `beize-airplay` per Socket-Aktivierung, mDNS
     `_airplay._tcp`/`_raop._tcp`, HomeKit-Pairing (Krypto aus Bibliotheken), PTP, ALAC
     (Apache 2.0)/AAC nach PipeWire; Spiegeln braucht FairPlay-„fp-setup“ (nur
     nachgebaut, rechtlich prüfen, Entscheidung des Besitzers).

**C0 Skalierung fertig (ADR 0034, 29.11.; 5207246 … 74efde2, Hardware 0.5.136):**
- Compositor und Beize UI zeichnen mit dem Faktor des Ausgangs (`scale.rs`,
  `wp_fractional_scale_v1` + `wp_viewporter`), Szenen in Punkten, Kanten auf Pixeln; Faktor 1
  pixelgleich zu vorher (Galerie).
- Vorgabe aus dem EDID wie Mutters `calculate_scale` (ppi/109, Mutters Faktorenmenge, unter
  20" ≈ 134 ppi, ohne Größe 1); `BEIZE_SCALE` in `~/.config/environment.d` geht vor
  (`bz debug --scale`). Die Einstellungen (benannte Größen, ADR §3) kommen mit dem Facelift.
- Galerie in drei Größen: `build/gallery/{hd,1440p,4k}/` (4K mit 1,5). QEMU meldet immer
  100 ppi, die VM bekommt also 1 ohne `--scale`.
- Zeiger: Bibata 24/32/40/48 px, die nächstgrößere flächengetreu verkleinert; der ins Bild
  gezeichnete Zeiger liest sein ganzes Bild (Smithays `from_buffer` ohne `src`, 34244c2).
- Offen: Kein Gate-Szenario läuft bei Faktor ≠ 1; 1,5 belegt nur die Galerie (Augenschein).
  Ein Szenario kostet ~2 min je Gate – erst, wenn das Facelift Skalierungsfehler zeigt.

**Was sich mit B3.2/B3.3 sichtbar änderte** (Regeln aus ADR 0033, keine neuen Werte):
Dialog-Radius 26 → 28; Feld und Menü-Hervorhebung Radius 10 → 12, die Hervorhebung 4 statt 6
eingerückt (konzentrisch); Alt+Tab konzentrisch (Fläche 28, Kachel 16 im Abstand 12,
Vorschaubild 12); Fehlertext „Gefahr“ statt Apples Rot; Kürzel und Platzhalter in Tinte 2;
Dialogtitel 600 statt 700; Fenstertitel in der Tinte der Palette (#1d1d1d / #f2f2f2 statt
#1a1a1a / Weiß); dunkles Feld Weiß 8 % statt 9 % (der Kontrast-Test).

**Der Weg bis zum Facelift (Besitzer, 29.11.):** Beize wird erst fertig gebaut, dann einmal von
Grund auf gestaltet.
- **Erst das Grundgerüst** – alles, worauf das Design später steht:
  - B3.2/B3.3 nur noch technisch: Menüs, Dialog, Feld, Alt+Tab, Pillen, Fenster, Titelleiste
    und Menüleiste aus `tokens` statt eigener Zahlen, damit das Facelift Werte an einer Stelle
    ändert. Keine Wertefeinarbeit mehr (die offenen Gutachten-Werte unten wandern ins
    Facelift).
  - B4, soweit es Verhalten ist (Ausblenden als Zustand, Dock-Klick, polkit-Text).
  - Phase C ohne eigene Oberfläche: C0 Skalierung je Bildschirm (Voraussetzung, um im Facelift
    HD, 1440p und 4K zu prüfen), Ton, Apps installieren, Updates.
- **Dann das Facelift (Phase D):** Der Auftrag steht fertig in `docs/facelift.md`. Der
  Besitzer startet einen neuen Chat auf hoher Stufe mit einem Satz.
  - Der Agent hat Freiheit über alles, prüft in HD, 1440p und 4K und löst das Vollbild.
  - Er entscheidet selbst, ob Sperrbildschirm, Mitteilungen (C1) und alles andere mit eigener
    Oberfläche gleich mitkommen.
  - Abgenommene Entscheidungen schützt die Reihenfolge Bestandsaufnahme → Entwurf → Gegenprobe.
  - Ein Commit je Bereich: So lässt sich ein einzelner Bereich zurückholen.
  - Das Urteil des Besitzers gilt je Element und dämpft nie den Ehrgeiz.

**Einrasten neu (3c61fa9, e14c249, dd6ec7c; auf Hardware abgenommen in 0.5.134):**
- Der Besitzer sah auf 0.5.133, wie die Titelleiste beim Einrasten wuchs und überblendete:
  altes und neues Bild wurden auf den animierten Rahmen gestreckt.
- Jetzt federt nur der Rahmen und wirft seinen eigenen Schatten. Das Fenster steht ab dem Commit
  in neuer Größe, auf den Rahmen zugeschnitten. Wo der Rahmen noch größer ist, laufen Leiste und
  Hintergrund bis zu seinem Rand weiter (`reshape::extended`, ab der Ausdehnung der Ecken
  `corners::corner`, vom Rahmen des Fensters, nicht seinem Bild) – wie macOS, das Leiste und
  Inhalt beim Rahmen-Animieren nie skaliert.
- Beim Maximieren bleibt das Fenster rund und mit Schatten. Über die letzten Pixel (so weit die
  Ecken reichen) werden Ecken und Schatten kleiner, ohne Sprung bis eckig.
- Gutachten 28.11. eingearbeitet. Offen: Apps mit eigenem Schatten (GTK, Chromium) auf Hardware
  ansehen, sobald Beize solche Apps hat.

**Vom Besitzer auf Hardware (28.11.):** Das neue Glas gefällt (Kontrollzentrum, Dock-Glas,
Haarlinie, dunkle Menüs, Dock-Menü an der Kante). B3.1 ist damit abgenommen, B3.2 baut darauf auf.

**Offen fürs Facelift (Gutachten und Funde aus B3.2/B3.3):**
- Dialog-Werte: Ränder 20 statt 12, Knopf 35 statt 32, Text bei 28 (dann ist auch der Dialog
  konzentrisch).
- Menüzeilen 30 statt 28.
- Alt+Tab-Auswahl „Fläche gewählt“; die Pillen der Leiste „Fläche gewählt“ (ADR 0033 §6; heute
  die vom Besitzer gewählten Werte, `tokens::Bar`).
- Platzhalter im dunklen Feld: Tinte 2 hält im schwersten Fall (dunkles Glas über Weiß) nur
  2 : 1 (`tokens.rs`, Test); vorher ~2,5 : 1, im Hellen ~1,7 → jetzt ~6 : 1.
- Die Ampelfarben der Titelleiste stehen in `titlebar.rs` (zum `Look` gehörig, nicht in
  `tokens`).
- Zur Entscheidung des Besitzers: die Tinte der transparenten Menüleiste (weiß auf hellem
  Hintergrund 2,3 : 1, Regel aus ADR 0028 §3, bewusst wie macOS).

Grundlage: Bestandsaufnahme vom 28.11. mit 28 Bildschirmfotos aller Zustände (hell und dunkel)
sowie den Gutachten von `beize-design-auditor` (Werte, Material, Abläufe) und `beize-reviewer`
(Render-Pfad, Struktur, Tests). Die Reihenfolge folgt einer Regel: **erst das, worauf alles
Spätere steht, dann die Formensprache, dann die Systeme, die sie brauchen.** Nach jeder Stufe
läuft Beize (`bz gate` grün). Erledigte Stufen werden hier gelöscht.

### Phase A: Fundament (unsichtbar, macht alles Spätere billiger)

- **A1 GPU-Speicher:** erledigt. Freigeben nach dem Commit, Sub-Allokator, Mesa-Patch für
  asynchrones Lösen; ein Pool erübrigt sich (Auswertung 0.5.133 oben).
- **A2 Struktur:** erledigt (28.11.). Compositor `render/`, `animation/`, `state/`, `windows/`;
  Beize UI `app/`; die Shell `struct Shell` mit `turn()` (eine Methode je Quelle), `bar.rs`,
  `menus.rs`; die Aufräumliste. Der allgemeine Weg „eine Fläche geht mit ihrem Bild“ kommt mit
  den Mitteilungen (C1), wenn es die sechste Art gibt – vorher wäre es eine Abstraktion ohne
  Anlass.
- **A3 Tests schneller und als Galerie.**
  - Ein Journal-Leser auf dem Host, der einmal folgt, statt ~260 Abfragen, die je 200 ms das
    ganze Journal neu lesen.
  - Erledigt 2.12.: positive Marken statt geratener Pausen – der Compositor sagt „menu
    shown“ (erstes Bild eines Menüs, auch nach dem Umsetzen), „panel shown <ns>“, „destroyed
    <app>“; der Smoke wartet darauf und auf „dialog appeared“, „opened“, „switcher chose“.
    Pausen zwischen Klick und Tasten entfallen (der Compositor nimmt Eingaben der Reihe
    nach); Pausen, die nur „passiert nicht“ zeigen, bleiben, so kommentiert. Übrig sind
    Pausen vor Bildschirmfotos (Bild beruhigen) – sie können nichts falsch rot machen.
  - Erledigt 28.11.: der Desktop in zwei Szenarien (`desktop`, `desktop-menus`), `bz gate`
    324 → 229 s. Ein dritter Teil lohnt erst mit dem Journal-Leser (jeder Teil zahlt ~50 s Start).
  - Erledigt 28.11.: die **Galerie** (`bz smoke --only gallery`, ~2 min): 24 Bilder, 12 Zustände
    hell und dunkel, in `build/gallery/`; der Beleg des Gutachters für jede Design-Stufe. Mit
    neuen Zuständen (Mitteilungen, Snap-Vorschau, Beize UI) wächst sie mit.
  - Bauen: `cargo --timings` messen, dann gemeinsames Target je gleiche Features, lld.
- **A4 entfällt als eigener Schritt** (28.11.): Das Token-Modul `beize-draw::tokens` entsteht mit
  ADR 0033 gleich mit den neuen Werten; jede B3-Stufe zieht ihren Bereich darauf um. Pixelgleich
  vorab hieße, 17 Abstände und drei Schwarz-Tinten einzeln zu benennen und in B umzubenennen.

**Phase A abgeschlossen** bis auf Arbeit für nebenher: Journal-Leser und Ereignis-Marken (A3),
`cargo --timings`.

### Phase B: Formensprache

- **B1 erledigt (28.11.):** `docs/adr/0033-formensprache.md` – 4-px-Raster, Radien 28/16/12 nach
  „außen = innen + Abstand“, Kapseln 32, Text ab 20; 15/13 px, Gewichte 400/500/600; Farben als
  Tokens (Akzent #0064d2); Beize-Glas in drei Dichten; zwei Höhen; Kontrast-Unit-Test in
  linearem Licht über dem schwersten Hintergrund.
- **B2 entfallen (28.11.):** Die zwei Wertesätze (ohne/mit Referenzen) wurden nie gewählt.
  - Der erste Anlauf von B3.1 gefiel dem Besitzer nicht („hingerotzt“: Kontrollzentrum als eine
    große Fläche, Dock 84/R28). Damit erübrigten sich die Sätze.
  - Gebaut wurde stattdessen das abgenommene Layout auf dem neuen System (31993f1).
  - Es gibt einen Satz Tokens, keine Unterordner in `build/gallery/`.
  - Die Bilder in `D:\beize-ref\` bleiben Anregung, keine Vorlage: Aufnehmen, was zu einem
    Desktop für Maus und Tastatur passt.
- **B3 Umbau in Stufen.** Die Hardware-Abnahme läuft gebündelt mit 0.5.135.
  1. **Material: erledigt**, auf Hardware abgenommen (0.5.133, 28.11.). `beize-draw::tokens` mit
     Kontrast-Test (Compile-Zeit-Prüfung für Raster und Radien); `beize_glass_v1` mit Dichten
     und Schattenhöhen (`floating`, `resting`); flüssiges Glas, Grundglas, Rauch und Gauß-Pässe
     entfernt; Kontrollzentrum und Dock im abgenommenen Layout auf Beize-Glas, Haarlinie,
     Menüleiste über Vollbild dicht. Smoke `control_center_glass`.
  2. **Erledigt (8bead68), technisch:** Menüs, Dialog, Feld, Alt+Tab, Pillen auf `tokens`.
  3. **Erledigt (8bead68), technisch:** Fenster, Titelleiste, Menüleiste auf `tokens`. Die
     Menüleiste über Vollbild liegt seit B3.1 auf dichtem Glas, Tinte nach Erscheinungsbild.
  4. **Erledigt:** parley 0.13, skrifa 0.49, resvg 0.50, xkbcommon 0.9 (Dependabot #45);
     `Layout::align` entfällt (parley richtet beim Umbruch aus). Die Gewichte der Menüleiste
     aus `tokens` (App-Name 600 statt 700).
- **B4 Abläufe: erledigt (29.11.),** je mit Smoke und Gegenprobe:
  - Menüwechsel entlang der Leiste setzt das Popup um statt zu schließen (9cf9036, ADR 0032);
  - „Ausblenden“ ist ein eigener Zustand des Compositors (`hide_app`, `hidden`), ohne Trichter;
    die App kommt ganz zurück; „Alle einblenden“ holt nur Ausgeblendetes (abbeae6, ADR 0028);
  - Dock-Klick wie macOS und GNOME: gezeigte Fenster nach vorn, ein minimiertes nur, wenn
    keins gezeigt ist. Die geplante „GNOME-Regel“ (minimiert holen) war falsch belegt
    (Gutachten; `shell_app_compare_windows`, Mutter `window.c:1806`), zurückgenommen;
  - „Minimized“ in der Kürzelspalte statt der Raute (abbeae6);
  - Terminal-Titel = Ordner der Shell aus `/proc/<shell>/cwd` (296fc5b);
  - run0-Dialog: „Terminal wants to run a command as administrator.“ (a92cd7a, ADR 0031).
  - **Auf Hardware ansehen** (Hinweis an den Besitzer mit dem nächsten Messbau): Menüwechsel
    mit Pfeilen, Ausblenden/Dock, Titel.

### Phase C: Systeme, je mit eigenem ADR, auf A und B

0. **Skalierung je Bildschirm** (Besitzer 28.11.: in HD groß, auf 1440p wie heute, auf 4K
   kleiner): ADR 0034, **fertig** (oben).
   Vorbild Mutter/KWin/niri: Skalierung je Ausgang nach physischer Größe und Abstand
   (EDID-mm → ppi), gebrochen über `wp_fractional_scale_v1` + `wp_viewporter`; Beize UI zeichnet
   in logischen Punkten. Eigenes ADR, vor den Einstellungen (dort wählbar). Die Tokens sind dafür
   schon logische Größen.

1. **Mitteilungen:** Server `org.freedesktop.Notifications` in der Shell (wie GNOME Shell und
   plasmashell), auf Beize-Glas, mit dem allgemeinen Bildweg aus A2.
2. **Ton:** erst PipeWire (#17, es gibt noch kein Rezept), dann Systemklänge in der Shell.
3. **Apps installieren:**
   - `wp_security_context_v1` (Flatpak, Mutter, KWin, niri) vor der cgroup-Erkennung in einem
     Modul „Client-Identität“;
   - xdg-desktop-portal mit Beize-Backend;
   - Bundle-Format: Zeitpunkt und Wahl Flatpak oder eigenes beim Besitzer.
4. **Updates übers Internet** (ADR 0020, #15): zuerst das Zurück-ADR; die Frage erscheint als
   Mitteilung.

**Nebenher, in Wartezeiten auf Hardware:** systemd-Entwürfe (`docs/upstream.md`) kompilieren,
logind v2 mit TEST-35, danach trägt Beize die gesendete Fassung.

**Der Besitzer parallel:**
1. Upstream senden (`docs/upstream.md`).
2. Bilder sammeln, die ihm gefallen (smart, Li Auto, Apps, Fotos), in `D:\beize-ref\`. Sie
   fließen ins ADR.
3. Hardware-Abnahmen je B3-Stufe, gebündelt.
4. Später den Zeitpunkt für Apps installieren wählen.

## Offen, mit Ort

- **logind:** `session_stop()` wählt das Display neu und speichert nur die gehende Sitzung, nicht
  die neue (`logind-session.c` ~1033, systemd main) – derselbe Fall wie Punkt 1 des Bot-Reviews
  von #44842; prüfen, ob es nach einem logind-Neustart falsch wird, dann upstream.
- **Dienste:** A7 TPM aus + SMBIOS-Kommandozeile → Recovery-Abfrage in verändertem Start
  (`beize-tpm/src/main.rs:83`; signierte Kommandozeile vergleichen); Keyring-Fehler zählt als
  „TPM entsperrt“ (`main.rs:149`); Recovery-Keys in beize-tpm als `String`; ein abgestürzter
  Compositor führt zurück in die angemeldete Konsole (vor dem Sperrbildschirm lösen).
- **Compositor:** Glas der Vorschau meldet sich als undurchsichtig, `take_shown` löst FIFO der
  Fenster dahinter (`backdrop.rs` `opaque_regions`). Popups eines Fensters liegen während des Trichters ungebogen am Ziel (`scene.rs` ~115).
- **Terminal:** Schrift-Verzeichnis je Zelle neu gelesen (`beize-draw/src/text.rs:183`).
- **NVK:** Tabelle im Shader las Unsinn (Index belegt im Bereich) – Treiberfehler erschlossen,
  Reproduzierer auf Hardware fehlt; Kommentare in `quad.frag`, `backdrop.frag`, `quad.vert`.
- **Tests:** Der Dialog-Test wartet 26 s (prüft polkits Timeout echt); alles Übrige in Plan A3.
- **VM / Smoke, je einmal:** #41 vCPU steht bis 21 s; 17.11. erster Start wartete auf
  `/dev/gpt-auto-root-luks` (`build/work/install-hang-02-smoke.log`); 16.11. Snap ohne Vorschau
  (VM überlastet); 18.11. Terminal zeigte nur „/r“ – der Smoke zählt jetzt die IRQ-1-Bytes
  (grün: 64 von 64), ein roter Lauf sagt, ob die Tasten den Gast erreichten. Bei Rot zuerst
  `build/work/logs/boot` ganz sichern.
- **Anmeldedialog:** Auswahl zwischen mehreren Admins per Menü fehlt (ADR 0031); der Cursor im
  Feld blinkt nicht. Im Smoke nicht abgedeckt: `CancelAuthentication` und die Warteschlange; das
  Klicken ins Terminal wartet fest 300 ms statt auf den Fokus.
- **Apps installieren:** Beize hat keinen Weg dafür; Voraussetzung für 1Password und jede
  Drittanbieter-App. Eigene Entscheidung mit ADR, Zeitpunkt beim Besitzer.
- **Issues:** `gh issue list` (M3-Plan: #14, #17, #34, #35).

## Beim Besitzer

- **Upstream senden:** die Liste mit Stand je Patch und Bericht ist `docs/upstream.md`.
- **Windows:** `nvlddmkm` 153 nach Messbauten zählen (`docs/hardware.md`); 0 seit 30.10. 22:23.
- **Entscheidungen, die nur hier stehen:** Menüleiste über Vollbild darf dunkel satter/hell
  blasser wirken; fremde App-Symbole behalten ihre Form; Apples Icons und „macOS-Look“-Sets
  tabu (VISION); Kontrollzentrum-Pille grau 34 %, Menüleiste weiß 12 %, Menü-Glas 80 %;
  Animationswerte von 0.5.131 (27.11., „viel besser“), Alt+Tab-Ring 0,1 s, Schließen 0,2 s (28.11.: „gut wie es war“).
