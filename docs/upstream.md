# Upstream: eigene Fixes und Berichte

Was Beize an Upstream gibt, in welchem Stand. Die einzige Liste dafür; die Patch-READMEs
(`kernel/patches/`, `recipes/patches/`) sagen nur, was getragen wird und warum. Entwürfe liegen
in WSL `~/upstream/vorgaenge/<name>/`, die Quellen mit unseren Zweigen in `~/upstream/quellen/`; der Besitzer sendet (Kernel per b4: `~/upstream/EINREICHEN.md`;
systemd: Text schreibt er selbst, systemds KI-Regeln). Antworten: lore.kernel.org-Suche geht per
POST mit Betreff (`?x=m&t=1&q=s:"…"`, Ergebnis mbox.gz), ganze Threads mit `b4 mbox <Message-ID>`;
GitHub über das `gh` von Windows (`-R <repo>`). Hier wird ersetzt, nicht angehängt.

Antworten: nur auf Fragen, sonst frühestens nach 4–6 Wochen höflich nachfragen, mit Betreff und
lore-Link; kein Dank, nichts an Bots oder Stable-Rundmails. Messdaten statt Meinung, die Entscheidung
bleibt beim Maintainer. Vor einem Bericht prüfen, ob unser eigener Bau die Ursache ist.

Antworten geprüft am **10.12.2026**; Quelltext-Stand vom 27.11. (Linux 7.3.6, Mainline v7.4-rc4,
systemd main 39c2bf5, Smithay master 46643d2).

## Angenommen

| Was | Wo | Folge für Beize |
| --- | --- | --- |
| nouveau/gsp: nur an den Host geleitete GSP-Interrupts | Mainline `54d3ff1b5ac0` (für 7.4); in 7.3.8 und 6.18.67, 6.12.122-rc1 (10.12.) | erledigt: Beize hat 7.3.8, unser Patch ist weg |
| Smithay: importierte drm_syncobj-Timelines beim Drop freigeben | PR #2244, gemergt 29.10. | `[patch.crates-io]` auf unseren Fork fällt mit dem nächsten Smithay-Release (noch keins nach 0.7.0) |

## Gesendet, wartet

| Was | Wo, seit | Stand | Wir tragen es |
| --- | --- | --- | --- |
| nouveau/gsp: EDID-Blöcke 2/3 (MOT-Startbedingung) | Mail 21.10. (b4 `sent/20261021-nouveau-edid-segment-…`), Nachfrage 5.12. | **Dave Airlie (7.12.)** fragt, ob `06bb2e5c71e9` („drm/dp: keep MOT set between messages when no_zero_sized is set“, Mainline für 7.4, Stable-Queue 7.3.8) unseren Patch überflüssig macht. Allein nicht: nouveau setzt `no_zero_sized` nur ab GB202 (`nouveau_connector_create()`, auch drm-misc-next/-fixes 7.12.). Zusammen mit Daves eigenem, noch nicht gemergtem „nouveau/connector: set no zero sized all displayport on nouveau“ (27.8.) sollte es reichen; so beantwortet am 11.12., **zugesagt und offen:** Test auf der 3070 Ti: 7.3.8 + Daves Einzeiler, ohne `0001` | `kernel/patches/0001` |
| mei: xHCI des 700er PCH-S nicht binden (5,5 s Start) | Mail 11.10. (`sent/20261011-mei-xhci-…`) | Intel revertet stattdessen die falsche ID (Revert v2, 11.10., `20261011-remove_adl_lp-v2-…@intel.com`), in keinem Zweig. Unsere Nachfrage (5.12.) ohne Zitat: Greg „I see no context“; Alexander Usyskin hat übernommen und Greg gefragt, ob er neu senden soll (6.12.). Nichts mehr von uns. Beize: `INTEL_MEI_ME=m`, nicht betroffen | nein (#12) |
| USB: Strings ohne Gerätesperre (udev 1,7 s) | Mail 11.10., v2 (`sent/…usb-string-attrs…-v2`) | **Greg KH lehnt v2 ab (3.12.)**, Punkte unten; beantwortet 5.12. mit Messdaten, seitdem still (10.12.) | nein (#12) |
| systemd logind: Display neu wählen bei SetType/SetClass | PR [#44842](https://github.com/systemd/systemd/pull/44842), 16.11. | Labels `ci-fails/needs-rework`, `good-to-merge/with-minor-suggestions`; **v3 gesendet 11.12.** (unten), wartet auf CI und Review | `recipes/patches/systemd/0001` |
| ntpd-rs: Spawner wiederholt offline jede Sekunde | Issue [#2539](https://github.com/trifectatechfoundation/statime/issues/2539) (Repo umgezogen), 10.10. | offen; kein Maintainer, aber ein zweiter Nutzer bestätigt (16.11.); unser PR-Angebot (23.10.) unbeantwortet. main (2.0-alpha) hat den Backoff (1 s → 10 min, Reset nach Erfolg); das steht seit dem 5.12. als Kommentar im Issue, Backport angeboten; nichts mehr von uns | `[cargo.update]` in `recipes/ntpd-rs.toml` bleibt |

**USB-Strings – Gregs Antwort (3.12., `<2026120355-dropkick-owl-c480@gregkh>`)** und was der
Quelltext (usb-next 90d6263e867) dazu sagt:
1. „seconds? USB isn't that slow“ / „qemu is fake“: Die 1,7 s sind auf echter Hardware gemessen
   (Z790), stehen aber nach QEMU-Zahlen im Text. Pro Port gilt: Entprellen mindestens 100 ms
   (`HUB_DEBOUNCE_STABLE`), bis 2 s; `hub_event()` hält die Hub-Sperre über alle Ports
   (hub.c 5928–6021).
2. „They can still change“: Im Kernel nicht: geschrieben nur in `usb_enumerate_device()`
   (hub.c 2549–2552, vor `device_add()` 2710), freigegeben nur in `usb_release_dev()`
   (usb.c 498–500). Eine Firmware mit neuen Strings zeigt sie erst als neues Gerät.
3. „What happens if the device goes away?“: Ein `show()` läuft unter kernfs-Aktivreferenz,
   `device_del()` wartet darauf; freigegeben wird erst beim Release.
4. „the sleep in usb_lock_device()“: Gibt es nicht, das ist `device_lock()` (usb.h 782); das
   `msleep` steckt in `usb_lock_device_for_reset()`.
5. „don't read all of the strings from userspace“ / „read them when asked for“: Er will den
   Weg nicht. Die Alternative liegt bei udev (`usb_id`), nicht im Kernel.

**#44842 – v3, gesendet 11.12.** (Commit b004f7fde8, `logind-reelect-display-v3` in `quellen/systemd`,
im Fork als `logind-reelect-display`): neu gewählt wird jetzt auch nach ReleaseControl und bei
verschwundenem Controller, SetType ist getestet, der Test startet den Service-Manager über Linger.
Lokal wie systemds CI geprüft (`sudo mkosi`, Debian stable, `mkosi/mkosi.local.conf`): 2216
Unit-Tests, TEST-35 in nspawn und VM (`TEST_PREFER_QEMU=1`), Gegenprobe ohne C-Fix rot, clang-tidy
und ShellCheck sauber. Poettering (11.12.): nach jeder neuen Fassung die erledigten Anmerkungen als „Resolved“
markieren, das macht der Besitzer – Claude erinnert daran mit der Fassung; alle drei offenen sind mit v3 erledigt. Beize trägt den C-Teil auf 262.2 als `recipes/patches/systemd/0001`.

## Fertig, noch nicht gesendet

| Was | Entwurf | Vor dem Senden |
| --- | --- | --- |
| Mesa NVK: VAs beim Freigeben asynchron lösen (`nvkmd_nouveau_va_free`) | `mesa-nvk-async-unmap/0001-…patch` (Zweig `nvk-async-unmap` auf main 7f6d869; wir tragen ihn: `recipes/patches/mesa/0001`) | Als Merge Request auf gitlab.freedesktop.org (mesa/mesa, Label `NVK`); vorher auf Hardware belegen: `freed N GPU objects` im Journal unter 1 ms, keine Fehler `vm_bind failed`, kein GPU-Fehler im Kernel-Log (Messbau 0.5.134) |
| Kernel Bluetooth: der über MGMT gesetzte BR/EDR Link Supervision Timeout (`def_br_lsto`, BlueZ `LinkSupervisionTimeout`) erreicht den Controller, wenn wir die Verbindung führen (nach Connect Complete und nach einem Rollenwechsel; nur mit gesetztem Wert und unterstütztem Befehl) – heute gespeichert, aber nie gesendet; AirPods außer Reichweite blieben bis zu 46 s verbunden (0.5.137) | `kernel/patches/0005` (Zweig `bt-lsto` in `~/upstream/bt-lsto` auf bluetooth-next 683a8aa, checkpatch sauber) | Als **Antwort in Chen Zhangs Thread** „[PATCH v4] Bluetooth: hci_event: Add HCI_Write_Link_Supervision_Timeout …“ (8.8.2026, ohne Antwort der Maintainer; er setzt fest 5 s, ohne Prüfung des Befehls und ohne Rollenwechsel), Chen in Cc: unser Ansatz lässt den Wert bei BlueZ. Vorher: BlueZ' `mgmt-tester`/`l2cap-tester` mit dem Patch, ein neuer Testfall in `mgmt-tester`, Messung vom Messbau (btmon) |
| BlueZ emulator: btdev kennt Read/Write Link Supervision Timeout | `recipes/patches/bluez/0003` (Zweig `btdev-lsto` in `~/upstream/quellen/bluez` auf 5.88) | Zusammen mit dem Testfall in `mgmt-tester` an linux-bluetooth (BlueZ-Präfix) |
| PipeWire bluez5: kein Fehler, wenn UPower nicht läuft (`upower.c`) | `pipewire-upower-absent/0001-…patch` (Zweig `upower-absent` auf master; wir tragen ihn: `recipes/patches/pipewire/0001`) | Als Merge Request auf gitlab.freedesktop.org (pipewire/pipewire); belegt im Smoke `sound` (ohne Patch die Warnung, mit ihm keine) |
| PipeWire bluez5: keine Warnung, solange bluetoothd nicht läuft (`bluez5-dbus.c`) | `pipewire-bluez-absent/0001-…patch` (Zweig `bluez-absent` auf master b7779e8; wir tragen ihn: `recipes/patches/pipewire/0002`) | Als Merge Request (pipewire/pipewire); belegt im Smoke `sound` (ohne Patch die Warnung, mit ihm keine) |
| PipeWire bluez5 MIDI: „AlreadyExists“ heißt registriert (`midi-enum.c`, `midi-server.c`) | `pipewire-midi-registered/0001-…patch` (Zweig `midi-already-registered` auf master b7779e8; wir tragen ihn: `recipes/patches/pipewire/0003`) | Als Merge Request; belegt im Smoke `sound` (ohne Patch je Adapter ein Fehler) |
| PipeWire: `pipewire-pulse.socket` mit `DirectoryMode=0700` | `pipewire-pulse-socket/0001-…patch` (Zweig `pulse-socket-private` auf master b7779e8; wir tragen ihn: `recipes/patches/pipewire/0004`) | Als Merge Request; belegt im Smoke `sound` (ohne Patch erreicht die Shell in ihrer Sandbox den Server nicht) |
| PipeWire pulse-server: keine Warnung für ein Gerät, das noch nicht bereit ist (`fill_sink_info`, `fill_source_info`; auf master 5eda524 noch `pw_log_warn`) | `pipewire-pulse-not-ready/0001-…patch` (Zweig `pulse-not-ready-debug` auf 1.6.12; wir tragen ihn: `recipes/patches/pipewire/0005`) | Als Merge Request (pipewire/pipewire). Belegt am Quelltext: ein Pulse-Client, der alle Senken listet, während ein neuer Bluetooth-Knoten aushandelt, trifft ihn (Smoke `sound` unter Last, 2.12.); eine Gegenprobe gibt es nur unter Last, das Rennen ist nicht steuerbar |
| BlueZ adapter: kein Fehler beim Ausschalten ohne Adv Monitor Manager (`adapter.c`) | `bluez-power-off/0001-…patch` (Zweig `power-off-quiet` auf master eecfd95; wir tragen ihn: `recipes/patches/bluez/0001`) | An linux-bluetooth@vger.kernel.org (`git send-email`); belegt im Smoke `sound` (ohne Patch der Fehler beim Ausschalten) |
| BlueZ profile: kein Fehler, wenn die Verbindung eines externen Profils auflegt (`profile.c`) | `bluez-power-off/0002-…patch` (selber Zweig; wir tragen ihn: `recipes/patches/bluez/0002`) | Mit 0001 als Serie an linux-bluetooth; belegt im Smoke `sound` (ohne Patch je Freisprech-Verbindung ein Fehler) |
| Kernel Bluetooth/MGMT: Add Device bei ausgeschaltetem Controller gelingt (`add_device` mit `hci_cmd_sync_submit` wie Add UUID; Fixes d883a4669a1d) – sonst je gekoppeltem LE-Gerät „Failed to add device … (0x03)“, wenn Bluetooth aus startet (BlueZ-Issue [#2879](https://github.com/bluez/bluez/issues/2879), dort als BlueZ-Fehler gemeldet) | `kernel-mgmt-add-device/0001-…patch` (Zweig `mgmt-add-device-powered-off` in `~/upstream/quellen/linux` auf v7.3-rc7, checkpatch sauber; wir tragen ihn: `kernel/patches/0003`) | An linux-bluetooth@vger.kernel.org (Luiz von Dentz, Marcel Holtmann), Cc stable; im Issue #2879 auf den Patch verweisen. Belegt im Smoke `sound` nach dem Neustart mit Bluetooth aus (ohne Patch die Zeile je Gerät) |
| nouveau: der DP-AUX-Kanal bekommt seinen Anschluss als Eltern-Gerät (`nouveau_connector_create` nimmt `connector->kdev`, das es erst ab `drm_sysfs_connector_add` gibt; der I²C-Bus lag so außerhalb von Karte und Anschluss) | `nouveau-aux-parent/0001-…patch` (Zweig `nouveau-aux-parent` in `~/upstream/quellen/linux`; wir tragen ihn: `kernel/patches/0004`) | An dri-devel und nouveau (Lyude Paul, Danilo Krummrich). `Signed-off-by` setzt der Besitzer (`git commit --amend -s`), sonst checkpatch sauber; `Fixes:` noch bestimmen. Am Quelltext belegt, vorher im Messbau prüfen |
| GLib GDBus: Proxys aus `InterfacesAdded` mit Ziel, auch kurz nach einem Eigentümerwechsel (`gdbusobjectmanagerclient.c`) | `glib-omc/0001-…patch` (Zweig `interfaces-added-owner` auf main ead7a47; wir tragen ihn: `recipes/patches/glib/0001`) | Als Merge Request auf gitlab.gnome.org (GNOME/glib); vorher einen Test in `gio/tests/gdbus-object-manager.c` ergänzen (Dienst, der direkt nach dem Namen `InterfacesAdded` sendet); belegt im Smoke `sound` |
| systemd: kein Timeout, solange polkit fragt (PID 1 und run0), für Issue [#44507](https://github.com/systemd/systemd/issues/44507) | `systemd-run0-timeout/` (wir tragen ihn: `recipes/patches/systemd/0002`) | Fassung für main liegt bereit: `systemd-run0-timeout/main/` (main startet run0 über ptybrokerd, dessen Varlink-Aufruf 45 s wartete; jetzt auch ohne Timeout, wie resolvectl/journalctl es halten). Offen: kompilieren, im Beize-Smoke prüfen, sobald Beize systemd mit ptybroker hat |
| systemd veritysetup-generator: `usrhash=`-Gerät wartet 90 s nach Fehlschlag | `systemd-veritysetup-cmdline-device/` (Patch + Issue) | Passt auf main; #44880 (18.11.) hat den Generator geändert, Verhalten neu belegen |
| systemd gpt-auto: verschlüsseltes Root scheitert nach 90 s an der Passwortabfrage | `systemd-gpt-auto-timeout/ISSUE.md` | gegen main neu belegen |
| systemd 99-systemd.rules: verity-Gerät mit kaputten Daten wird nie „ready“ | `systemd-verity-not-ready/ISSUE.md` | gegen main neu belegen |
| systemd cryptsetup: Recovery-Key ohne Striche oder in Großbuchstaben | `systemd-cryptsetup-recovery-key/` (Patch, wir tragen ihn: `recipes/patches/systemd/0003`) | PR #45396 offen (12.12.). Funde des Review-Bots behoben (13.12., Commit f3bc86e0e6 im Worktree `~/upstream/wt-cryptsetup`): -ENOMEM aus `normalize_recovery_key` nicht mehr verschluckt (`log_oom()`), cryptenroll prüft das Entsperr-Passwort ebenso (`volume_key_get_by_password`: Varlink `unlockPassword`, `$PASSWORD`, Abfrage), Test in TEST-70 (ohne Striche, groß, beides; fremder Schlüssel scheitert; cryptsetup, cryptenroll und Varlink). TEST-70 grün; ohne die C-Änderungen rot am ersten `attach` ohne Striche. **Besitzer:** `git push --force-with-lease` des Zweigs in den Fork (aktualisiert den PR), Bot-Kommentare auflösen. Dieselbe Regel fehlt noch in homed (`luks_try_passwords`, `homework-luks.c`) und `dissect-image.c` (`crypt_activate_by_passphrase`, dissect/nspawn): eigene PRs, am Quelltext gesehen, nicht ausprobiert |
| systemd udev-util: Warten auf ein Gerät mit veralteter, gecachter udev-Datenbank (systemd-rfkill hängt) | `systemd-udev-wait-stale-db/` (Patch, wir tragen ihn: `recipes/patches/systemd/0004`) | PR #45397 offen (12.12.); yuwata ersetzt ihn durch **#45405** (offen), das unseren Fall abdeckt (neues `sd_device` über die Device-ID bei der zweiten Prüfung) und mehr. Fakten und Vorschlag: `systemd-udev-wait-stale-db/SCHLIESSEN.md`. **Besitzer:** kurz danken, #45397 schließen. Wir tragen 0004, bis #45405 in einem Release ist; Rückportierung von #45405 auf 262.2 (`~/scratch/0004-udev-util-45405-backport-262.2.patch`) im Smoke `sound` an unserem Nachbau geprüft (13.12.): beide rfkill-Fälle grün. Das ist der Beleg für den Kommentar (yuwata hat den Test des Bots abgelehnt, weil er unseren Fall nicht erkennt) |
| iwd SAE: bekanntes WPA3-Netz mit am Router geändertem Passwort fragt nie neu nach | `iwd-sae-ask-again/` (Patch, wir tragen ihn: `recipes/patches/iwd/0001`) | v1 (3 Patches) an iwd@lists.linux.dev gesendet (12.12.), keine Antwort auf lore (13.12.). **v2 fertig, nicht gesendet** (13.12.): 6 Patches in `iwd-sae-ask-again/v2/*.eml`, b4-Zweig `sae-ask-again-v2` (v1 plus alte 4/5 gesichert in `sae-ask-again-v1-plus45`). Nach dem Review (Maintainer-Sicht) umgebaut: sae 1/2 (Challenge Failure; unprüfbares Confirm des APs), netdev 3 mit der ganzen Logik, unit 4, auto-t 5/6; Betreff ≤ 50, Präfix `auto-t:`; die falsche Aussage „der AP lehnt nie ab“ korrigiert (er lehnt ab, mac80211 verwirft das nach `auth_data->done`, `mlme.c`); gefälschte Rahmen in der netdev-Nachricht abgewogen (wie ein gefälschtes Deauth im 4-Way-Handshake); `SAE_SYNC_MAX` abzuwarten hilft auf mac80211 nicht (kein weiterer Rahmen kommt an). Unit-Test und beide Autotests ohne Fix rot, mit grün; testSAE sonst wie ohne Serie (4 Tests rot auch auf d003d0e, mit Beizes hostapd 2.12.2). Nur softmac (CMD_AUTHENTICATE), steht in der Nachricht. **Besitzer:** `b4 send --to iwd@lists.linux.dev` im Zweig (die .eml haben noch kein To). Beizes `recipes/patches/iwd/0001`/`0002` verhalten sich wie v2 (nur Kommentare und eine gleichwertige Konstante anders); nach Annahme durch die Fassung von iwd ersetzen. Zweiter Review (13.12.) ohne Fund im Code, Kleinigkeiten eingearbeitet, jeder Commit baut und besteht den Unit-Test. Gefunden nebenbei, eigener Patch später: `sae_cn()` (`sae.c` ~300) gibt bei HMAC-Fehler 0 zurück, `sae_verify_confirm()` vergleicht dann 0 Bytes und hält das Confirm für geprüft; außerdem `tools/hwsim` (mehr als zwei Adressen) und `tools/run-tests` (Python 3.14) |
| systemd run0 verliert die letzte Ausgabe (`ptyfwd.c` `drained()`) | `systemd-ptyfwd-drain/ERKLAERUNG.md` | ptyfwd und run0 auf main stark umgebaut (ptybroker, 20.–23.11.): erst prüfen, ob es dort noch auftritt |
| sbsigntools: `sbvarsign` datiert Signaturen einen Monat zu früh | `sbsigntools-month/` | an die Liste sbsigntools (James Bottomley) |
| Smithay: 4 Berichte (drm-master-Warnung unter logind, Mode-Blob 0, Cursor-Hotspot virtueller Treiber, Blob-Warnung auf abgeschaltetem CRTC) | `smithay/ISSUES.md` | Alle vier noch in master 46643d2; als Issues einreichen |
