# Beize auf echter Hardware

## Rechner des Besitzers

i7-13700K (Raptor Lake, x86-64-v3, kein AVX-512), ASUS ROG STRIX Z790-F GAMING WIFI
(BIOS 3201; Intel 2.5GbE, Wi-Fi 6E + BT, Realtek-USB-Audio), RTX 3070 Ti, 32 GB RAM,
Monitor 1440p @ 240 Hz. Beize liegt auf der Samsung SSD 860 EVO (Disk 0 in Windows);
SanDisk 480 GB (E:, Daten) und Corsair (Windows) nie anfassen. Installieren:
[`keys/secureboot/README.md`](../keys/secureboot/README.md).

Treiber im Image (`bz hw-check`, Stand 2026-10-15): alle PCI-Geräte außer WLAN, Ton
(HDA) und der NVIDIA-GPU – sie kommen mit ihren Phasen; SPI-Flash (BIOS) und Shared
SRAM brauchen keinen.

### Eigenheiten dieses PCs

- **Der Funkempfänger der Tastatur stürzt ab** (`36b0:3002`, „Neo Code 75 2.4G“), beim Aufwachen aus S3 (etwa 1 von 7) und auch sonst, am ST100 wie
  direkt am PC. Er bleibt über Neustarts tot, nur Abziehen hilft: Der Controller des Mainboards kann einem Anschluss den Strom nicht nehmen (HCCPARAMS1,
  PPC = 0). Warum er abstürzt, ist offen. Beize fängt die Folgen ab: Schlafen und Aufwachen mit `kernel/patches/0010` und `0011` (am PC belegt), Neustart
  und Ausschalten mit `0012` (in der VM belegt, 2,6 statt 83 s; am PC mit dem nächsten toten Empfänger zu bestätigen; ohne ihn kam am 24.12. die
  Panik mit dem Pinguin). Offen: dem Nutzer sagen, dass ein Gerät abgezogen werden muss; ein sofortiger Hinweis wäre oft falsch, der Kernel sucht nach dem
  Aufwachen mehrere Sekunden weiter. Vielleicht auch der Grund, warum die Firmware am 24.12. nach einem Neustart aus Windows nicht reagierte.
- **Die Tastatur kommt 1,9 bis 2,2 s nach dem Greeter**, mehr als 2,5 s macht das Testskript rot. Der Tonchip (ALC4080, `0b05:1a52`) hält den Hub auf, bis er
  sich beschrieben hat; `kernel/patches/0013` spart 4,5 von 5,2 s. Die Tastatur hängt drei Hubs tief und ist die letzte. Offen: das Format der
  Rückmeldung am Chip.
- **Start: grau → schwarz → Anmeldung, bleibt so.** Das zweite Schwarz ist der Monitor selbst: Er meldet nach 12 bis 17 ms ein gültiges Signal und bleibt bei der
  Umstellung auf 240 Hz trotzdem rund 1 s dunkel. Ihn wach zu halten (nouveau ohne D3) änderte nichts.
- **F8 zeigt drei Einträge**, alle starten dasselbe Beize: „UEFI OS“ legt die Firmware für `BOOTX64.EFI` an, „Beize“ `beize-boot-update.service`, „Fallback Beize“
  ist der vorige Bootloader.

## Messen am PC

- **Ein Messbau kommt über GitHub, nicht vom Stick** (Besitzer 29.12.: „jeder Chat missversteht es“): Er signiert, legt das Release auf GitHub an,
  in Beize „Check Now“, danach löscht er es. Ihm dafür den fertigen Befehl geben (unten). Der Stick ist nur für das Testskript und seine
  Logs; `beize-update install` vom Stick nur, wenn GitHub nicht geht.
- Schritte für ihn nummeriert: wo, was zu sehen ist, was ein Fehlschlag bedeutet. Der Test misst nur und bleibt kurz; Aussehen prüft er selbst.

## Eine Version veröffentlichen (ADR 0020)

Alle `bz`-Befehle im eigenen WSL-Terminal (1Password); `<neu>`/`<alt>` = neue/installierte Version.
Beize holt sich eine veröffentlichte Version selbst, wenn schon der Updater vom 24.12. läuft (ab
0.5.158). Ältere brauchen einmal den Stick (unten).

1. `OS_VERSION` in `tools/bz/src/layout.rs` auf `"<neu>"` (Commit). Für diesen Commit muss
   ein **voller** CI-Lauf grün sein, nachts oder per Hand (GitHub → Actions → CI → „Run
   workflow“). Dann `./bz build && ./bz release` → `build/out/desktop/release/<neu>/` (9 Dateien, davon die
   SBOM und drei Blocklisten).
2. In PowerShell; alle neun Dateien gehören dazu:
   ```powershell
   $r = "\\wsl.localhost\Ubuntu-26.04\home\joe\beize\build\out\desktop\release\<neu>"
   gh release create <neu> -R ScripterCarft/beize --title "Beize <neu>" --notes "" (Get-ChildItem $r).FullName
   ```
   Ab dann laden alle Beize-Rechner sie binnen eines Tages. Ein Messbau (Ordner in
   `beize-mess`) geht genauso, solange nur der Besitzer Beize nutzt: Eine Vorabversion fände „Check Now“ nicht. Nach dem Update löscht er
   das Release auf GitHub, dann lädt ihn niemand sonst.
3. In Beize: Beize-Menü → „About Beize“ → „Check Now“, oder warten. Dann „Update and Restart…“. Es kommt ohne `F8` zu Beize
   zurück.

### Vom USB-Stick

Bestätigt 2026-10-12 (0.1 → 0.2). Nach Schritt 1 oben:

2. USB-Stick (FAT32 oder exFAT) in Windows **BEIZE** benennen und den Ordner
   `\\wsl.localhost\Ubuntu-26.04\home\joe\beize\build\out\desktop\release\<neu>` als
   `beize-<neu>` daraufkopieren.
3. Beize starten, Stick einstecken, anmelden:
   ```sh
   run0 mkdir -p /run/stick
   run0 mount -o ro /dev/disk/by-label/BEIZE /run/stick
   run0 beize-update install /run/stick/beize-<neu>
   run0 umount /run/stick
   ```
   Erwartet: „Beize <neu> is installed. …“
4. Neu starten (`F8` → Samsung). Erwartet: **ohne** Recovery-Key, gleiches Passwort, Daten
   unverändert; `(. /usr/lib/os-release; echo $IMAGE_VERSION $VARIANT_ID)` → `<neu> desktop`;
   `run0 ls /boot/EFI/Linux` → `beize_<neu>.efi` (gelungen) und `beize_<alt>.efi`;
   `systemctl --failed` → 0 Units. Leertaste beim Start zeigt beide Versionen im Menü.

Weicht etwas ab: Foto vom Bildschirm, oder das Journal wie unter „Startzeit messen“ holen.
Den Rückfall nach drei Fehlstarts prüft der Smoke-Test.

## Unter Beobachtung: Grafik-Timeouts unter Windows

Standbild, einmal Flackern, wieder da, vor allem beim häufigen Umschalten des YouTube-Vollbilds
(Besitzer 30.10.). Belegt als echte Timeouts (TDR): `nvlddmkm` 153 am 01.10. einmal, am 30.10.
21:29–21:48 fünfmal, dazu Live-Dumps 0x141 (21:29, 21:48; `dwm`, `msedge`). Keine WHEA-Fehler,
kein Bluescreen. NVIDIA 616.92 und Windows 26H2 seit 30.09. **Beize nicht entlastet:** die
Meldung vom 01.10. liegt vor Beizes erstem Hardware-Start (09.10.), aber alle vom 30.10. kamen in
der Sitzung direkt nach 0.5.120 (Start 21:27), nach 27 früheren Messläufen keine: 21:29:43 (vor
WSL, das erst 21:31 startete), 21:31, 21:46, 21:48 (2×), 22:23:52–57 (167×, beim Start von YouTube,
Build und Smoke in WSL liefen). Build um 21:56 und WSL-Starts 22:02–22:12 ohne Meldung: WSL ist
höchstens Auslöser. Nach dem Ausschalten: Start 31.10. 08:25, keine neue Meldung (Stand 08:49);
der Besitzer installiert einen neuen NVIDIA-Treiber. Klären: kalt ohne
Beize und direkt nach einem Neustart aus Beize je 30-mal umschalten, mehrmals, dann
`nvlddmkm` 153 zählen; nur nach Beize → Messbauten pausieren, Warmstart untersuchen. Nach jedem
Messbau nachsehen. Lesen, in PowerShell als Administrator:
`Get-WinEvent -FilterHashtable @{LogName='System';ProviderName='nvlddmkm';StartTime=(Get-Date).AddDays(-7)}`.

Prüfung 30.10. ohne Fund: Beize steuert Lüfter, Takt und Spannung nicht (GSP-Firmware), schreibt
nicht auf BIOS, VBIOS oder SSD-Firmware; 0 MCE/AER in 28 Messläufen. Nicht gemessen: GPU-Temperatur
und -Lüfter unter nouveau (nicht lesbar). Der einmalige Lüfterausfall (erst nach Stromtrennung
weg) gilt dem Besitzer als sporadisch; käme er wieder: LEDs fotografieren, zuerst Netzteil prüfen.
Der IRQ-Fix steckt in Linux 7.3.8; ohne `kernel/patches/0001` (EDID) hat `main` keine 240 Hz.

## Auf Intels Grafik messen (nur Messbauten mit deren Treiber)

Die Grafik im i7 (UHD 770) steht im BIOS ab Werk still, solange eine Karte steckt. Beize nimmt die Grafik, die auch das BIOS zuerst nimmt.

1. Das Kabel bleibt zuerst an der RTX: Solange die Grafik des i7 still steht, kommt am Mainboard auch vom BIOS kein Bild (2.1.). Einschalten, `Entf` → „Advanced Mode“
   (`F7`) → „Advanced“ → „System Agent (SA) Configuration“ → „Graphics Configuration“: „iGPU Multi-Monitor“ auf „Enabled“, „Primary Display“ auf „CPU Graphics“. `F10`.
2. Der PC startet neu: ausschalten, das Kabel des Monitors ans Mainboard (DisplayPort oder HDMI), einschalten. Die Lüfter der RTX laufen hoch, bis ihr Treiber da ist.
   Kein Bild nach zwei Minuten: Kabel zurück an die RTX.
3. Beize starten (`F8` → Samsung), anmelden, Stick einhängen (unten, Schritt 6), dann `bash /run/stick/beize-test/hw-test.sh intel`.
   Nennt das Skript einen anderen Treiber, stimmt Schritt 1 oder 2 nicht.
4. Zurück: beide Einstellungen wieder auf den alten Wert, Kabel an die RTX.

Ändert sich damit, was der TPM beim Start misst, fragt Beize einmal nach dem Recovery-Key: bereitlegen.

## Desktop testen (Messbau)

Prüft auf dem echten Rechner, was die VM nicht kann: NVK, 1440p @ 240 Hz, USB-Audio, WLAN,
Bluetooth, TPM. Messbau = Zweig `measure/desktop-0.5.<n>`: `main` + `kernel/measure/*.patch` +
`measure/hw-test.sh` (nur was dieser Bau misst). Der letzte steht in `docs/STATUS.md`, die Logs in
`~/hw-logs/results-*`.

**A. Vorbereiten**

1. Claude: `ci/measure.sh start 0.5.<n>`, Skript und Messzeilen in `~/beize-mess`, dort `ci/measure.sh finish`.
2. Du, in WSL, 1Password entsperrt: `cd ~/beize-mess && ./bz release`
   Erwartet: `build/out/desktop/release/0.5.<n>/` (9 Dateien). Dann Claude sagen: „Release fertig“.
3. Claude: `ci/measure.sh stick` kopiert auf den Stick **BEIZE** und vergleicht. Den braucht das Testskript und seine Logs.
4. Du, in PowerShell: auf GitHub veröffentlichen, wie oben, mit dem Ordner in `beize-mess`.

**B. Update installieren (Beize, angemeldet)**

Beize-Menü → „About Beize“ → „Check Now“, dann „Update and Restart…“ (so kam 0.5.165, 10 s). Danach das Release auf GitHub löschen.
Nur wenn das nicht geht, vom Stick:

4. ```sh
   run0 mkdir -p /run/stick
   run0 mount -o ro /dev/disk/by-label/BEIZE /run/stick
   run0 beize-update install /run/stick/beize-0.5.<n>
   run0 umount /run/stick
   systemctl reboot
   ```
   Erwartet: „Beize 0.5.<n> is installed. …“, dann Neustart
   (F8 → Samsung) ohne Recovery-Key. **Kein Bild beim Start:** neu starten, Leertaste
   halten, die vorige Version wählen, Claude Bescheid geben.

**C. Messen**

5. Anmelden, **Strg+Alt+T** öffnet das Terminal.
   - Zurück an der Anmeldung statt am Desktop, oder die Text-Konsole auf tty1: Foto, weiter mit 9.
   - Schwarz oder eingefroren, Strg+Alt+F2 hilft nicht: Reset-Taste. Nichts geht verloren;
     nach dem Neustart weiter mit 9 (`-1`).
6. Den Stick **beschreibbar** einhängen und das Skript starten:
   ```sh
   run0 mkdir -p /run/stick
   run0 mount -o uid=$(id -u),gid=$(id -g) /dev/disk/by-label/BEIZE /run/stick
   bash /run/stick/beize-test/hw-test.sh
   ```
7. Das Skript sagt jeden Schritt selbst an, auch Ab- und Anmelden oder Neustarts; Fotos mit
   Super+Shift+3, jederzeit. Zum Sammeln der Logs fragt run0 noch einmal dein Passwort.
8. Als Letztes steht das Ergebnis da (`ci/hw-verdict.sh`): „11 grün, 0 rot, 0 nicht gemessen“.
   **ROT** nennt die Zeile aus dem Log, **OFFEN** heißt, das Log dafür fehlt. Beides ist kein
   Grund zu wiederholen: Claude liest die Logs.
9. Ging etwas schief, statt 6–8: Strg+Alt+F2, auf tty2 anmelden, Stick wie in 6 einhängen,
   dann `bash /run/stick/beize-test/hw-test.sh logs` (derselbe Start) oder
   `bash /run/stick/beize-test/hw-test.sh -1` (nach Reset: die Logs des Starts davor).
10. Ende: `run0 umount /run/stick`, `systemctl reboot`. Den Stick stecken lassen und Claude
    sagen: „Hardware-Test fertig“, dazu was dir aufgefallen ist.

Prüfwerte, wenn ein Bau den Bildtakt misst (ADR 0027, 0028): `pacing: … 0 late`, `change to screen
median` höchstens ein Bild (4,17 ms); im Lasttest `GPU median` unter 1 ms.

## Startzeit messen

Das Journal auf der Root-Partition ist persistent; es lässt sich unter WSL ohne Neubau
lesen. Der Besitzer bindet die Disk ein und entsperrt sie (Recovery-Key, tippt nur er):

```sh
wsl --mount \\.\PHYSICALDRIVE0 --bare           # in Windows (Administrator)
lsblk -o NAME,PARTLABEL                         # Buchstabe wechselt: Partition "root" suchen
sudo cryptsetup open --readonly /dev/sdX6 beize-root
sudo mount -o ro,noload /dev/mapper/beize-root /mnt
sudo cp -r /mnt/var/log/journal ~/hw-logs/ && sudo chown -R "$USER" ~/hw-logs
sudo umount /mnt && sudo cryptsetup close beize-root   # danach: wsl --unmount
```

Auswerten:

```sh
./bz boot-times ~/hw-logs/journal               # letzter Start
./bz boot-times ~/hw-logs/journal --boot -1     # der davor; --gap 500 nur Pausen ab 500 ms
./bz hw-check ~/hw-logs/journal                 # welches PCI-Gerät im Image einen Treiber hat
```

`bz boot-times` zeigt die Phasen wie systemds „Startup finished“, Pausen zwischen
Kernel-Meldungen (Zeit aus `_SOURCE_MONOTONIC_TIMESTAMP` – der Eintrags-Zeitstempel zeigt
nur, wann journald den Kernel-Puffer las), die langsamsten Units in initrd und System
und die kritische Kette, die `beize-boot-chain.service` nach jedem Start ins Journal
schreibt (fehlt bei Images, die vor dieser Unit gebaut wurden).

## Messwerte

Gewöhnlicher Start nach Phase 7 (Beize 0.4, Kernel 7.2.10 mit Beizes Toolchain,
2026-10-16), ohne Bootmenü von systemd-boot; daneben Phase 4 und das Image vor dem
Fahrplan. VM-Werte: Kommentar zu `BOOT_BUDGET` in `tools/bz/src/vm/checks.rs`.

| Phase | nach Phase 7 | nach Phase 4 | vor dem Fahrplan |
| --- | --- | --- | --- |
| Firmware | 15,5 s (0.3) | 21,8 s* | 16,9–17,5 s* |
| Loader (systemd-boot) | 0,54 s | 0,54 s | 1,0–1,1 s |
| Kernel | 7,2 s | 7,2 s | 11,7 s |
| initrd | 4,1 s | 4,0 s | 4,0 s |
| System | 1,7 s | 1,7 s | 1,6–1,7 s |
| ab Loader | 13,6 s | 13,5 s | 18,4 s |

\* Mit der Zeit im F8-Bootmenü (0.4 über F8: 18,4–18,7 s). Ohne Menü starten: in
Windows (Administrator) `bcdedit /enum firmware`, den Eintrag der Samsung-SSD suchen,
dann `bcdedit /set {fwbootmgr} bootsequence {<ID>}` und neu starten – nur der nächste
Start geht zu Beize.

Phase 7 hielt die Zeiten trotz neuer Toolchain, dbus-broker und MiniDebugInfo. Die initrd
(10 MiB) lädt der Loader in 0,5 s; ihre Phase steckt fast ganz in den drei Punkten unten,
nicht in der Größe.

Kernel: 5,0 s PCIe-Retraining der leeren Root-Ports `00:1a/1b/1c/1d` (je 1 s) – mit 7.3
weg (0.5.132, 28.11.: Kernel 2,2 s, ab Loader 8,5 s; #11), 1,9 s `mem auto-init` (`INIT_ON_FREE`, bewusst behalten, ADR 0015). initrd:
- 1,7 s wartet das Stoppen von udevd vor switch-root auf einen Worker, der `product`
  eines USB-Hubs liest. Der Kernel nimmt dafür die Gerätesperre, die der Hub hält,
  solange er alle Ports durchzählt. Upstream-Patch
  (Zweig `usb-string-attrs`, `docs/upstream.md`); in der VM
  mit 8 Hubs à 8 Geräten 2,6 s → 11 ms. Seit 22.12. fragt das initrd gar nicht erst danach
  (`without` in `images/initrd.toml`), auf Hardware noch ungemessen.
- 0,9 s `systemd-cryptsetup@root` (TPM-Entsperren auf Intel PTT).
- 0,7 s `tpm2-setup-early`: Initialisieren der NvPCRs, ~0,2 s je NvPCR. Fällt weg: Beize legt seit 25.12. keine mehr an
  (kein Dienst nutzt sie, und der Speicher des TPM reichte nicht für alle). Auf Hardware noch ungemessen.

Netz: Die DHCP-Adresse kommt 4,6 s (Boot 0) bzw. 12 s (Boot −1) nach dem Link; in der
VM nach 11 ms. Die Verzögerung liegt im Netz (Router prüft die Adresse vor dem Angebot,
oder Spanning Tree am Switch-Port). Sie verzögert den Start nicht (ADR 0011), nur die
erste Zeitsynchronisierung.

Konsole: Auch nach dem Bootmenü von systemd-boot läuft sie mit 160x45, also in der
nativen Auflösung des Monitors (`console-mode max`, ADR 0024). 0.3 fiel dort auf 1024×768 zurück.

Leerlauf (0.4, angemeldet auf tty1; Werte nach 2 min und nach 3 h): Die CPUs sind zu 99,99 %
untätig, die Last liegt bei 0,00. Es wächst nichts, belegt sind 776 → 747 MB. Davon sind
Prozesse nur ein kleiner Teil: Systemdienste 117 MB (udevd 24, journald 12, ntpd-rs 10,
dbus-broker 6), PID 1 35 MB, die Anmeldung 12 MB. Anonymer Speicher aller Prozesse: 26 MB.
Der Rest gehört dem Kernel (Slab 130 MB, davon 110 MB nicht rückgewinnbar; tmpfs 55 MB)
und seinen Reserven, die `MemAvailable` abzieht. „Belegt“ = `MemTotal − MemAvailable`
(Spalte `used` von `free`), je Dienst `systemd-cgtop -m`.

Wird nach jeder Phase des Fahrplans ersetzt, nicht ergänzt.

## Firmware (BIOS) einstellen

Die Firmware ist der größte Posten (15,5 s ohne Menü, siehe oben). Je
Einstellung einzeln ändern und ohne F8 messen (`bz boot-times`), damit klar ist, was
wirkt. Keine davon berührt
PCR 7 (Secure-Boot-Zustand), der Recovery-Key wird also nicht verlangt.

Stand 2026-10-11: alle gesetzt.

| Einstellung (ASUS, BIOS 3201) | Wert | Warum |
| --- | --- | --- |
| Ai Tweaker → DRAM: Memory Context Restore bzw. MRC Fast Boot | Enabled | DDR5 wird sonst bei jedem Start neu trainiert – der größte Posten |
| Boot → Fast Boot | Enabled | überspringt Tests, die nur beim Hardware-Wechsel nötig sind |
| Boot → Next Boot after AC Power Loss | Fast Boot | dasselbe nach Stromausfall |
| Advanced → Network Stack | Disabled | kein Versuch, übers Netz zu starten (PXE) |
| Boot → POST Delay Time | 0 | keine Wartezeit für den Setup-Aufruf |
| Tool → Armoury Crate: Download & Install | Disabled | die WPBT-Tabelle (im ACPI-Log sichtbar) schleust bei jedem Start ein Installationsprogramm in Windows ein; für Beize ohne Nutzen, unter Windows ein Fremdeinfluss auf das System |

Nicht empfohlen: leere PCIe-/M.2-Steckplätze abschalten, um das Retraining zu umgehen
– die Ursache behebt Kernel 7.3. Fast Boot betrifft nur die Firmware; die Tastatur für
den Recovery-Key initialisiert Beize selbst (xHCI und USB-HID fest im Kernel).
