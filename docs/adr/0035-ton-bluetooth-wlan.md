# 0035 – Ton, Bluetooth und WLAN

Status: Angenommen · 2026-11-29 (mit dem Besitzer besprochen)

## Kontext

Beize hat heute weder Ton noch Bluetooth noch WLAN (belegt im Code):

- Der Kernel baut keinen Soundtreiber, kein Bluetooth und kein WLAN (`kernel/config/`).
- Es gibt keine Rezepte für alsa-lib, PipeWire, WirePlumber, BlueZ oder iwd.
- Das Kontrollzentrum hält die Plätze für Lautstärke, Medien und Bluetooth frei
  (`control_center.rs`, „come with PipeWire and BlueZ (#17)“); `network.rs` kennt nur Kabel.
- **Firmware:** `bz` nimmt nur, was ein Modul in `modinfo` nennt (ADR 0015). Das reicht für die
  Intel-Chips nicht:
  - `btintel` nennt nur alte Firmware (`ibt-11-5`, `ibt-12-16`). Den Namen für neuere Chips
    setzt es zur Laufzeit zusammen (`btintel.c` ~2342–2380, `intel/ibt-%04x-%04x.sfi`).
  - `iwlwifi` nennt je Chipfamilie nur die höchste API (`IWL…_MODULE_FIRMWARE(…_API_MAX)`).
    Diese Datei gibt es in linux-firmware oft nicht; der Treiber probiert dann abwärts
    (`iwl-drv.c`). Die `.pnvm`-Datei je Familie nennt er gar nicht (`pnvm.c`).

  Bluetooth und WLAN wären auf dem PC des Besitzers stillschweigend ausgefallen.

Der Besitzer (29.11.): Ton, Bluetooth und WLAN zusammen, nativ, schnell und zuverlässig.
**Beize soll selbst wissen, ob alles da ist**, etwa ob ein Bluetooth-Treiber fehlt. Ihm sind
AirPods besonders wichtig: sie sollen schnell und beim ersten Versuch verbinden. Am Fernseher
dauert es manchmal drei Anläufe, wenn sie noch mit dem Handy verbunden sind. LAN bleibt sein
Weg, WLAN ist die Option.

Seine Hardware (Journal von 0.5.136, ASUS ROG Strix Z790-F Gaming WiFi):

| Teil | Chip | Treiber |
| --- | --- | --- |
| Buchsen hinten/vorn | SupremeFX ALC4080, per USB (`0b05:1a52`) | `snd-usb-audio`, UCM-Profil in alsa-ucm-conf (`USB-Audio.conf`) |
| HDMI/DP-Ton der RTX 3070 Ti | `10de:228b` | `snd-hda-intel`, HDMI-Codec |
| Intel-HDA | `8086:7a50` | `snd-hda-intel` |
| WLAN | Intel AX211, CNVi (`8086:7a70`) | `iwlwifi` (MVM) |
| Bluetooth | AX211, intern per USB (neuere Laptops per PCIe: `btintel_pcie`, nie erprobt) | `btusb` + `btintel` |

Vorbilder: **Fedora, GNOME, KDE und Ubuntu** nutzen PipeWire mit WirePlumber für Ton und
**BlueZ** für Bluetooth; einen zweiten ernsthaften Weg gibt es unter Linux nicht. Für WLAN
nutzt Fedora NetworkManager mit wpa_supplicant. Beize hat aber networkd (ADR 0011), und dazu
passt **iwd**: Intels WLAN-Dienst mit D-Bus-API. Er kann sich auf die Anmeldung beschränken
und networkd die Adressen überlassen (so dokumentiert von iwd); auf dem Steam Deck läuft er als
WLAN-Teil unter NetworkManager.

## Entscheidung

### 1. Ton: PipeWire

- **PipeWire 1.6** mit **WirePlumber 0.5** als Sitzungsverwalter, dazu `pipewire-pulse`
  (das PulseAudio-Protokoll, das fast alle Apps sprechen) und `pipewire-alsa` (für Apps, die
  nur ALSA können). Alle drei laufen als User-Units, die per Socket starten, wie bei Fedora.
  JACK kommt erst, wenn eine App es braucht.
- **libpulse** (nur die Client-Bibliothek aus PulseAudio 17, ohne Daemon): Browser (Brave,
  Firefox, Thunderbird) und Spiele spielen ihren Ton darüber ab. Die Shell nutzt sie ebenso
  (§5).
- **Echtzeit über rtkit**, wie Fedora (`Requires: rtkit`). PipeWire versucht in dieser
  Reihenfolge Limits, das Realtime-Portal und rtkit (`module-rt.c`). Das Portal leitet später
  installierte Apps in ihrer Sandbox an rtkit weiter (C3). Pauschale Echtzeit-Limits für alle
  Prozesse des Nutzers gibt es nicht (`-Drlimits-install=false`): rtkit gibt Echtzeit nur dem
  Thread, der sie erbittet, begrenzt und überwacht.
- **alsa-ucm-conf** für die Profile. Damit heißen die Buchsen des ALC4080 richtig
  („Lautsprecher“, „Kopfhörer vorn“) statt „Pro-Audio-Kanal 3/4“.
- WirePlumber nutzt Lua 5.5 aus einem eigenen Rezept (`-Dsystem-lua=true`), kein
  mitgebündeltes Unterprojekt: jede Quelle bleibt gepinnt und geprüft (ADR 0005). Gelinkt wird
  statisch, wie WirePlumber sein eigenes Unterprojekt linkt; im Image liegt kein Lua neben ihm.

### 2. Bluetooth: BlueZ

- **BlueZ 5.88** (`bluetoothd`) ist ein Systemdienst. Er startet nur, wenn ein Adapter da ist:
  über `bluetooth.target`, das die udev-Regel von systemd weckt (`99-systemd.rules:55`). Ohne
  Adapter läuft nichts. Ebenso weckt jede Soundkarte `sound.target` (`:60`).
- **Codecs:** SBC und mSBC (libsbc); **AAC** über fdk-aac-free (die Fassung, die Fedora
  ausliefert, Lizenz FDK-AAC), weil AirPods nur SBC und AAC können und AAC hörbar besser
  klingt; **LC3** (liblc3) für LE Audio und das Breitband-Headset-Profil neuer Kopfhörer.
  aptX und LDAC kommen nicht mit: AirPods brauchen sie nicht, und es sind Hersteller-Codecs.
- **Profile:** Musik über A2DP. Das Headset-Profil (HFP, für alte Headsets HSP; eigenes
  Backend von PipeWire wie in dessen Vorgabe, kein oFono) schaltet sich nur ein, solange eine App das Mikrofon nutzt (WirePlumbers
  automatischer Wechsel), danach zurück auf A2DP.
- **AirPods schnell und beim ersten Mal:** Beize übernimmt keine geratenen Werte. Was beim
  Verbinden passiert, solange die AirPods noch am Handy hängen, misst der Messbau auf der
  Hardware: `btmon` zeichnet jeden Versuch mit HCI-Fehlercode und Dauer auf. Danach wird die
  Ursache behoben. Kandidaten aus BlueZ: `PageTimeout` (Vorgabe 5,12 s; Hörer, die gerade ein
  Handy bedienen, antworten womöglich später), `FastConnectable`, `ReconnectAttempts`. Jede
  Änderung mit Beleg in `main.conf`.
- **Koppeln:** Die Shell meldet sich als Agent bei BlueZ an (`org.bluez.Agent1`), wie als
  Agent bei polkit (ADR 0031): mit `KeyboardDisplay` (zeigt Zahlen und nimmt sie, wie
  gnome-bluetooth) und als Standard-Agent, damit BlueZ sie auch fragt, wenn ein Gerät das
  Koppeln beginnt. Nur solange sie läuft, ist der Rechner koppelbar (BlueZ'
  `AlwaysPairable=false`), und fragen kann ein fremdes Gerät nur, solange die Liste offen ist:
  Sonst nimmt der Kernel nur Verbindungen gekoppelter an. AirPods koppeln ohne Frage („Just Works“, von uns begonnen); ein
  Handy fragt, ob es dieselbe Zahl zeigt; alte Tastaturen zeigen eine Zahl zum Abtippen,
  alte Headsets wollen eine PIN – jede Frage hat ihren Dialog, eine nach der anderen (BlueZ
  fragt einen Agenten nur einmal zugleich, `agent.c`). Ablauf wie gnome-bluetooths
  `setup_device`: koppeln, vertrauen, verbinden. Ein gekoppeltes Gerät darf seine Dienste
  ohne weitere Frage nutzen (`AuthorizeService` → vertraut), ein ungekoppeltes nicht: Wer
  koppelt, hat zugestimmt, wie bei macOS. Koppeln und Verbinden warten, so lange BlueZ
  braucht – es beendet sie mit eigenen Fristen (Agent 60 s, Page-Timeout); geht bluetoothd,
  antwortet der Broker. Die Shell weckt BlueZ nie per D-Bus-Aktivierung, sie folgt seinem
  Namen auf dem Bus.
- **Im Kontrollzentrum:** Der Knopf der Kachel schaltet ein und aus, der Rest der Kachel
  öffnet das Bluetooth-Modul (§5, „Module“). Es
  zeigt „My Devices“ – ein Druck verbindet oder trennt – und, wie die Schnelleinstellungen
  von Windows 11, „Nearby Devices“: ein Druck koppelt. Solange das Modul offen ist, sucht der
  Adapter und ist für andere sichtbar, wie die Bluetooth-Einstellungen von macOS und GNOME,
  solange sie offen sind. Geräte ohne eigenen Namen fehlen (für Menschen nur eine Adresse,
  wie bei macOS und Windows), die nächsten stehen oben (nach Signal), höchstens acht, bis das
  Facelift die Liste scrollen lässt. „Gerät vergessen“ kommt mit den Einstellungen.
- **Ausgeschaltet bleibt ausgeschaltet**, auch über Neustarts, wie bei GNOME: Aus sperrt den
  Funk in rfkill (gsd-rfkill), systemd-rfkill merkt es sich, und BlueZ schaltet ein
  gesperrtes Gerät nicht ein (`PowerState` „off-blocked“). rfkill ist Hardware; die Shell
  fasst sie nicht an (§6.3), sie bittet `beize-wireless` (§7, „Funk aus“). An hebt die Sperre
  auf, und BlueZ schaltet den Adapter selbst ein (`btd_adapter_restore_powered`); einen
  Adapter, der ohne Sperre aus ist, schaltet die Shell über `Powered` ein (GNOME ebenso).
- **Rechte** (Besitzer, 30.11.: was die Leute wirklich tun; meist ein Konto, das Administrator
  ist, ADR 0019):

  | Handlung | Admin, Standardnutzer, Gast | SSH-Sitzung | Vorbild |
  | --- | --- | --- | --- |
  | Ein/Aus, suchen, koppeln, verbinden, trennen | ja, nie mit Passwort | darf es über `org.bluez`, bekommt aber keine Frage gestellt (kein Agent): nur Geräte ohne Frage | macOS (Bluetooth nie mit Admin-Passwort, auch als Gast); Fedora, Ubuntu, Arch (BlueZ' `bluetooth.conf`: jeder lokale Nutzer) |
  | Kopplungen gelten für alle Konten | – | – | macOS (systemweit), BlueZ (`/var/lib/bluetooth`) |
  | Die Fragen eines Geräts beantworten | wer an diesem Bildschirm angemeldet ist (die Shell ist der Agent) | nein | GNOME Shell, macOS |

  Enger als Upstream (etwa SSH aussperren) ginge nur über einen eigenen Vermittler mit polkit,
  den keine Distribution hat; das bleibt bei BlueZ' Regel.

### 3. WLAN: iwd mit networkd

- **iwd** meldet an (WPA2/WPA3, auch WPA-Enterprise wie eduroam), **networkd** vergibt die
  Adressen über dieselbe Art Datei wie fürs Kabel (`80-beize-wlan.network`). iwd konfiguriert
  selbst nichts (`EnableNetworkConfiguration=false`). Damit läuft jede Verbindung über einen
  Weg, und `network.rs` liest WLAN aus derselben Quelle wie heute das Kabel.
- **Kabel geht vor:** Ethernet bekommt die Routen-Metrik 100, WLAN 600, wie bei
  NetworkManager. Steckt das Kabel, läuft alles darüber, auch wenn WLAN verbunden bleibt.
- Gespeicherte Netze legt iwd systemweit unter `/var/lib/iwd` ab, nur für root lesbar, wie
  macOS das WLAN im System-Schlüsselbund. Mit iwd spricht nur der Dienst `beize-wireless`,
  der jede Handlung bei polkit prüft (§7); die Shell fragt ihn.
- `iwd.service` startet nur, wenn es ein WLAN-Gerät gibt. Das macht eine udev-Regel, nach dem
  Vorbild von systemds Regel für `bluetooth.target`.

### 4. Firmware: was der Treiber wirklich lädt (ändert ADR 0015)

Zu `modinfo` kommen zwei Regeln, beide in `bz` und je mit Test:

1. **Versionierte Firmware fehlt:** Gibt es `<familie>-<N>.ucode` nicht, nimmt `bz` die
   höchste vorhandene niedrigere Version mit der `.pnvm` der Familie. Das ist genau das
   Abwärtsprobieren von `iwlwifi` (`iwl-drv.c`), nur zur Bauzeit.
2. **Namen, die der Treiber zur Laufzeit bildet,** stehen als Muster im Rezept von
   linux-firmware, jedes mit Grund und der Quellzeile des Treibers, z. B. `intel/ibt-*` für
   `btintel`. Ein Muster ohne Treffer bricht den Bau, so wie heute ein `omit` ohne Treffer.

Den alten Teil von iwlwifi (DVM: Chips der Serien 1000 bis 6000, aus der Zeit vor 2013) baut
Beize nicht: Diese Rechner erfüllen x86-64-v3 nicht und starten Beize ohnehin nicht. Das spart
die Firmware für sie.

### 5. Die Shell: direkt an den Diensten

- **Ton über libpulse:** Lautstärke, Stumm, Ausgabe wählen (Lautsprecher, Kopfhörer, HDMI,
  AirPods), **Eingang wählen** (Mikrofon, Line-in, Headset; ergänzt 12.12., nachdem der Besitzer
  auf 0.5.137 sein Mikrofon nirgends wählen konnte) und Ereignisse, wenn sich etwas ändert. Ein
  Eingang ist eine Source, je Anschluss wie bei den Ausgaben; der Monitor eines Sinks ist keiner
  (GNOME und macOS zeigen nur Mikrofone und Line-ins). Gewählt wird wie die Ausgabe: Anschluss,
  dann `pa_context_set_default_source`; WirePlumber merkt sich die Wahl und verschiebt, was
  aufnimmt. **Bluetooth-Kopfhörer spielen, sobald sie verbinden,** wie bei macOS: Ein Sink von
  BlueZ (`bluez_output.*`), der kommt, während die Shell läuft, wird Vorgabe; gehen sie, fällt
  WirePlumber auf die zuvor gewählte Ausgabe zurück (auf 0.5.137 belegt: nach dem
  Verbindungsabbruch „40 % on EDIFIER M60“). WirePlumber allein tut das nicht, solange der Nutzer
  einmal eine Ausgabe gewählt hat (`default.configured.audio.sink` geht vor; auf 0.5.137 spielten
  verbundene AirPods deshalb nicht). Ihr Mikrofon wird nicht von selbst Eingang: Aufnehmen schaltet
  sie ins Headset-Profil, das schlechter klingt (§2); wer es will, wählt es im Modul. GNOME Shell (libgvc) und KDE (plasma-pa)
  gehen denselben Weg. Ein eigener Weg über libpipewire müsste nachbauen, wie WirePlumber die
  Lautstärke auf Gerät und Knoten verteilt; über `pipewire-pulse` ist genau das der
  meistgetestete Pfad des Linux-Desktops. libpulse hängt am Ereigniskreis der Shell (`turn()`,
  eine Quelle mehr): `pa_mainloop_api` über `turn()`, wie libpulses `pa_glib_mainloop` es
  GNOME und KDE auf ihre GLib-Schleife legt – ohne Thread; libpulses Deskriptoren sind Wachen
  des `dispatch`, seine Zeitgeber dessen Frist. Eine Ausgabe ist ein Sink, oder je Anschluss
  eines Sinks mit mehreren (Lautsprecher und Kopfhörer einer Karte) ein Eintrag, wie GNOME sie
  listet; ein Anschluss ohne Stecker ist keine. Geht der Server (pipewire-pulse beendet) oder ist er
  nicht erreichbar, verbindet die Shell neu – wie libgvc –, nach der einen Regel für Dienste
  (unten, „Kein Client gibt einen Dienst auf“); vorher gab sie auf, wenn der neue Versuch vor
  der ersten Antwort scheiterte, und hatte bis zum nächsten Kontrollzentrum keinen Ton.
- **Die Shell spricht ab der Anmeldung mit `pipewire-pulse`** (wie GNOME Shell): PipeWire und
  WirePlumber laufen also in jeder Sitzung, nicht erst mit der ersten App. Das legte drei
  Fehler frei, die nur auftreten, wenn PipeWire vor bluetoothd oder in einer Sandbox
  verbindet; jeder ist ein eigener Upstream-Fix, den Beize trägt, bis Upstream ihn hat
  (`recipes/patches/README.md`): `pipewire-pulse.socket` legt `%t/pulse` mit 0700 an
  (libpulse ändert den Modus sonst selbst und scheitert, wo `/run/user` schreibgeschützt
  ist); kein Warnen, solange bluetoothd nicht läuft (PipeWire wartet darauf ohnehin); GLibs
  Objektmanager gibt Proxys aus `InterfacesAdded` ein Ziel, und PipeWires BLE-MIDI nimmt
  „AlreadyExists“ als registriert.
- **Systemklänge** liegen einmal im Sample-Cache von `pipewire-pulse`
  (`pa_context_play_sample`, so spielt libcanberra unter GNOME): sofort hörbar, nichts wird je
  Klang neu gelesen oder dekodiert. Welche Klänge es gibt und wie sie klingen, entscheidet das
  Facelift.
- **Bluetooth über D-Bus** mit sd-bus aus `beize-systemd`, wie heute logind und polkit:
  BlueZ `org.bluez` (ObjectManager, Adapter1, Device1, Agent1). **WLAN über
  `beize-wireless`** (Varlink, §7), der iwd `net.connman.iwd` hält. Die Shell fragt nie ab,
  sie hört auf Signale und Abonnements.
- **Wie jedes Modell eines Dienstes gebaut ist** (Bluetooth, WLAN, Medien, Ton):
  - Einmal ganz lesen (`GetManagedObjects`, die Sink-Liste), nachdem das Abonnement steht;
    danach nur die Meldungen, je Objekt und Feld. Nie ein ganzes Abbild neu holen, weil sich
    eins geändert hat: libpulse fragt den einen Sink per Index (wie libgvc), Karten abonniert
    die Shell gar nicht (eine geänderte Route meldet pipewire-pulse auch am Sink,
    `manager.c`).
  - Das Modell hält nur, was gezeigt wird, in festen Typen, und sagt je Feld, ob es sich
    geändert hat. Alles andere (Signalstärke, Werbedaten einer Suche) geht ohne Kopie vorbei
    und löst nichts aus. So zeichnet die Shell nur, wenn sich etwas Sichtbares ändert.
  - Listen bewegen sich nie unter dem Zeiger: Gekoppeltes nach Name, Gefundenes in der
    Reihenfolge des Findens, nicht nach Signalstärke.
  - Ein Dienst wird über seinen Busnamen verfolgt, nie per Aktivierung geweckt; kein Aufruf
    blockiert die Bildschleife (lange Aufrufe warten auf die Fristen des Dienstes).
  - Das Modell ist eine Bibliothek ohne Oberfläche (`beize-systemd::bluez`): Die
    Einstellungen-App nimmt dasselbe Modell und hört dieselben Signale, beide zeigen jede
    Änderung im selben Moment – wie GNOME Shell und GNOMEs Einstellungen je
    gnome-bluetooths Client halten. Agent ist nur die Shell: BlueZ fragt den Standard-Agenten
    auch für Kopplungen anderer Programme, jede Frage des Systems kommt in einen Dialog.
- **Abgewogen** (Stand 29.11.2026):

  | Weg | Für | Gegen |
  | --- | --- | --- |
  | **libpulse über `pipewire-pulse`** (gewählt) | GNOME, KDE und COSMIC (Rust, `libpulse-binding` neben `pipewire-rs`) gehen ihn; Lautstärke, Ausgabe und Ereignisse so, wie es jede App sieht; libpulse ist für die Apps ohnehin im Image | eine C-Bibliothek |
  | `pipewire-rs` allein (freedesktop, 0.10) | direkt am Graphen | Lautstärke auf Gerät/Route und Knoten müsste nachgebaut werden, wie WirePlumbers `mixer-api` sie verteilt: eigener Code ohne Vorbild |
  | `pulseaudio` (reines Rust, 0.3) | keine C-Bibliothek | das Protokoll neu geschrieben, jung; libpulse braucht das Image trotzdem |
  | WirePlumber-Bindungen für Rust | — | eine Version 0.0.1 von 2023 |

  Die Shell bindet libpulse wie sd-bus in `beize-systemd` mit wenigen eigenen FFI-Aufrufen an
  (Kontext, Abonnement, Ausgaben, Lautstärke, Stumm, Vorgabe-Ausgabe, Samples), ohne
  zusätzliches Crate. Für die Reaktion zählt: Ton fließt nie durch die Shell, nur
  Steuerbefehle. Beim Ziehen des Reglers geht jeder neue Wert sofort hinaus, und die Anzeige
  folgt dem Finger, nicht der Antwort.
- **Helligkeit** (die Zeile über der Lautstärke, „Display“ wie macOS):
  - **Externe Monitore über DDC/CI** (VCP-Code 0x10) auf dem I²C-Bus des Anschlusses, wie KDE
    Plasma 6, die Monitor-API von Windows und MonitorControl auf macOS. Es setzt ihn der Dienst
    **`beize-brightness`** (§6.3; Varlink, ein Prozess je Verbindung wie `beize-devices`).
  - **Ein Bildschirm, der sich nicht stellen lässt, hat keine Zeile** (Besitzer, 11.12.: „einfach
    weg, nicht nur grau“) – anders als jede andere Kachel. Das gilt für Monitore ohne oder mit
    abgeschaltetem DDC/CI und für **HDMI an NVIDIA-Karten**: mit der GSP-Firmware legt nouveau
    dort keinen I²C-Bus an (`nvkm/subdev/i2c/gm200.c`), nur DisplayPort hat einen (AUX). Der
    Dienst sagt das ab der Anmeldung und bei jedem An- und Abstecken (udev), damit beim Öffnen
    nichts springt; die Stufe liest die Shell bei jedem Öffnen neu, weil ein Monitor seine eigenen
    Tasten nicht meldet.
  - **Eigener Weg statt libddcutil:** gebraucht werden zwei Nachrichten fester Form (lesen,
    setzen). ddcutil sind rund 148.000 Zeilen C mit GLib und jansson.
  - **Welcher Bus:** nur der, den der Kernel am Anschluss nennt (`/sys/class/drm/card*-*/i2c-*`
    oder `ddc`), nie durch Probieren: am SMBus des Mainboards hängen Speicherriegel und
    Spannungsregler. Die udev-Regel gibt der Gruppe des Dienstes nur die Busse der Grafikkarte.
    nouveau hängte den Bus von DisplayPort an keinen Anschluss (`kernel/patches/0004`).
  - Ein Monitor nimmt nur etwa alle 50 ms einen Befehl an. Der Regler schickt deshalb immer
    den neuesten Wert, sobald der vorige angekommen ist: ein Ereignis, kein Timer.
  - **Eingebaute Bildschirme** (`/sys/class/backlight`, gesetzt durch logind `SetBrightness`, wie
    GNOME und KDE) kommen mit den Grafiktreibern für Laptops: Beize baut bisher nur nouveau.
  - **Rechte:** eine polkit-Aktion, `io.beize.brightness.control`, nie mit Nachfrage:

    | Handlung | an diesem Bildschirm angemeldet | SSH, andere Sitzung | Vorbild |
    | --- | --- | --- | --- |
    | Helligkeit lesen und setzen | ja | nein | logind (`SetBrightness` nur aus der Sitzung im Vordergrund) |
- **Tasten:** Die Lautstärke- und Stummtasten (`XF86Audio…`) gibt der Compositor an die Shell
  (`beize_shell_v1.volume_key`), mit jeder Umschalttaste, auch über Vollbild und Dialoge, wie
  macOS. Ein Druck ist ein Sechzehntel, wie die 16 Stufen von macOS; lauter hebt Stumm auf.
  Gehaltene Tasten wiederholen noch nicht (der Compositor wiederholt keine Tasten; kommt mit
  der Rückmeldung). Die Rückmeldung auf dem Bildschirm gestaltet das Facelift.
- **Wann die Lautstärke-Anzeige erscheint** (entschieden 13.12., gebaut 14.12. als Regel 1 aus
  STATUS „Als Nächstes“ 0; Besitzer: nach der Ursache, nicht nach dem Wert; 0.5.141 zeigte sie beim Start der Sitzung, weil WirePlumber die gespeicherte Lautstärke
  wiederherstellte und die Shell jede Änderung des Werts zeigte):
  - **Die Regel:** Sie erscheint, wenn sich die Lautstärke oder Stumm der gewählten Ausgabe
    ändert und die Änderung **vom Nutzer gewollt** ist – außer er zieht gerade an Beizes Regler.
    Dazu die Tasten selbst, auch an der Grenze (100 % und lauter), wie macOS. Nie für einen
    Anfangswert: der erste Wert eines Geräts ist keine Änderung.
  - **Woher „vom Nutzer gewollt“ kommt:** aus PipeWire selbst. Jede Route eines Geräts trägt
    `save` – „vom Nutzer verlangt, der Session-Manager soll es speichern“; WirePlumber speichert
    genau deshalb nur solche Änderungen (`state-routes.lua`). Gesetzt wird es von den Tasten eines
    Bluetooth-Geräts über AVRCP (`bluez5-device.c`: „changes from the headset as requested by the
    user“) und von jeder App über `pipewire-pulse` (`pulse-server.c`); nicht gesetzt vom
    Wiederherstellen (`apply-routes.lua`, `state-routes.lua`) und vom Stummschalten beim
    Umstecken (`automute-alsa-routes.lua`). Kein Patch, kein Raten über Zeit oder Werte.
    Vorbild ist Androids `FLAG_SHOW_UI`: wer die Lautstärke ändert, sagt, ob sie gezeigt wird.
  - **Ein Ort:** `save` liest nur das Ton-Modell der Shell. Es meldet der Oberfläche eine
    Änderung der Lautstärke mit „vom Nutzer gewollt: ja/nein“; woraus das abgeleitet ist, sieht
    die Oberfläche nicht. Kommt später eine bessere Quelle (etwa ein eigenes Signal von BlueZ),
    ändert sich nur diese eine Ableitung.
  - **Weg:** über das Pulse-Protokoll ist `save` nicht zu sehen. Die Shell liest dafür die
    Routen der Geräte zusätzlich direkt bei PipeWire, nur lesend; alles andere bleibt bei
    libpulse (oben). Apps ändert das nichts. **Gebaut als eigener Client von PipeWires
    nativem Protokoll** (`os/beize-shell/src/sound/routes.rs`, reines Rust, kein `unsafe`):
    Hallo, Registry, jedes Gerät binden, seine `Route` abfragen, Pings beantworten – sechs
    Arten Nachrichten aus PODs. Abgefragt wird, sobald die Info eines Geräts sagt, dass sich
    seine Routen änderten (wie WirePlumber): ein Abo (`SubscribeParams`) brächte bei Geräten,
    die WirePlumber anlegt, keine Änderung (PipeWire fragt sie asynchron und reicht die
    Antwort an keinen Abonnenten weiter, `impl-device.c` `emit_params`; im Smoke gesehen). Verworfen: libpipewire über FFI (die Aufrufe sind Makros und
    Inline-Funktionen über Vtables, die nachgebaut werden müssten, dazu eine zweite
    Ereignisschleife neben libpulses) und `pipewire-rs` (bindgen und libclang im Buildroot für
    eine Handvoll Nachrichten). Das Protokoll ist Version 3, stabil seit PipeWire 0.3; was
    der Client nicht kennt, überliest er. Die Verbindung folgt der Regel für Dienste
    (`beize_varlink::retry`); ohne sie zeigen nur die Tasten die Anzeige. Zugeordnet wird
    über die Eigenschaften, die pipewire-pulse jeder Senke gibt: `device.id` und
    `card.profile.device` nennen Gerät und Route. Gewollt ist eine Änderung, wenn eine
    Ausgabe-Route mit `save` auf demselben Anschluss (`index`) andere Lautstärke oder Stumm
    meldet; die erste Meldung einer Route ist keine Änderung, ein Wechsel des Anschlusses auch
    nicht. Senken ohne Route – virtuelle, oder ohne aktiven Anschluss (dann setzt
    pipewire-pulse nur die Lautstärke des Knotens) – zeigen die Anzeige nur über die Tasten. Smoke `sound`:
    `pactl` (eine App) zeigt sie, `pw-cli` setzt die Route wie WirePlumber ohne `save` und
    zeigt sie nicht (mit dem alten Code rot).
  - **Lücken:** `save` gehört bei ALSA zum Anschluss, nicht zur einzelnen Änderung
    (`ACP_PORT_SAVE`, gesetzt mit jeder gewollten Änderung, gelöscht von WirePlumbers
    Wiederherstellen): ein Drehknopf, der über den ALSA-Mixer meldet (oder alsamixer), zeigt
    die Anzeige also nach einer gewollten Änderung an diesem Anschluss, nach dem
    Wiederherstellen nicht. Viele Knöpfe senden Medientasten (dann zeigen es die Tasten) oder
    regeln analog (dann sieht kein System etwas). Bluetooth setzt `save` bei jeder Lautstärke,
    die das Gerät meldet (`bluez5-device.c`), auch beim Wechsel des Codecs oder wenn Kopfhörer
    eine wiederhergestellte Lautstärke anders gerundet zurückgeben: dann erscheint sie
    vielleicht ungewollt – mit AirPods beim Besitzer zu prüfen. Kein Gerät dafür im Smoke.
- **Medien über MPRIS** (`beize-systemd::mpris`, Sitzungsbus): Die Shell folgt den Namen
  `org.mpris.MediaPlayer2.*` und liest je Spieler einmal alles, danach nur `PropertiesChanged`;
  einen ObjectManager wie bei BlueZ kennt MPRIS nicht. Gezeigt wird, wer zuletzt zu spielen
  begann, auch pausiert, wie „Jetzt läuft“ von macOS: die Knöpfe wechseln nie unter dem
  Zeiger den Spieler. Gestoppt gilt als „Not Playing“. Die Kachel (2 × 2) zeigt App-Symbol,
  Titel, Interpret und zurück, Start/Pause, weiter; was der Spieler nicht kann, ist
  ausgegraut. **Kein Cover:** das ist ein Bild von beliebigen Webseiten, und die Shell
  dekodiert keins (§6.3); GNOME nimmt dafür einen abgeschotteten Dienst (glycin). Titel sind
  fremder Text: eine Zeile, höchstens 200 Zeichen, nie im Journal. Rechte braucht nichts
  davon: der Sitzungsbus gehört dem Nutzer.
- **Medientasten** (`XF86AudioPlay`, Pause, Stop, Next, Prev) gehen wie die Lautstärke über den
  Compositor (`beize_shell_v1.media_key`) an den gezeigten Spieler. Kopfhörer kommen denselben
  Weg: BlueZ macht aus AVRCP Tastendrücke (uinput).
- **Der Regler** im Kontrollzentrum, wie die Ton-Kachel von macOS 26 (Besitzer, 1.12.): Titel
  „Sound“ über dem Regler, links das kleine Lautsprecher-Symbol ohne Scheibe, rechts das
  laute, am Ende der Knopf für die Ausgaben (öffnet ihr Modul, auch bei nur einer Ausgabe,
  wie macOS). Ein Druck auf den kleinen Lautsprecher schaltet stumm, die Lautstärke bleibt
  stehen, ein zweiter hebt es auf – das hat macOS nicht (dort nur die Stummtaste), Vorbild
  ist der Lautsprecher der Schnelleinstellungen von Windows 11; stumm ist er durchgestrichen.
  Ein Druck oder Ziehen auf dem Regler setzt die Lautstärke, die Anzeige folgt dem Finger.
  Beim Ziehen geht immer nur ein Wert hinaus; der neueste wartet, bis der Server geantwortet
  hat (ein Ereignis, kein Timer). Der Knopf liegt als weiße Kapsel auf dem Balken, auch in
  Ruhe, wie im Ton-Modul von macOS 26 (Besitzer nach 0.5.138: ohne Knopf fehlte der Griff;
  das ersetzt „in Ruhe nur der Balken“). Beim Ziehen steht der Wert in einer Kapsel über dem
  Knopf, nur die Zahl ohne „%“, mit minimalem Schatten (zur Bewertung des Besitzers,
  `BUBBLE_SHADOW`); sie wandert mit und blendet ein (0,1 s) und aus (0,15 s), die Werte von
  Alt+Tab und dem Menü (ADR 0032). Vorbild ist Windows 11, dessen Regler den Wert über dem
  Daumen zeigt; macOS und GNOME zeigen keinen Wert, iOS keinen Knopf. Der Besitzer will die
  Zahl sehen, aber nur, solange er zieht.
- **Module** (Besitzer, 1.12., macOS 26: „auf ein Objekt klicken, um weitere Optionen zu
  zeigen“): Was mehr zeigt als eine Kachel – Bluetooths Geräte, die Ausgaben, WLANs Netze
  (Schritt 4.5) –, öffnet ein Modul über dem Kontrollzentrum: Titel und Zeilen, so breit wie
  das Raster und an seiner Stelle; das Raster weicht, das Kontrollzentrum behält seine Größe,
  außer das Modul ist höher. Eines zugleich; ein Klick daneben oder Escape führt zurück zum
  Raster (das Modul schrumpft in seine Kachel, das Öffnen rückwärts), erst ein zweiter schließt
  das Kontrollzentrum, wie macOS (Besitzer nach 0.5.138). Der Compositor hält dafür das Popup
  (`beize_shell_v1.hold_outside`) und meldet den Druck daneben (`pressed_outside`), statt den
  Grab zu beenden. Seit 12.12. (vorgezogen aus dem Facelift): das
  Modul wächst aus der Kachel, die es öffnet (Feder 0,25 s ohne Federn wie das Öffnen an Ort,
  ADR 0032; der Inhalt blendet in der zweiten Hälfte ein), im Kopf der Schalter des Funks
  (Bluetooth, WLAN), die Zeile unter dem Zeiger hell; das Ton-Modul trägt den Regler und
  „Output“/„Input“, das Netzwerk-Modul WLAN (oder warum es keins gibt) und Ethernet – die
  Netzwerk-Kachel öffnet es immer, auch ohne WLAN-Gerät (auf 0.5.137 tat sie ohne
  `beize-wireless` nichts).
- Kacheln im Kontrollzentrum, im Layout des Besitzers (28.10., wie macOS 26):
  - Netzwerk oben links (2 × 1), mit WLAN;
  - darunter Bluetooth (2 × 1), Geräte im Modul;
  - rechts der Medienspieler (2 × 2, über MPRIS);
  - darunter Hell/Dunkel als Kreis;
  - dann Helligkeit (wenn der Bildschirm es kann) und Lautstärke als Zeilen über alle vier
    Spalten, die Lautstärke mit dem Knopf für die Ausgabewahl am Ende.

  Symbole aus Phosphor, so nah an der Bedeutung wie möglich, keine Apple-Symbole (VISION).
  Hier wird nur die Funktion gebaut; Aussehen und Bedienung macht Phase D.

### 6. Beize weiß, was da ist

Jedes Gerät durchläuft eine Kette: **Hardware da → Treiber gebunden → Firmware geladen →
Dienst sieht es → nutzbar.** Beize prüft die Kette an drei Stellen:

1. **Beim Bauen:** Jede Firmware, die ein Treiber anfordert, liegt im Image, oder der Bau
   bricht (§4). `bz hw-check <journal>` prüft neben PCI auch USB-Geräte: Das Journal nennt
   sie mit `idVendor`/`idProduct` (`CONFIG_USB_ANNOUNCE_NEW_DEVICES`, wie Fedora). Ein
   Treiber, der nach Klasse geht (USB-Audio, HID), entscheidet erst beim Start; das Journal
   kennt die Klassen der Schnittstellen nicht.
2. **Im Smoke**, mit den Testgeräten des Kernels, so wie sich die Projekte selbst testen:
   - Ton: eine emulierte HDA-Karte (`intel-hda` + `hda-duplex`, `-audiodev none`), derselbe
     Treiber wie auf dem PC des Besitzers;
   - Bluetooth: zwei virtuelle Controller über `hci_vhci` (BlueZ' `btvirt`); bluetoothd
     schaltet sie ein, PipeWire meldet A2DP und das Headset-Profil mit SBC, AAC und LC3 an.
     Die Shell findet in ihrer Liste den anderen Controller und koppelt ihn per Druck, wie
     BlueZ' Funktionstest zwei Rechner koppelt (`test_agent_pair_bredr`): Die Shell fragt
     nach der Zahl, auf der Gegenseite sagt `beize-bluetooth-peer` (nur Test-Medium) als
     Standard-Agent ja zur selben Zahl – beide Controller hängen an einem bluetoothd, und der
     fragt jeden Agenten nur einmal zugleich. Danach ist das Gerät vertraut und verbunden;
     der Knopf schaltet aus und wieder ein;
   - WLAN: zwei Funkgeräte über `mac80211_hwsim`, eins als Zugangspunkt von iwd (so testet iwd
     sich selbst). Das andere meldet sich mit einem gespeicherten Netz an, networkd gibt ihm
     die Adresse hinter dem Kabel (Metrik 600 gegen 100).
3. **Im laufenden System:** `beize-devices` (unten) schaut in `/sys` nach Ton-, Bluetooth- und
   WLAN-Geräten und GPUs, so wie `lspci -k` sie liest. Die ersten drei zeigt die Shell, auf die GPUs
   wartet der Aufseher der Anmeldung (ADR 0036 §1.2). Die Kachel steht immer da (ADR 0028
   §5); ohne Hardware ist sie ausgegraut, „Not Available“. Bricht die Kette ab, sagt sie, woran – wie der Geräte-Manager von Windows
   („Für das Gerät sind keine Treiber installiert“, Code 28; „Das Gerät kann nicht gestartet
   werden“, Code 10):
   - **Hardware:** eine PCI-Funktion oder ein USB-Gerät dieser Art, erkannt am Treiber, der es
     nehmen würde (sein Ort im Kernel-Baum: `sound/`, `drivers/bluetooth/`,
     `drivers/net/wireless/`), sonst am Klassencode (PCI 0401/0403, 0280, 0d11; USB-Schnittstelle
     Audio Control, Bluetooth). Geräte nur des Kernels (QEMU, `hci_vhci`, `mac80211_hwsim`)
     haben keinen Bus: ihr Klassengerät ist die Hardware. Eine GPU ist eine DRM-Karte (Treiber
     unter `drivers/gpu/drm/`, PCI 0300, 0302, 0380), nie das Bild der Firmware: Dessen Karte hängt
     unter derselben PCI-Funktion (`sysfb_parent_dev`) und wird am Treiber erkannt.
   - **„Starting…“:** Ein Treiber nimmt es, noch ist nichts angemeldet, und udev arbeitet noch an
     seinen Ereignissen (`/run/udev/queue`, wie `udevadm settle`). Eine GPU ist erst da, wenn udev
     auch ihre Karte bearbeitet hat: Vorher gibt logind sie niemandem.
   - **„No Driver“:** Kein Modul nimmt das Gerät. Das sagt libkmod über die Alias-Suche, mit
     der udev Module lädt (`lspci -k`: „Kernel modules“).
   - **„Can't Start“:** Ein Treiber nimmt es, udev ist fertig, aber kein Gerät ist angemeldet (Soundkarte,
     `hciN`, WLAN-PHY). So sieht ein Treiber aus, der aufgegeben hat: iwlwifi gibt das Gerät
     frei, wenn die Firmware fehlt (`iwl-drv.c`, `device_release_driver`), snd-hda-intel bleibt
     ohne Karte gebunden, wenn die Erkennung scheitert (`azx_probe_continue`). **Dass es die
     Firmware war, steht nur im Log des Kernels** (iwlwifi: „no suitable firmware found!“,
     btintel: „Failed to load Intel firmware file“), nicht in `/sys`; die Shell nennt es darum
     nicht „Firmware fehlt“. „Direct firmware load … failed“ allein beweist nichts: iwlwifi
     probiert Versionen abwärts, Fehlversuche gehören dazu. Dass jede Firmware, die ein Treiber
     anfordert, im Image liegt, sichert §4 beim Bau.
   - **Dienst:** Das letzte Glied prüft jede Kachel mit ihrem Dienst (Schritt 4: libpulse,
     BlueZ, iwd). Ein Bluetooth-Controller, dessen Firmware scheiterte, ist in `/sys`
     angemeldet, aber BlueZ bekommt ihn nie: Der Kernel meldet ihn erst nach dem Setup
     (`hci_power_on`, `mgmt_index_added`).

   **Wer die Kette liest: ein Systemdienst, nicht die Shell.** Die Shell ist nur Oberfläche;
   was Kernel und Hardware anfasst, macht ein Dienst, den sie fragt – wie macOS (das
   Kontrollzentrum fragt coreaudiod, bluetoothd, IOKit über XPC), Windows (Geräte-Meldungen
   und Gerätestatus vom Plug-and-Play-Dienst) und ChromeOS (die Oberfläche spricht nur über
   D-Bus mit shill, BlueZ, cras, powerd). GNOME Shell und plasmashell lesen udev selbst, laufen
   aber ganz ohne Sandbox. **`beize-devices`** (Systemdienst, per Socket gestartet,
   `DynamicUser=`, ohne Rechte) hört auf udev (sd-device: `pci`, `usb`, `sound`, `bluetooth`,
   `ieee80211`, `drm`), fragt libkmod und gibt die Kette über **Varlink** weiter (wie networkd die
   Netz-Kachel versorgt; Abonnement mit `more`, also Ereignisse, nie Abfragen per Timer). Nur
   er braucht, was udev verlangt: `AF_NETLINK` im Haupt-Netz-Namensraum (udev sendet nur dort,
   `device-monitor.c`; Gegenprobe im Smoke: mit `PrivateNetwork=` kommt kein Ereignis an) und
   Lesen von `/usr/lib/modules`. Die Shell behält ihre volle Sandbox (`PrivateNetwork=yes`,
   nur `AF_UNIX`, `ProtectKernelModules=yes`). Was er von Nutzern liest (Varlink), läuft durch
   einen Fuzz-Einstieg.

   Ein Prozess je Verbindung (`Accept=yes`, `MaxConnectionsPerSource=16`), wie systemd seine
   eigenen Varlink-Dienste betreibt (`systemd-creds`, `systemd-sysext` …) und wie Beizes
   Konten- und Update-Dienst: kein geteilter Zustand, kein Daemon ohne Abonnenten; er lebt,
   solange die Shell verbunden ist. Typen, Protokoll und der Client der Shell liegen in einer
   Bibliothek (`beize-devices`), beide Seiten werden zusammen gebaut und getestet. Endet ein
   Abonnement, das schon geantwortet hat (Dienst beendet), fragt die Shell einmal neu; endet es
   vor der ersten Antwort, ist der Dienst kaputt (Journal), und die Shell fragt nicht im Kreis.
   Zur Wartung zeigt `varlinkctl call --more /run/beize-devices/io.beize.Devices
   io.beize.Devices.Watch '{}'` die Kette ohne Shell; `varlinkctl list-sockets` findet den
   Dienst (`XAttrListen=`). Dieselbe Regel gilt für alles mit Hardware: auch DDC/CI für die
   Helligkeit externer Monitore (§5) geht über einen Dienst, nie über `/dev/i2c-*` aus der Shell.

   Hardware da, aber ihr Dienst hat sie nicht (BlueZ ohne Adapter, kein Ton-Server): die Kachel
   ist ausgegraut, „Not Available“.

### 7. WLAN und Funk: ein Dienst, Rechte je Handlung

**Rechte** (Besitzer, 1.12.; gedacht für den echten Fall: meist ein Konto, das Administrator
ist, ADR 0019):

| Handlung | Administrator | Standardnutzer | Gast | ohne Sitzung am Platz (SSH) | Vorbild |
| --- | --- | --- | --- | --- | --- |
| Netze sehen, verbinden, trennen | ja | ja | ja | nein | macOS; NetworkManager `network-control` |
| Neues Netz mit Passwort, für alle gespeichert | ja | ja | ja | nein | macOS (System-Schlüsselbund) |
| Gespeichertes Netz vergessen | ja | Admin-Passwort | nein | nein | NetworkManager `settings.modify.system` |
| WLAN oder Bluetooth aus, über Neustarts | ja | ja | ja | nein | NetworkManager `enable-disable-wifi`, gsd-rfkill |
| **Gespeichertes Passwort ansehen** | **Admin-Passwort, auch für sich selbst** | Admin-Passwort | nein | nein | macOS (Schlüsselbund) |
| Hotspot, DPP, WPS, Ad-hoc | gibt es nicht | – | – | – | keine Oberfläche dafür |

Den Gast als eigene Art Konto gibt es noch nicht (ADR 0019 kennt Administrator und Standard);
kommt er, bekommt er eine Gruppe und die polkit-Regel eine Zeile.

**Warum ein Dienst:** iwd kennt keine Rechte je Handlung. Seine Bus-Regel (`iwd-dbus.conf`)
lässt jedes Mitglied von `netdev` oder `wheel` jede Methode rufen, polkit fragt es nie. Wer
`netdev` hätte, käme sogar ohne Admin an das gespeicherte Passwort: DPP
(`DeviceProvisioning.StartConfigurator`) schickt die Einstellungen des verbundenen Netzes mit
Passphrase an ein Gerät, das man mitbringt (`dpp.c` ~4536, `dpp-util.c` ~294). Darum spricht
**nur `beize-wireless`** mit iwd, die Konten sind in keiner dieser Gruppen. Er bietet genau
die Handlungen der Tabelle an und prüft jede bei polkit – wie NetworkManager (eine
polkit-Aktion je Handlung) und wie macOS' Kontrollzentrum über XPC `airportd` fragt. Damit
gilt §6.3 auch hier: die Shell ist nur Oberfläche.

**Wie, ohne Brücken:**
- **Ein Prozess je Verbindung** wie `beize-devices` (`Accept=yes`, `DynamicUser=`, Gruppe
  `netdev` nur für ihn). `Watch` mit `more` gibt Gerät, Netze und gespeicherte Netze als
  Abonnement, wie jede Handlung erst nach polkit („Netze sehen“, `.connect`: SSH nein); iwds Objekte typisiert wie `beize-systemd::bluez` (§5), keine Kopie je Signal.
- **Das Passwort:** iwd fragt den Agenten, der dem Absender des `Connect` gehört – hat
  der keinen, den ersten angemeldeten (`agent.c`, `get_agent`). Der Prozess, der `Connect`
  mit Passwort annimmt, meldet seinen eigenen Agenten an, ruft `Network.Connect` und gibt
  iwd auf `RequestPassphrase` das mitgeschickte Passwort – nur für genau dieses Netz
  (Pfad im Aufruf), jede andere Frage bricht er ab: sonst bekäme über den Rückfall ein
  fremdes Netz das Passwort (Gutachten 2.12.). Die Antwort ist als sensibel markiert
  (`sd_bus_message_sensitive`, wie systemd-homed). Fragt iwd nicht (offen, gespeichert), bleibt es ungenutzt und
  wird gelöscht (`beize_varlink::Secret`). Kein Zwischenspeicher, kein geteilter Zustand.
- **polkit je Handlung:** Der Dienst fragt `CheckAuthorization` für den Anrufer als
  `unix-process` mit **pidfd** (`SO_PEERPIDFD`; polkit 128 `polkitsubject.c`): gebunden an
  genau diesen Prozess, kein Wettlauf um eine wiederverwendete PID. Darf polkit nachfragen,
  fragt es den Agenten der Sitzung – die Shell selbst (ADR 0031), derselbe Dialog wie bei
  run0. Aktionen `io.beize.wireless.connect`, `.forget`, `.show-password`, `.radio` in
  `/usr/share/polkit-1/actions`; Vorgaben: `connect` und `radio` für die aktive Sitzung
  „yes“, sonst „no“; `forget` „auth_admin_keep“, eine Regel in
  `/usr/share/polkit-1/rules.d` gibt `wheel` „yes“; `show-password` immer „auth_admin“.
  **Das ist das Muster für alle späteren Rechte von Beize** (`beize_systemd::polkit::Check`:
  Anrufer → pidfd → polkit), nicht nur für WLAN. Die Frage geht asynchron, mit
  Abbruch-ID; der Dienst wartet in **einer** Schleife auf Bus (lesbar, schreibbar, die Frist
  von sd-bus) und Anrufer zugleich (Gutachten 2.12.). Geht der Anrufer, endet der Prozess,
  polkitd bricht die Frage eines verschwundenen Fragenden ab, und der Dienst zieht sie
  selbst zurück (`CancelCheckAuthorization`, wie libpolkit). polkitd setzt keine eigene
  Frist. Dienste folgen iwd/BlueZ über `beize_systemd::follow` und ihre Clients einem Abo
  über `beize_varlink::follow::Following` – je ein Baustein.
  **Kein Client gibt einen Dienst auf** (Regel 3 aus dem Audit 13.12., einmal in
  `beize_varlink::retry`; so folgen die Abos, die Busse der Shell zu BlueZ und den Medien, ihr Ton, ihr Netzwerk und
  `beize_systemd::follow` beim Lesen der Objekte): endet eins, das mindestens 10 s lief
  (systemds `StartLimitIntervalSec`), wird sofort neu gefragt; fehlt der Dienst, verweigert er
  oder endet er vor oder kurz nach der ersten Antwort, nach einer Pause von 1 s, die sich je
  Fehlschlag bis 60 s verdoppelt (wie systemd Units neu startet). So kommt ein Dienst wieder,
  sobald seine Hardware oder sein Systembenutzer da ist; ein kaputter kostet einen Aufruf je
  Minute und läuft nicht ins Trigger-Limit seines Sockets. Öffnet der Mensch das Kontrollzentrum,
  wird sofort gefragt, die Pause bleibt, ebenso bei einem Klick auf eine ausgegraute Kachel.
  Antwortet ein Dienst nicht, sagt die Kachel es mit dem Grund (ADR 0028 §5; Journal: „not
  responding: sound, network“); die Geräte-Kette bleibt, wie sie war, und die Helligkeit fehlt
  wie ohne stellbaren Bildschirm.
- **Passwort ansehen:** iwd gibt Passphrasen über D-Bus nie heraus; die Netzdatei
  (`iwd.network(5)`, `[Security] Passphrase=`) ist zum Lesen durch den Verwalter gedacht.
  Nur dafür hat der Dienst `CAP_DAC_READ_SEARCH`, und er sieht vom Dateisystem nur
  `/var/lib/iwd`, lesend.
- **Die Shell** ruft den Dienst asynchron (ein Aufruf mit polkit-Dialog dauert, solange der
  Mensch tippt; die Bildschleife wartet nie). Das WLAN-Modul im Kontrollzentrum (§5,
  „Module“) zeigt gespeicherte Netze oben (nach Name), gefundene in der Reihenfolge des
  Findens, Signalstärke nur als Symbol; neu sortiert nur beim Öffnen. Ein geschütztes Netz
  fragt das Passwort in einem Dialog der Shell, bevor `Connect` geht.
- **Funk aus über Neustarts:** `SetRadio` (Aktion `.radio`) schreibt ein
  `RFKILL_OP_CHANGE_ALL` für WLAN oder Bluetooth auf `/dev/rfkill`, wie gsd-rfkill: alle
  Funkgeräte der Art, und der Kernel merkt es sich für die Art, so dass ein später
  eingesteckter Stick gesperrt kommt. systemd-rfkill, über seinen Socket geweckt, speichert
  den Zustand je Gerät und stellt ihn beim nächsten Start wieder her. iwd und BlueZ folgen
  rfkill selbst (iwd nimmt das Gerät herunter, das Station-Objekt geht, das Gerät bleibt;
  „WLAN da, aus“). Schreiben darf der Dienst über die Gruppe `rfkill` (udev-Regel mit
  `static_node` wie `kvm` in systemds `50-udev-default.rules`; die Sitzung behält uaccess);
  von `/dev` sieht er nur `/dev/rfkill`. Der Knopf der Netz-Kachel schaltet so WLAN, der der
  Bluetooth-Kachel Bluetooth (§2). Mit einem WLAN-Gerät ist die Netz-Kachel die des WLANs,
  wie bei macOS und Windows 11: unter dem Titel das verbundene Netz, sonst „Ethernet“, wenn
  das Kabel trägt.

## Konsequenzen

- **Neue Rezepte:** alsa-lib, alsa-ucm-conf, lua, libsndfile (libpulse braucht es),
  pulseaudio (nur libpulse), sbc, fdk-aac-free, liblc3, pipewire, wireplumber, rtkit, bluez,
  ell (iwds Bibliothek, eigenes Rezept wie bei Fedora und Arch), iwd. Neue Dienste in `security.toml`: rtkit-daemon, bluetoothd, iwd (jeweils so gehärtet,
  wie ihre Units es zulassen); PipeWire, pipewire-pulse und WirePlumber unter
  `[user-exposure]`. Die User-Units in `user.preset`. `running-units.txt` ändert sich nicht:
  Vor der Anmeldung läuft nichts davon (Sockets, D-Bus-Aktivierung von rtkit); in einer
  Desktop-Sitzung läuft PipeWire ab der Anmeldung (§5).
- **Kernel:** Ton (`snd-hda-intel` mit Realtek-, HDMI- und generischem Codec, `snd-usb-audio`),
  Bluetooth (`btusb`, `btintel`, `hci_vhci`), WLAN (`iwlwifi` MVM und MLD, `mac80211`,
  `cfg80211`, `mac80211_hwsim`) und die Kernel-Krypto, die iwd über `AF_ALG` und `keyctl`
  braucht. Alles als Modul mit Grund, nach Fedora.
- **Größe:** Die Intel-Firmware wächst `/usr` deutlich (die genaue Zahl kommt mit dem Bau, in
  den Commit). Der Platz reicht (Slot 4 GiB); die Ratsche geht mit Grund nach oben.
- Andere Chips (Realtek, MediaTek, Qualcomm) und Laptop-Ton über SOF kommen, wenn es Hardware
  zum Prüfen gibt (VISION: keine beliebige Hardware); jeder ist ein Kernel-Fragment und ein
  Firmware-Muster mehr.
- **Messbau:** ein Bau auf dem PC des Besitzers prüft die Buchsen, HDMI, AirPods (jeden
  Verbindungsversuch mit `btmon`), Mikrofon, WLAN neben dem Kabel. `btmon` und `wpctl` liegen
  nur auf dem Messzweig im Image.
- Phase D bekommt fertige Funktionen und gestaltet sie: Kacheln, Lautstärke-Rückmeldung,
  Koppel-Dialog, Geräteliste (scrollend), Klänge.
- **Neuer Dienst** `beize-wireless` (§7) in `security.toml`, sein Programm in `sizes.toml`,
  polkit-Aktionen und -Regel im Image; Fuzz-Einstieg für seine Varlink-Aufrufe; die Gruppe
  `rfkill` und ihre udev-Regel.
- **Neuer Dienst** `beize-brightness` (§5), ebenso eingetragen, mit der Gruppe `beize-brightness`
  für die I²C-Busse der Grafikkarte; `CONFIG_I2C_CHARDEV=m`, geladen per udev-Regel.
- **Offen:** „Gerät vergessen“ mit den Einstellungen.
