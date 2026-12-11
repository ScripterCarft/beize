# Package patches

Beize's own fixes for a package other than the kernel, sent upstream (the
owner sends them, `~/upstream/`), carried until upstream has them. Nothing from
third parties. The kernel's lie in `kernel/patches`, under the same rules.

- `recipes/patches/<package>/`, one patch per fix, as sent (`git format-patch`),
  applied in name order to the unpacked source before the build.
- They are part of the package's fingerprint: a changed patch builds it anew,
  from a freshly unpacked source.
- `bz` checks each changed the source. A patch that is already in a new
  release stops the build: upstream took it, and it is removed here in the same
  commit as the update.

Where each one stands upstream: `docs/upstream.md`.

| Package | Patch | What |
| --- | --- | --- |
| systemd | 0001 | logind elects the user's display again when a session changes its type: beize-session's `SetType("wayland")` makes tty1 the display, where polkit finds the shell and its agent (ADR 0031), also after an earlier login on another console ([systemd#44842](https://github.com/systemd/systemd/pull/44842)) |
| systemd | 0002 | no timeout while polkit asks the user, as libpolkit's own calls: PID 1's question to polkitd and run0's call each had sd-bus' 25 s, after which polkitd cancelled the dialog and run0 failed (0.5.130 on hardware; for [systemd#44507](https://github.com/systemd/systemd/issues/44507)) |
| systemd | 0003 | systemd-cryptsetup nimmt den Recovery-Key auch ohne Striche und in Großbuchstaben (`normalize_recovery_key()`, wie systemd-homed): Er verglich Byte für Byte mit der formatierten Form, nur Beizes Notfall-Tor normalisierte (Smoke „Another TPM“). Main (11.12.) unverändert |
| mesa | 0001 | NVK löst den GPU-Adressbereich eines freigegebenen Bildes oder Speichers asynchron (`DRM_NOUVEAU_VM_BIND_RUN_ASYNC`) statt je Bild ~1 ms im Kernel zu warten: auf Ampere hat jedes gekachelte Bild einen eigenen Bereich; beim Ziehen und Größe-Ändern eines Fensters hielt das Freigeben der alten Client-Puffer die Bildschleife bis 18 ms (0.5.133). Mesa main (28.11.) unverändert |
| pipewire | 0001 | Das HFP-Backend meldet ein fehlendes UPower nicht mehr als Fehler: Es fragt beim Start nach dem Akkustand des Rechners und hört ohnehin auf `NameOwnerChanged`, falls UPower später erscheint; Beize hat kein UPower, und jeder Start von WirePlumber schrieb „Failed to get percentage from UPower: NameHasNoOwner“ (ADR 0035, Smoke `sound`). Master (29.11.) unverändert |
| pipewire | 0002 | Das Bluetooth-Modul meldet ein nicht laufendes bluetoothd nicht mehr als Warnung: Es fragt BlueZ bewusst ohne Auto-Start und hört auf `NameOwnerChanged`; bluetoothd läuft nur mit Adapter, und seit die Shell beim Anmelden mit pipewire-pulse spricht (ADR 0035 §5), startet PipeWire auf Rechnern ohne Bluetooth (und im Smoke vor den Testgeräten) ohne es. Master (1.12.) unverändert |
| pipewire | 0003 | Die BLE-MIDI-Teile nehmen BlueZ' „AlreadyExists“ als registriert: GLib ersetzt den Proxy des `GattManager1`, wenn bluetoothd nach PipeWire startet und seine Adapter zweimal meldet (`InterfacesAdded`, dann `GetManagedObjects`); BlueZ antwortet so nur dem Absender, der diesen Pfad schon registriert hat (`gatt-database.c`, `match_app`). Vorher je Adapter ein Fehler. Master (1.12.) unverändert |
| pipewire | 0004 | `pipewire-pulse.socket` legt `%t/pulse` mit 0700 an (`DirectoryMode=`), wie libpulse es verlangt: libpulse ändert den Modus sonst vor dem Verbinden selbst (`pa_make_secure_dir`, `fchmod`) und scheitert, wo `/run/user` schreibgeschützt ist – in der Sandbox der Shell (`ProtectHome=read-only`, ADR 0035 §5). Anderswo bessert es der erste Client ohne Sandbox still nach. Master (1.12.) unverändert |
| pipewire | 0005 | Der Pulse-Server meldet ein Gerät, das noch aushandelt (neuer Bluetooth-Knoten ohne Format), nicht mehr als Warnung, sondern im Debug-Log (`fill_sink_info`, `fill_source_info`): Ein Pulse-Client, der alle Senken listet, während ein Bluetooth-Gerät verbindet, traf es (Smoke `sound` unter Last, 2.12.). Master (5eda524) unverändert |
| glib | 0001 | GDBus' Objektmanager gibt Proxys aus `InterfacesAdded` ein Ziel, auch kurz nach einem Eigentümerwechsel: bis `GetManagedObjects()` antwortet, war der Eigentümer NULL, und Aufrufe gingen an den Bus selbst – PipeWires BLE-MIDI-Server bekam von dbus-broker „Invalid method call“, wenn bluetoothd nach PipeWire startete (Smoke `sound`). Main (1.12.) unverändert |
| bluez | 0001 | Ausschalten über D-Bus (`Powered=false`) meldet ohne den „Adv Monitor Manager“ keinen Fehler mehr: Den gibt es nur mit experimentellen Funktionen (`-E`), `btd_adv_monitor_power_down()` schrieb bei jedem Ausschalten „Unexpected NULL btd_adv_monitor_manager object“ (Kachel-Knopf, ADR 0035 §2, Smoke `sound`). Nur im Log, ohne Folgen für die Funktion. Getroffen, weil Beize vorerst über `Powered` ausschaltet; GNOME schaltet über rfkill und kommt nie an diese Stelle (bluetoothctl `power off` schon). Kommt rfkill über einen Dienst (Schritt 4.5), fällt der Patch weg. Master (1.12.) unverändert |
| bluez | 0002 | Legt eine Verbindung eines externen Profils auf, nimmt die Debug-Zeile die Adresse vom Gerät statt vom Socket: Der Kernel hat nach dem Auflegen keine Gegenadresse mehr (`getpeername` → ENOTCONN), und jede gehende Freisprech-Verbindung schrieb „Unable to get io data for Hands-Free unit“ als Fehler (Ausschalten mit verbundenem Gerät, Smoke `sound`). Trifft jede Distribution bei jedem Auflegen einer Freisprech-Verbindung (`rfcomm_sock_getname`/`l2cap_sock_getname`: ENOTCONN außerhalb von „verbunden“); nur im Log, das Aufräumen danach ist dasselbe. Master (1.12.) unverändert |
