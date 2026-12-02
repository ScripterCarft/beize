# Upstream: eigene Fixes und Berichte

Was Beize an Upstream gibt, in welchem Stand. Die einzige Liste dafür; die Patch-READMEs
(`kernel/patches/`, `recipes/patches/`) sagen nur, was getragen wird und warum. Entwürfe liegen
in WSL `~/upstream/<name>/`; der Besitzer sendet (Kernel per b4: `~/upstream/EINREICHEN.md`;
systemd: Text schreibt er selbst, systemds KI-Regeln). Antworten landen in seinem Postfach –
lore.kernel.org und Patchwork sperren automatische Abrufe. Hier wird ersetzt, nicht angehängt.

Geprüft am **27.11.2026** gegen Linux 7.3.6 und Mainline (v7.4-rc4), systemd main 39c2bf5,
Smithay master 46643d2.

## Angenommen

| Was | Wo | Folge für Beize |
| --- | --- | --- |
| nouveau/gsp: nur an den Host geleitete GSP-Interrupts (`kernel/patches/0002`) | Mainline `54d3ff1b5ac0` (10.11., für 7.4), `Cc: stable` | Fällt mit dem ersten 7.3.x/7.4, der ihn hat (`bz` stoppt dann den Bau) |
| Smithay: importierte drm_syncobj-Timelines beim Drop freigeben | PR #2244, gemergt 29.10. | `[patch.crates-io]` auf unseren Fork fällt mit dem nächsten Smithay-Release (noch keins nach 0.7.0) |

## Gesendet, wartet

| Was | Wo, seit | Stand | Wir tragen es |
| --- | --- | --- | --- |
| nouveau/gsp: EDID-Blöcke 2/3 (MOT-Startbedingung) | Mail 21.10. (b4 `sent/20261021-nouveau-edid-segment-…`) | Nicht in Mainline/7.3.6 | `kernel/patches/0001` |
| mei: xHCI des 700er PCH-S nicht binden (5,5 s Start) | Mail 11.10. (`sent/20261011-mei-xhci-…`) | Nicht in char-misc (alle Zweige) | nein (#12) |
| USB: Strings ohne Gerätesperre (udev 1,7 s) | Mail 11.10., v2 (`sent/…usb-string-attrs…-v2`) | Nicht in usb (alle Zweige) | nein (#12) |
| systemd logind: Display neu wählen bei SetType/SetClass | PR [#44842](https://github.com/systemd/systemd/pull/44842), 16.11. | **Label `reviewed/needs-rework`**: Review-Bot, 3 Vorschläge + 1 Nit offen, unbeantwortet (unten) | `recipes/patches/systemd/0001` |
| ntpd-rs: Spawner wiederholt offline jede Sekunde | Issue [#2539](https://github.com/pendulum-project/ntpd-rs/issues/2539), 10.10. | offen, keine Antwort | `[cargo.update]` in `recipes/ntpd-rs.toml` bleibt |

**#44842 – was die Nacharbeit braucht** (Bot-Review zu a635fab653, `logind-session.c`):
1. Z. 1286: wird `s` als Display herabgestuft und gewinnt eine dritte Sitzung, muss auch die neue
   Display-Sitzung gespeichert werden (`IS_DISPLAY=1`), sonst stellt `session_load()` keins her.
2. Z. 1298: beim Abbau (`manager_free()` → `session_free()` → `session_drop_controller()`) keine
   Neuwahl, sonst stehen nach einem Neustart zwei `IS_DISPLAY=1`.
3. Z. 1310: Test fehlt – TEST-35: zweite Sitzung, `SetClass user` als root, dann
   `loginctl show-user -P Display` und die Statusdateien.
4. Nit Z. 1288: `session_save(s)` vor `user_save()` und dem Display-Signal.
Die roten Fedora-rawhide-rpm-Builds sind nicht mehr zu klären (Copr-Logs abgelaufen); andere
PRs vom selben Tag waren grün – der nächste Push zeigt es. **v2 liegt bereit** in
`~/upstream/systemd-logind-display/v2/` (Basis: systemd main 39c2bf5): Neuwahl nur in den
D-Bus-Methoden `SetType`/`SetClass` (nicht in `session_drop_controller()`, also nicht beim
Abbau – Punkt 2), speichert alte und neue Display-Sitzung vor `user_save()` (Punkte 1 und 4).
Offen vor dem Push: kompilieren, Test (Punkt 3: TEST-35, zwei Sitzungen, `loginctl show-user -P
Display` und die Statusdateien), Beizes `recipes/patches/systemd/0001` auf die gesendete
Fassung bringen.

## Fertig, noch nicht gesendet

| Was | Entwurf | Vor dem Senden |
| --- | --- | --- |
| Mesa NVK: VAs beim Freigeben asynchron lösen (`nvkmd_nouveau_va_free`) | `mesa-nvk-async-unmap/out/0001-…patch` (Zweig `nvk-async-unmap` auf main 7f6d869; wir tragen ihn: `recipes/patches/mesa/0001`) | Als Merge Request auf gitlab.freedesktop.org (mesa/mesa, Label `NVK`); vorher auf Hardware belegen: `freed N GPU objects` im Journal unter 1 ms, keine Fehler `vm_bind failed`, kein GPU-Fehler im Kernel-Log (Messbau 0.5.134) |
| PipeWire bluez5: kein Fehler, wenn UPower nicht läuft (`upower.c`) | `pipewire-upower-absent/out/0001-…patch` (Zweig `upower-absent` auf master; wir tragen ihn: `recipes/patches/pipewire/0001`) | Als Merge Request auf gitlab.freedesktop.org (pipewire/pipewire); belegt im Smoke `sound` (ohne Patch die Warnung, mit ihm keine) |
| PipeWire bluez5: keine Warnung, solange bluetoothd nicht läuft (`bluez5-dbus.c`) | `pipewire-bluez-absent/out/0001-…patch` (Zweig `bluez-absent` auf master b7779e8; wir tragen ihn: `recipes/patches/pipewire/0002`) | Als Merge Request (pipewire/pipewire); belegt im Smoke `sound` (ohne Patch die Warnung, mit ihm keine) |
| PipeWire bluez5 MIDI: „AlreadyExists“ heißt registriert (`midi-enum.c`, `midi-server.c`) | `pipewire-midi-registered/out/0001-…patch` (Zweig `midi-already-registered` auf master b7779e8; wir tragen ihn: `recipes/patches/pipewire/0003`) | Als Merge Request; belegt im Smoke `sound` (ohne Patch je Adapter ein Fehler) |
| PipeWire: `pipewire-pulse.socket` mit `DirectoryMode=0700` | `pipewire-pulse-socket/out/0001-…patch` (Zweig `pulse-socket-private` auf master b7779e8; wir tragen ihn: `recipes/patches/pipewire/0004`) | Als Merge Request; belegt im Smoke `sound` (ohne Patch erreicht die Shell in ihrer Sandbox den Server nicht) |
| PipeWire pulse-server: keine Warnung für ein Gerät, das noch nicht bereit ist (`fill_sink_info`, `fill_source_info`; auf master 5eda524 noch `pw_log_warn`) | `pipewire-pulse-not-ready/out/0001-…patch` (Zweig `pulse-not-ready-debug` auf 1.6.12; wir tragen ihn: `recipes/patches/pipewire/0005`) | Als Merge Request (pipewire/pipewire). Belegt am Quelltext: ein Pulse-Client, der alle Senken listet, während ein neuer Bluetooth-Knoten aushandelt, trifft ihn (Smoke `sound` unter Last, 2.12.); eine Gegenprobe gibt es nur unter Last, das Rennen ist nicht steuerbar |
| BlueZ adapter: kein Fehler beim Ausschalten ohne Adv Monitor Manager (`adapter.c`) | `bluez-power-off/out/0001-…patch` (Zweig `power-off-quiet` auf master eecfd95; wir tragen ihn: `recipes/patches/bluez/0001`) | An linux-bluetooth@vger.kernel.org (`git send-email`); belegt im Smoke `sound` (ohne Patch der Fehler beim Ausschalten) |
| BlueZ profile: kein Fehler, wenn die Verbindung eines externen Profils auflegt (`profile.c`) | `bluez-power-off/out/0002-…patch` (selber Zweig; wir tragen ihn: `recipes/patches/bluez/0002`) | Mit 0001 als Serie an linux-bluetooth; belegt im Smoke `sound` (ohne Patch je Freisprech-Verbindung ein Fehler) |
| Kernel Bluetooth/MGMT: Add Device bei ausgeschaltetem Controller gelingt (`add_device` mit `hci_cmd_sync_submit` wie Add UUID; Fixes d883a4669a1d) – sonst je gekoppeltem LE-Gerät „Failed to add device … (0x03)“, wenn Bluetooth aus startet (BlueZ-Issue [#2879](https://github.com/bluez/bluez/issues/2879), dort als BlueZ-Fehler gemeldet) | `kernel-mgmt-add-device/out/0001-…patch` (Zweig `mgmt-add-device-powered-off` in `~/upstream/kernel` auf v7.3-rc7, checkpatch sauber; wir tragen ihn: `kernel/patches/0003`) | An linux-bluetooth@vger.kernel.org (Luiz von Dentz, Marcel Holtmann), Cc stable; im Issue #2879 auf den Patch verweisen. Belegt im Smoke `sound` nach dem Neustart mit Bluetooth aus (ohne Patch die Zeile je Gerät) |
| GLib GDBus: Proxys aus `InterfacesAdded` mit Ziel, auch kurz nach einem Eigentümerwechsel (`gdbusobjectmanagerclient.c`) | `glib-omc/out/0001-…patch` (Zweig `interfaces-added-owner` auf main ead7a47; wir tragen ihn: `recipes/patches/glib/0001`) | Als Merge Request auf gitlab.gnome.org (GNOME/glib); vorher einen Test in `gio/tests/gdbus-object-manager.c` ergänzen (Dienst, der direkt nach dem Namen `InterfacesAdded` sendet); belegt im Smoke `sound` |
| systemd: kein Timeout, solange polkit fragt (PID 1 und run0), für Issue [#44507](https://github.com/systemd/systemd/issues/44507) | `systemd-run0-timeout/` (wir tragen ihn: `recipes/patches/systemd/0002`) | Fassung für main liegt bereit: `systemd-run0-timeout/main/` (main startet run0 über ptybrokerd, dessen Varlink-Aufruf 45 s wartete; jetzt auch ohne Timeout, wie resolvectl/journalctl es halten). Offen: kompilieren, im Beize-Smoke prüfen, sobald Beize systemd mit ptybroker hat |
| systemd veritysetup-generator: `usrhash=`-Gerät wartet 90 s nach Fehlschlag | `systemd-veritysetup-cmdline-device/` (Patch + Issue) | Passt auf main; #44880 (18.11.) hat den Generator geändert, Verhalten neu belegen |
| systemd gpt-auto: verschlüsseltes Root scheitert nach 90 s an der Passwortabfrage | `systemd-gpt-auto-timeout/ISSUE.md` | gegen main neu belegen |
| systemd 99-systemd.rules: verity-Gerät mit kaputten Daten wird nie „ready“ | `systemd-verity-not-ready/ISSUE.md` | gegen main neu belegen |
| systemd run0 verliert die letzte Ausgabe (`ptyfwd.c` `drained()`) | `systemd-ptyfwd-drain/ERKLAERUNG.md` | ptyfwd und run0 auf main stark umgebaut (ptybroker, 20.–23.11.): erst prüfen, ob es dort noch auftritt |
| sbsigntools: `sbvarsign` datiert Signaturen einen Monat zu früh | `sbsigntools-month-patch/` | an die Liste sbsigntools (James Bottomley) |
| Smithay: 4 Berichte (drm-master-Warnung unter logind, Mode-Blob 0, Cursor-Hotspot virtueller Treiber, Blob-Warnung auf abgeschaltetem CRTC) | `smithay/ISSUES.md` | Alle vier noch in master 46643d2; als Issues einreichen |
