# Beize: seltene Hänger beim Neustart, Tempo von Start bis Herunterfahren

Stand 19.12.2026. Nur gelesen: kein Build, keine VM, keine Änderung im Repo, kein Test gelaufen. Alle Tests unten sind Vorschläge.

Pfade: `K/` = `/home/joe/beize/build/work/src/linux-7.3.8/`, `N/` = `K/drivers/gpu/drm/nouveau/`, `S/` = `/home/joe/upstream/quellen/systemd/`. Journal = `/home/joe/hw-logs/results-20261219-112647/journal`.

> **Nachtrag 23.12.: behoben mit Linux 7.3.11.** Seit 7.3.8 (`0ff40b22`) ist BAR2 wirklich write-combining. Beim Sichern des Grafikspeichers
> (`r570_fbsr_suspend`) konnte die CPU über ein Objekt hinaus lesen; der GSP bricht dann alle Kanäle ab (`type:45`) und lehnt alles ab (`0x62`). Fix:
> `5a2bbd67`; derselbe Fehler auf einer GA107: [lore](https://lore.kernel.org/nouveau/CAN-h+BK7BQqChriPBuq4dwcYq3wiSLLRTTcyuvnLZZT4LjT=Sw@mail.gmail.com/).
> Gemessen mit 0.5.152 (`~/hw-logs/results-20261223-195705-loop`): 270 Schlafrunden und 40 Neustarts ohne Hänger; mit 7.3.8 waren es 11 von 476.
> Die eigenen Korrekturen an nouveau (`~/upstream/vorgaenge/nouveau-stop`) kommen nicht nach `main`: Sie beheben Folgen, eine führt zum Absturz.
> NVIDIAs Treiber (620.85.02) lief 132 Runden ohne Fehler, aber ohne Bild (2560×1440 @ 240 Hz: `EINVAL`): kein gleicher Vergleich, nicht wiederholen.
> Der Vorschlag für H1 unten (Suspend nur bei kexec) ist überholt.

## Ergebnis in Kürze

- **Die Ursache ist nicht bewiesen.** Beide Hänger liegen hinter dem letzten Journal-Eintrag, und nichts hat danach noch aufgezeichnet.
- **Bewiesen ist, warum niemand rettete:** iTCO_wdt lässt den Kernel den Wächter vor `device_shutdown` anhalten.
- **Beste Hypothese (wahrscheinlich):** der Shutdown-Haken von nouveau. Er schaltet zuerst die Bildausgänge ab und wartet danach ohne brauchbare Grenze auf die GPU.
- **Zweite Hypothese:** die Firmware hängt nach dem Reset. Dagegen hilft der Wächter wahrscheinlich nicht.
- **Zu `RebootWatchdogSec=3min` im Arbeitsbaum: zu knapp.** systemd-shutdown kann vorher länger ohne Ping arbeiten, solange `/` noch beschreibbar ist. Vorschlag 5 min.

## Teil A

### 1. Der Weg ab systemd-shutdown

| Schritt | Stelle | Grenze |
|---|---|---|
| erster Sync | `S/src/shutdown/shutdown.c:236-285`, Aufruf 499 | 30 s ohne Fortschritt; **mit Fortschritt unbegrenzt**; kein Ping |
| SIGTERM, SIGKILL | `shutdown.c:505,508` | je 90 s, **kein Ping** |
| Aushängen | Schleife, Ping in `shutdown.c:518` | 90 s je Versuch, ein Ping je Durchlauf |
| Wächter bleibt an | `shutdown.c:624` | – |
| `system-shutdown/`, also `beize-wipe-keys` | `shutdown.c:632` | 90 s |
| zweiter Sync | `shutdown.c:680` | wie der erste |
| `reboot()` | `shutdown.c:735` | – |
| Notifier: **iTCO wird angehalten** | `K/drivers/watchdog/iTCO_wdt.c:582` | ab hier kein Netz |
| `device_shutdown()` | `K/kernel/reboot.c:115`, `K/drivers/base/core.c:4877` | **keine Grenze**: `wait_for_device_probe` (4881), je Gerät `device_lock`, `pm_runtime_barrier`, `.shutdown` |
| `kmsg_dump(SHUTDOWN)`, dann `machine_restart` | `K/kernel/reboot.c:307-308` | Reset-Versuche in Endlosschleife |
| Firmware/POST | – | außerhalb von Linux |

Reihenfolge der Geräte (aus der PCI-Anmeldung abgeleitet, nicht gemessen): USB-Geräte, igc, NVMe, HDMI-Audio, **GPU**, danach die Geräte auf Bus 0 (SMBus, Audio, MEI, WLAN, xHCI).

### 2. Unterschied zu gelungenen Neustarts

**Bewiesen:**
- Hänger 1 (Start 0c7e64f8) und der gelungene Neustart 5270c6e0 gingen denselben Weg (Update, dann Strg+Alt+Entf). Der bereinigte Journal-Vergleich zeigt nur Zufälliges: Reihenfolge sda/sdb, UUIDs, SSDT-Adressen.
- "watchdog did not stop!" steht auch bei gelungenen Neustarts. Es ist kein Anzeichen.
- Bei Hänger 2 endet das Journal während des Log-Einsammelns. Davor steht kein GPU-, AER-, DMAR- oder xHCI-Fehler.
- Der Start nach Hänger 1 zeigt keine BERT-, MCE- oder pstore-Spur. Die Firmwarezeit von 20,5 s ist normal (sonst 17,6–22 s).

**Häufigkeit:**

| Kernel | Starts | nächster Start in unter 60 s (Neustart belegt gelungen) | bekannte Hänger |
|---|---|---|---|
| 7.2.9 + 7.2.10 | 109 | 53 | 0 |
| 7.3.6 | 10 | 5 | 0 |
| 7.3.8 | 17 | 7 | 2 |

Das deutet auf 7.3.8 (grob p ≈ 0,01–0,04). Der Vergleich ist aber nachträglich gebildet, und frühere Hänger könnten niemandem aufgefallen sein. **Hinweis, kein Beleg.** Mit 2 Hängern auf 16 Neustarts braucht eine Gegenprobe rund 25 fehlerfreie Neustarts für 95 %.

### 3. Was zu "Bild schwarz, dann kein Signal" passt

Das Signal geht erst weg, wenn nouveau die Ausgänge abschaltet oder die Plattform zurückgesetzt wird. Stimmt die Beobachtung, scheiden Userspace, `beize-wipe-keys`, Sync, USB, igc und NVMe wahrscheinlich aus, denn sie liegen davor.

**H1: nouveau-Shutdown (wahrscheinlichste).** Bewiesen am Quelltext:
- `nouveau_drm_shutdown` (`N/nouveau_drm.c:1090`) macht bei **jedem** Neustart ein volles Suspend: Anzeige aus (961), VRAM auslagern (969), Kanäle leeren (973, 979), Objektbaum und GSP anhalten.
- Unbegrenzt: `dma_fence_wait(fence, false)` in `K/drivers/gpu/drm/ttm/ttm_resource.c:603`, `cancel_work_sync` in `N/nouveau_display.c:605`.
- Praktisch unbegrenzt: Jede GSP-RPC pollt bis zu 4 000 000-mal mit `usleep_range(1,2)` (`N/nvkm/subdev/gsp/rm/r535/rpc.c:458,161`). Das sind geschätzt 4–20 s **je RPC**. Antwortet der GSP nicht mehr, reiht sich RPC an RPC.
- Der Haken wurde für kexec gebaut; der Kommentar im Code sagt es selbst ([Patch](https://ratatoskr.run/dri-devel/2026/01/3379839/t), [LKML](https://lkml.org/lkml/2026/2/10/32)). Beim echten Reset ist das Sichern des VRAM unnötig. PCI macht die entsprechende Arbeit nur bei `kexec_in_progress` (`K/drivers/pci/pci-driver.c:574`).

Dagegen: Der Haken steht auch schon in 7.2.10, dort ohne bekannten Hänger. Zwischen 7.2.10 und 7.3.8 kamen aber neu dazu: anderer GCOFF-Zustand in `r570/fbsr.c`, `msleep(200)` für alle, BAR2 als WC statt UC. Welche davon zählt, ist Vermutung.

Verwandt, kein Beleg: [nouveau-Neustartfehler in `r535_gsp_msg_recv`, 6.13](https://lists.freedesktop.org/archives/nouveau/2025-April/047066.html) (nur Suchauszug gelesen), [nouveau hängt beim Ausschalten, 6.2](https://lists.freedesktop.org/archives/nouveau/2023-January/041833.html), [gleiches Bild beim NVIDIA-Treiber](https://github.com/NVIDIA/open-gpu-kernel-modules/issues/1027).

**H2: Firmware hängt nach dem Reset (möglich).** `docs/hardware.md:283-287` nennt Memory Context Restore als eingeschaltet, bei DDR5 ein bekannter Verdacht. Es gibt [Berichte zum selben Board](https://rog-forum.asus.com/t5/intel-700-600-series/rog-strix-z790-f-no-longer-posts/m-p/996714/highlight/true). Dagegen spricht, dass mit älteren Kerneln kein Fall bekannt ist.

**H3: Gerät nach der GPU oder harter CPU-Stillstand (Vermutung).** Upstream-Fix `ae720e1e682` (nouveau, Interrupts bleiben ohne Empfänger an) fehlt in 7.3.8. Er ist für den Start beschrieben, nicht fürs Herunterfahren.

**So unterscheidet man sie:**

| Beobachtung | Schluss |
|---|---|
| Wächter startet den PC neu | Linux hing (H1/H3) |
| PC bleibt auch nach der doppelten Frist stehen | Firmware (H2), oder der Wächter greift nicht |
| Dump "Shutdown" vorhanden | Kernel war fertig: H2 |
| kein Dump, Geräte-Zeilen enden bei 0000:01:00.0 | H1 |
| Q-LED (CPU/DRAM/VGA/BOOT) am Board leuchtet | spricht für H2 |
| Feststelltaste schaltet die LED nicht | unterscheidet nicht, USB ist da schon aus |

### 4. Damit der nächste Hänger sich selbst erklärt

Heute: `CONFIG_EFI_VARS_PSTORE=m` mit `DEFAULT_DISABLE=y`; `PSTORE_RAM` und `PSTORE_CONSOLE` fehlen (`/home/joe/beize/kernel/beize.config:4547-4549`). hung_task und softlockup melden, lösen aber keine Panik aus.

**Stufe 1, dauerhaft:**
1. `efi_pstore.pstore_disable=0`. systemd-pstore sammelt ein und löscht die Variablen. Geschrieben wird nur bei Oops und Panik.
2. **Erst beim Herunterfahren**, als letztes Programm in `system-shutdown/`: `hung_task_timeout_secs=30`, `hung_task_panic=1`, `softlockup_panic=1`, `hardlockup_panic=1`. Dann wird ein blockiertes `device_shutdown` zur Panik, schreibt den Stack und startet über das vorhandene `panic=10` neu. Im Betrieb gibt es so keine Fehlauslösung.

Voraussetzung, noch zu prüfen: ob die Panik nach abgeschaltetem Bild und halb heruntergefahrenen Geräten den EFI-Weg noch erreicht.

**Grenze:** hung_task sieht nur Tasks, die ohne Kontextwechsel in `TASK_UNINTERRUPTIBLE` stehen (`K/kernel/hung_task.c:100-135`). Die GSP-RPC-Schleife schläft immer wieder kurz und fällt **nicht** auf. Dafür braucht es Stufe 2.

**Stufe 2, Messbau:**
1. `initcall_debug`: eine Zeile je Gerät in `device_shutdown` (`core.c`).
2. `ramoops` mit `reserve_mem=…:oops ramoops.mem_name=oops` und `PSTORE_CONSOLE`: Das Kernel-Log übersteht einen Wächter-Reset, falls die Firmware den RAM stehen lässt. Die Kernel-Doku garantiert das nicht. **Zuerst mit einem normalen Neustart prüfen.**
3. `printk.always_kmsg_dump=1`: Dump auch beim normalen Neustart, trennt H1 von H2. Schreibt bei jedem Neustart ins NVRAM, deshalb nur im Messbau.

**Risiken:** Volles NVRAM hat früher Geräte beschädigt ([Garrett](https://mjg59.dreamwidth.org/25091.html), [Arch](https://bugs.archlinux.org/task/70140)). Der Kernel hält 5120 Byte frei (`K/arch/x86/platform/efi/quirks.c:22,146`). Der Einsammler muss laufen, sonst füllt es sich ([openSUSE](https://lists.opensuse.org/archives/list/kernel@lists.opensuse.org/thread/UEYKSB4HXQM6BM4D3RVR4SIKNHSK6QHZ)). Dumps enthalten Kernel-Logs unverschlüsselt.

**Andere Systeme:** Arch lässt efi_pstore an, openSUSE schaltet es aus (Quellen oben). Den heutigen Stand von Fedora und Ubuntu konnte ich nicht belegen. Der Kommentar in `kernel/config/20-platform.config` ("as Fedora") ist damit ungeprüft. Zu ChromeOS fand ich keine Quelle; ramoops als dortiges Vorbild ist Vorwissen.

### 5. `watchdog.stop_on_reboot=0` und die Frist

**Richtig an der Wurzel.** `K/drivers/watchdog/watchdog_core.c:47,316-325` nimmt das Anhalten zurück; der Treiber bleibt an.

Nebenwirkungen:
- **Nur Neustart.** `S/src/core/main.c:1823` setzt die Frist nur für Reboot. Beim Power-Off-Start 160f51fb fehlen die Wächterzeilen. **Ausschalten bleibt ungeschützt.**
- **Frist evtl. doppelt.** iTCO startet je nach Generation erst beim zweiten Ablauf neu ([Diskussion](https://lore.kernel.org/linux-watchdog/20210530131947.GB2483596@roeck-us.net/t/), [zurückgenommene Änderung](https://bugzilla.kernel.org/show_bug.cgi?id=213809)). Aus 5 min können 10 werden. Messen.
- **Timer nach dem Reset:** wahrscheinlich angehalten, nicht belegt. Läuft er weiter, könnte er in Windows auslösen. Nach dem ersten Neustart prüfen.

**3 min sind zu kurz.** Die Begründung im Kommentar (30+90+30 s) zählt nur die Zeit nach dem letzten Ping. Davor liegen ohne Ping bis zu 30 s Sync plus 2 × 90 s Beenden = **210 s**, und `/` ist dann noch beschreibbar. Ein Sync mit Fortschritt ist gar nicht begrenzt. Ein Reset dort trifft ein arbeitendes System.
- **Jetzt: 5 min.** Deckt 210 s mit Reserve. Der Sync mit Fortschritt bleibt Restrisiko; der übliche USB-Stick ist da schon ausgehängt.
- **An der Wurzel:** systemd sollte im Sync und in der Warteschleife pingen. Upstream anbieten.

**Test:** Testmodul, dessen `.shutdown` ewig schläft. Mit Parameter startet der PC nach N s neu, ohne Parameter bleibt er stehen. In QEMU mit `-device` iTCO für die Logik, einmal auf Hardware für die echte Frist.

### 6. Andere Stellen ohne Ausweg

| Stelle | Problem | Kleinste Lösung |
|---|---|---|
| Ausschalten | kein Wächter | derselbe Wächter auch für Power-Off; systemd bietet das nicht, also upstream |
| `os/beize-tpm/src/main.rs:133-147` `power_off` | direkt `reboot()` in der initrd, ohne Wächter; bei Fehler Endlosschlaf | bei Fehler Neustart versuchen und Meldung zeigen |
| `beize-update-cleanup`, `-save-clock`, `-keymap`, `-setup`, `-boot-update`, `-boot-health` | `Type=oneshot` hat von Haus aus **keine** Startgrenze, keine Unit setzt eine | `TimeoutStartSec=` je Dienst; zuerst die, auf die der Greeter wartet. `beize-setup` ausnehmen, falls es auf Eingaben wartet |
| laufender Betrieb | kein `RuntimeWatchdogSec` (ADR 0020 nennt es offen) | erst nach gemessener Frist entscheiden |
| `beize-login-ui` nach "bereit" | kein Wächter | in STATUS bekannt |

**Test:** Dienst durch `sleep infinity` ersetzen. Mit Grenze erscheint der Greeter, ohne nicht.

### Vorschlag für H1, erst nach Beleg

In `nouveau_drm_shutdown` das volle Suspend nur bei `kexec_in_progress`; beim echten Neustart nur Anzeige und Interrupts ruhigstellen. Der Treiber bleibt an. Das ist ein Kernel-Patch, also upstream anbieten. Nebenbei spart es mindestens die 200 ms Schlaf in `r535/gsp.c:1771`.
**Gegenprobe:** derselbe Dauerlauf mit und ohne Patch, je mindestens 25 Neustarts.

## Teil B: Tempo

Gemessen am Start 29b995a5 (0.5.145), Herunterfahren an ac727dff. Beide mit Debug-Log, das selbst Zeit kostet. **Gewinne sind Schätzungen.**

### Anmelden: 1,08 s

| Posten | Dauer | Idee | Gewinn | Risiko |
|---|---|---|---|---|
| Shell startet erst nach dem Renderer (29,103 → 29,324) | 220 ms | Shell parallel starten; braucht den Wayland-Socket vorab (STATUS-Idee) | 100–200 ms | mittel |
| Vulkan im Compositor (28,908 → 29,103) | 195 ms | `gpu.rs:197,251,274` legen je eine Instanz an; eine teilen | 50–70 ms | klein |
| Umschalten (29,324 → 29,520) | 196 ms | 81–93 ms Lücke vor "screen DP-1" klären; 18 Eingabegeräte nicht nacheinander abgeben (~50 ms) | 50–130 ms | mittel |
| Benutzermanager (28,549 → 28,724) | 175 ms | 126 ms still; Ursache offen, zuerst messen | bis 120 ms | mittel |
| Compositor bis libinput (28,754 → 28,880) | 125 ms | Ursache offen, zuerst messen | unklar | – |
| TPM-Login-Messung | 46 ms | NvPCR "login" ist nicht angelegt und wird übersprungen, kostet trotzdem | ~45 ms | klein |

`gpu.rs` wird gerade im Arbeitsbaum geändert; vorher abgleichen.

### Abmelden: 0,78 s
Benutzermanager beenden 84 ms, Compositor des Greeters 288 ms (davon ~170 ms Vulkan), Greeter 115 ms (~107 ms Vulkan), Umschalten 200 ms. Dieselben Ansätze wirken hier. Größter Hebel: den Greeter schon starten, während die Sitzung endet.

### Start: Firmware 18,1 s, Loader 0,6 s, Kernel 1,1 s, initrd 4,1 s, Userspace 5,2 s
- Die Firmware ist mit Abstand der größte Posten und nur im BIOS zu ändern. Memory Context Restore spart dort Zeit und ist zugleich Verdacht in H2.
- Der Greeter wartet von 6,74 bis 7,98 s auf die GPU; nouveau meldet sich bei 5,996 s. STATUS führt "GPU früher bereit" schon.

### Herunterfahren: 0,73 s bis zum Ende des Journals (60,949 → 61,682)
- `bluetoothd` beendet sich bei 61,080, der Dienst gilt erst bei 61,210 als gestoppt: **130 ms**, und erst danach endet die Sitzung. Ob das eine das andere aufhält, ist ungeklärt.
- 87 ms zwischen Ende des Benutzermanagers und dem nächsten Schritt, Ursache offen.
- `iwd` kostet jetzt rund 30 ms; beim Hänger-1-Start war es noch 1,0 s.
- RAM-Löschen 657 ms, schon parallel. Der nouveau-Shutdown danach ist **ungemessen**; `initcall_debug` würde es zeigen.

## Nicht geklärt
1. Wo die zwei Hänger standen.
2. Ob die iTCO-Frist auf diesem Board einfach oder doppelt läuft und ob der Timer den Reset übersteht.
3. Ob RAM einen Neustart übersteht (ramoops).
4. Ob 7.3.8 wirklich schuld ist; die Zahlen sind klein.
5. Ursache der stillen Lücken (126 ms Benutzermanager, 125 ms Compositor, 81–93 ms vor "screen").
6. Heutige pstore-Vorgaben von Fedora, Ubuntu und ChromeOS.
