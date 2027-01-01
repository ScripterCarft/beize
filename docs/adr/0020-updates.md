# 0020 – Updates: A/B mit Beizes Updater und systemd-sysupdate

Status: angenommen · 2026-10-11, übers Internet und von selbst seit 2026-12-24 (Entscheidungen mit dem Besitzer abgestimmt)

## Kontext

ADR 0007 hat den Platz vorbereitet: zwei `/usr`-Slots, UKIs mit Boot-Zähler, Root mit allen
Daten des Besitzers. Es fehlte, wer ein Update holt, prüft und schreibt. Bisher heißt jede neue
Version Neuinstallation mit neuem Recovery-Key.

Das Werkzeug dafür bringt systemd mit: `systemd-sysupdate` schreibt ein Update in den freien
Slot (Partition mit Label `_empty` oder der älteren Version), setzt die Labels, legt das UKI
mit Zähler ab und räumt alte Versionen weg. Seine Prüfung heruntergeladener Dateien gibt es
aber nur über GnuPG: `SHA256SUMS.gpg`, ausgewertet von `gpg` als root; Dateien aus lokalen
Quellen prüft es gar nicht. Auf die Prüfung verzichten geht nicht: Secure Boot und dm-verity
lassen zwar nur von uns signierte Systeme starten, aber ein Angreifer könnte ein **altes**,
korrekt signiertes UKI unter einem höheren Versionsnamen unterschieben (Downgrade auf eine
Version mit bekannter Lücke), oder Datenmüll in den Slot schreiben lassen.

## Entscheidung

- **Beize ist die Instanz: `beize-updated`** (`os/beize-update`), wie `softwareupdated` auf
  dem Mac und `update_engine` unter ChromeOS. Er entscheidet, was wann installiert wird;
  `beize-update` ist sein Client (später die Einstellungen, M5). systemd-sysupdate ist das
  Werkzeug darunter, nicht die Schnittstelle (`sysupdated`/`updatectl` werden nicht gebaut).
- **Ablauf:**
  1. *Liste holen* – `beize-update-fetch`, unprivilegiert (`DynamicUser`, nur Netz und ein
     Cache-Verzeichnis): `SHA256SUMS`, ihre Signatur `SHA256SUMS.sig` und die Blocklisten.
  2. *Prüfen* – Signatur mit OpenSSL (libcrypto, schon im Image) gegen den öffentlichen
     Update-Schlüssel in `/usr`; die Version muss höher sein als die laufende.
  3. *Nur das Fehlende holen* – siehe „Blocklisten“. `beize-updated` setzt jede Datei in seinem
     eigenen Verzeichnis zusammen und bildet dabei ihre SHA-256-Summe. Stimmt sie nicht mit der
     signierten Liste überein, wird die Datei einmal ganz geholt; stimmt sie dann nicht, ist das
     Update abgelehnt. Erst danach wird geschrieben.
  4. *Schreiben* – `systemd-sysupdate` mit Beizes Definitionen in `/usr/lib/sysupdate.d`
     und dem geprüften Verzeichnis als lokaler Quelle: `/usr`-Daten und verity-Baum in den
     freien Slot (Label `beize_<ver>`), danach das UKI als `beize_<ver>+3.efi`. Das UKI
     kommt zuletzt – ohne UKI wird kein halb geschriebener Slot gestartet. Fällt dabei der
     Strom aus, hält systemd-repart den halb geschriebenen Slot für ein fehlendes `/usr`;
     darum setzt `beize-updated` vor dem Schreiben eine Marke
     (`/var/lib/beize-update/writing`), und nur mit ihr räumt `beize-update-cleanup.service`
     den Rest vor repart weg (`systemd-sysupdate vacuum`). Jeder andere Start spart diesen
     Schritt und sein Warten auf die ESP (0,9 s, 0.5.142).
- **Ein eigener Update-Schlüssel (ML-DSA-65)**, wie die Modulsignatur post-quanten-fest
  (ADR 0015), im 1Password-Tresor des Besitzers; nur `bz release` (Besitzer) signiert. Eine
  Schlüsselart, eine Bibliothek: kein GnuPG im Image, keine OpenPGP-Pakete von Servern in
  einem Prozess mit Rechten.
- **Blocklisten** (Vorbild KDE Linux: Blockindex neben dem Image, HTTP-Range). Neben jeder der drei
  Dateien liegt eine `<name>.blocks`: die Größe und je 4-KiB-Block die ersten 8 Byte seiner
  SHA-256-Summe. `beize-updated` sucht jeden Block im laufenden `/usr` (`/dev/mapper/usr`, von verity
  geprüft) und im laufenden UKI und lässt nur holen, was fehlt.
  - Die Blockliste ist **nicht signiert und muss es nicht sein**: Eine falsche ergibt eine falsche
    Datei, und die scheitert an der signierten Summe. Sie steht deshalb auch nicht in `SHA256SUMS`;
    ältere Beize-Versionen, die dort genau drei Dateien verlangen, können sich weiter aktualisieren.
  - Fehlt sie, oder kann der Server keine Ranges, kommt die ganze Datei. Der verity-Baum kommt immer
    ganz (1,8 MB): Jede Änderung ändert auch die Hashes darüber.
  - `/usr` wird ohne `fragments` gepackt: 12 MB größer, aber zwischen denselben zwei Ständen sind 17,6
    statt 26,3 MB zu holen, weil die Dateienden nicht in einem gemeinsamen Block wandern. Der Start blieb
    gleich (3,9 s in der VM, 24.12.).
  - Ein abgebrochener Download geht dort weiter, wo er aufhörte. Kommt eine einzelne Verbindung gar nicht zustande, versucht
    Beize das Stück nach 0,3 und 2 s noch einmal: Ein Update braucht bis zu 256, und eine abgelehnte beendete es bisher ganz.
- **Quelle:** GitHub Releases des Repos (`releases/latest/download`), kein eigener Server. Signieren
  und Veröffentlichen bleibt beim Besitzer (`bz release`). Ohne Release (404) gibt es kein Update,
  keinen Fehler. `run0 beize-update install <Quelle>` nimmt weiter ein Verzeichnis oder eine URL,
  z. B. einen Stick oder eine Vorabversion; die Signatur macht den Weg unerheblich.
- **Von selbst:** `beize-update-check.timer` fragt zwei Minuten nach dem Start und danach stündlich;
  gefragt wird im Netz nur, wenn die letzte gelungene Prüfung einen Tag her ist, und ebenso der letzte
  Versuch, der an der Version selbst scheiterte: Sonst käme eine kaputte Version stündlich neu. Gibt es
  eine neuere Version, wird sie geholt und in den freien Slot geschrieben. Updater und Abholer laufen in
  `background.slice` mit `CPUWeight=idle`: Rechenzeit bekommen sie nur, wenn sonst niemand welche will.
  (Das Gewicht am Dienst selbst hülfe nicht: Instanzen einer Vorlage haben je eine eigene Slice, und nur
  innerhalb dieser zählt es.) Für die Platte gilt die Klasse „idle“, die auf NVMe ohne I/O-Planer nichts
  bewirkt. Neu gestartet wird nie. GitHub erfährt dabei, was jeder Webserver erfährt
  (Adresse, Zeit, „beize-update“), sonst nichts. Wer das nicht will, schaltet den Timer ab.
- **Welche Version zählt:** neuer als die laufende *und* als eine schon wartende. Eine, die ihre
  Versuche verbraucht hat, wird nicht noch einmal geholt, ebenso keine bis einschließlich der, von
  der der Besitzer zurückging.
- **Zustand** in `/run/beize-update/status` (JSON, für alle lesbar, atomar ersetzt): Zustand, Version,
  Fortschritt, letzte Prüfung, Grund. Oberfläche, Gruß- und Sperrbildschirm lesen ihn; niemand läuft
  dafür dauernd.
  Geschrieben wird er mit jeder Anfrage; die erste nach dem Start (`Refresh`) stellt die Shell bei der
  Anmeldung, damit ein Fehlschlag gleich dasteht und nicht erst mit dem Timer.
- **Fehler:** Kein Netz ist keiner; nach einer Woche ohne Antwort sagt „About Beize“ es, ohne Punkt. Ein
  Server, der falsch antwortet (HTTP-Fehler, Zertifikat), und alles andere steht in „About Beize“ in
  einem Satz für jeden, die Einzelheiten nennt `beize-update`. Der Punkt in der Leiste zeigt es erst nach
  drei Tagen ohne Erfolg.
- **Wird eine wartende Version durch eine neuere ersetzt,** wartet währenddessen keine: Der Zustand heißt
  dann „installing“, das Menü sagt „Restart…“. Startet jemand in diesen Sekunden neu, läuft wieder die
  bisherige Version, und die nächste Prüfung holt es nach.
- **Zurück zur vorigen Version:** `run0 beize-update rollback` macht sie in systemd-boot zur Vorgabe.
  Das gilt, bis eine neuere Version als die verlassene erscheint.

| Aktion (`io.beize.Update`) | Wer | Nachfrage? |
|---|---|---|
| `Install` aus beliebiger Quelle | root (`run0`) | Passwort, von `run0` |
| `Rollback` | root (`run0`) | Passwort, von `run0` |
| `Check`: feste Quelle prüfen und installieren | root; wer am Rechner sitzt (polkit `io.beize.update.check`) | nein: nur signierte, neuere Versionen |
| `Restart`: `BootNext` auf den laufenden Boot-Eintrag | root; wer am Rechner sitzt, auch am Grußbildschirm (`io.beize.update.restart`) | nein: gilt für einen Start |
| `Dismiss`: Hinweis „startete nicht“ gelesen | wie `Check` | nein |
| `Refresh`: Zustand neu schreiben, `status` lesen | alle | nein: sagt nur, was jeder lesen darf |

Über SSH ist nur root erlaubt; wer zugleich am Rechner angemeldet ist, kann auch von dort prüfen lassen. Neu starten tut nicht der Updater, sondern logind nach seinen Regeln.
- **BootNext nur auf Wunsch:** Wartet eine Version, heißt der Menüeintrag „Update and Restart…“. Nur
  er setzt EFI `BootNext`, damit der Rechner ohne F8 zu Beize zurückkommt. Normales Neustarten und
  Ausschalten setzen es nicht; die neue Version startet dann beim nächsten Start von Beize. Lehnt logind
  den Neustart danach ab, bleibt `BootNext` für einen Start stehen.
- **Was wo steht:**

| Ort | Was |
|---|---|
| Menüleiste | ein ruhiger Punkt am Beize-Zeichen: eine Version wartet, eine startete nicht, oder drei Tage Fehler. Nicht beim Laden |
| Beize-Menü | „Update and Restart…“ statt „Restart…“, solange eine Version wartet, rechts mit einem blauen Punkt (Besitzer 24.12.): Er führt vom Zeichen zur Zeile. Keine Zeile verschiebt sich dafür. Steht der Punkt für einen Fehler: „Update failed“ rechts neben „About Beize“, damit man ihn findet |
| About Beize | Version, letzte Prüfung, Fortschritt, „Check Now“ (wartet eine Version: „Restart…“), der Grund eines Fehlers in einem Satz. Der Knopf nimmt nach einem Wechsel seiner Aufgabe die Dauer eines Doppelklicks lang nichts an, ebenso die Frage danach: Ein zweiter Klick startet nicht neu. Wer den Hinweis „startete nicht“ gelesen und geschlossen hat, sieht ihn nicht wieder |
| Gruß- und Sperrbildschirm | derselbe Wortlaut beim Neustart, kein Punkt |
| Kontrollzentrum, Dock, Fenster | nichts |

  Mitteilungen lesen später denselben Zustand und melden nur zwei Fälle: ein Update wartet seit
  Tagen, oder eines startete nicht.
- **Ein Update wird beim nächsten Neustart aktiv**, nie durch einen erzwungenen Neustart
  (Vorbild ChromeOS: „Neu starten, um zu aktualisieren“).
- **Wann ein Start gelungen ist:** `beize-boot-health.service` vor `boot-complete.target`
  prüft, dass jede Unit aus `images/*/running-units.txt` läuft – dieselbe Liste, die der
  Smoke-Test verlangt, mit dem Updater darin. Schlecht ist eine Unit der Liste, die fehlt oder nicht lädt
  (außer eine Datei des Besitzers in `/etc` gehört dazu), fehlschlug, in einer Neustart-Schleife
  hängt (`activating`/`auto-restart`), nie startete, obwohl eine laufende Unit sie will
  (`WantedBy`/`RequiredBy`), oder lief und stoppte, obwohl ihre Bedingung erfüllt war (seit 13.12.; vorher
  zählte nur `failed`, und eine Neustart-Schleife hätte eine Version gut gemacht). Gut ist sie
  auch, wenn sie noch startet, ihr Start eingereiht ist (der Bootloader des Updaters kommt nach
  `boot-complete.target`), ihre Bedingung sie auslässt, der Besitzer sie maskiert hat oder
  dieser Start sie nicht will (die Units des Desktops unter `graphical.target` im Start ohne
  Desktop; `systemd-rfkill.socket`, den nur udev zum rfkill-Gerät hinzuzieht, auf einem Rechner
  ohne WLAN und Bluetooth). Die neue Version muss sich
  selbst wieder aktualisieren können. Erst danach entfernt `systemd-bless-boot` den Zähler; nach
  drei gescheiterten Starts wählt systemd-boot die vorige Version. Nicht jede fehlgeschlagene
  Unit (`systemd-boot-check-no-failures`): Ein Fehler, den auch die alte Version hätte (z. B.
  Hardware), würde sonst jedes künftige Update zurückrollen.
  Die Prüfung läuft in jedem Start (`beize-boot-update.service` zieht `boot-complete.target`
  hinzu), nicht nur nach einem Update.
- **Scheitert ein Start, startet eine neue Version selbst neu** (Vorbild ChromeOS/Android
  A/B): Landet ein Start im Notfall-Tor, startet `beize-tpm` nach 5 s neu, statt auf den
  Besitzer zu warten – aber nur, wenn (1) der Start auf Probe läuft (systemd-boot hat ihn
  gezählt, `LoaderBootCountPath`, und er ist noch nicht als gut markiert), (2) es nicht die
  Wiederherstellung ist und (3) systemd-boot eine andere Beize-Version hat (`LoaderEntries`).
  Nach dem letzten Versuch startet systemd-boot die vorige Version. Sonst wartet das Tor wie
  bisher: eine Version, die schon einmal gelang, eine frische Installation ohne vorige
  Version, und ein Eintrag, den systemd-boot ohne verbliebene Versuche wählte (`+0-4`: alle
  Versionen scheiterten) – so kann keine Neustart-Schleife entstehen. Gilt in initrd und
  System gleichermaßen.
- **Panik und Absturz von PID 1 starten neu** (`panic=10 systemd.crash_action=reboot` in der
  Kernelzeile): Sonst stünde ein Start auf Probe still, und systemd-boot käme nie zur vorigen
  Version. 10 s wie systemds Wartezeit nach einem Absturz; die Meldung steht so lange auf dem
  Schirm (`DRM_PANIC`). Ein Hänger ohne Panik **während des Betriebs** braucht
  `RuntimeWatchdogSec=`: erst nach dem Messbau, ob der Chipsatz ihn zulässt.
- **Ein Neustart, der hängt, endet von selbst** (19.12.; zweimal stand der PC des Besitzers
  schwarz, bis er ihn hart ausschaltete). Drei Netze hintereinander, jedes im Smoke
  `hanging-restart` geprüft:
  1. `system-shutdown/beize-hang-ends`: sind die Dateisysteme ausgehängt, wird ein Kernel, in
     dem eine Aufgabe 60 s steht (oder eine CPU), zur Panik; die startet nach 10 s neu. Gilt
     auch fürs Ausschalten: dann startet der PC neu, statt auszugehen. Warten auf eine Platte zählt nicht (`blk_io_schedule`): das fängt
     nur 3. Im Betrieb bleibt das aus: dort darf eine Aufgabe auf einen
     langsamen Stick warten.
  2. Die Panik hinterlässt ihr Protokoll in einer EFI-Variable (`efi_pstore`), der nächste
     Start legt es nach `/var/lib/systemd/pstore`.
  3. Der Wächter des Chipsatzes (`iTCO_wdt`, systemds Vorgabe von 10 min) für alles andere. Er
     zählt nur mit `watchdog.stop_on_reboot=0` weiter: sonst hält der Treiber ihn an, bevor
     das erste Gerät heruntergefahren wird (`iTCO_wdt.c`, `watchdog_stop_on_reboot`). Nur für
     Neustarts, systemd setzt ihn beim Ausschalten nicht. Nicht
     kürzer: `systemd-shutdown` pingt erst nach dem Sync, und der darf dauern, solange er
     vorankommt (viel Ungeschriebenes auf einem langsamen Stick); ein Reset darin kostet Daten.
- **Schlafen, das hängt, endet von selbst** (22.12.; der PC des Besitzers stand mit Licht, ohne Bild und ohne Reaktion,
  bis zum Reset). `CONFIG_DPM_WATCHDOG`: Braucht ein Gerät zum Einschlafen oder Aufwachen länger als 120 s (Vorgabe von
  upstream), wird das zur Panik. Sie nennt das Gerät, hinterlässt ihr Protokoll wie oben und startet neu (Smoke `hanging-sleep`). Nicht kürzer: Eine
  langsame Platte darf ihren Puffer noch schreiben. Nicht abgedeckt: Hänger in der Firmware selbst.
- **Ein kaputtes `/usr` scheitert sofort:** Für `usrhash=` verknüpft systemds
  veritysetup-Generator `/dev/mapper/usr` nicht mit seinem Dienst (anders als für
  veritytab-Einträge); scheiterte das Einrichten, wartete die initrd trotzdem 90 s. Ein
  initrd-Drop-in stellt die Verknüpfung her (Upstream-Bericht mit Patch: WSL `~/upstream`).
  Ist `/usr` eingerichtet, aber unlesbar (beschädigte Daten), hielt systemds
  `99-systemd.rules` das Gerät für „noch nicht bereit“ (die Regel für verschlüsselte Geräte
  ohne erkanntes Dateisystem trifft auch verity) und die initrd wartete ebenfalls 90 s; eine
  eigene udev-Regel der initrd macht ein verity-Gerät bereit, sobald es eingerichtet ist –
  das Einhängen scheitert dann sofort mit dem echten Fehler („can't read superblock“), das
  Tor zeigt ihn nach ~1 s statt nach 91 s (Upstream-Bericht: WSL `~/upstream`).
- **Bootloader:** Das signierte systemd-boot liegt als `systemd-bootx64.efi.signed` in `/usr`
  (signiert mit den Schlüsseln des Images). `beize-boot-update.service` ruft dasselbe
  `bootctl update` wie systemds `systemd-boot-update.service`, aber erst nach
  `boot-complete.target`: ein neuer Bootloader nur von einer bewährten Version, denn für ihn
  gibt es keine vorige. systemds Unit bleibt aus (ADR 0013), sie läuft vor `sysinit.target`
  und damit vor jeder Prüfung. bootctl nimmt die `.signed`-Datei, ersetzt atomar und nur
  durch eine neuere Version. Danach seine Konfiguration `loader.conf` (ADR 0024).
- **Slot-Größe 4 GiB** je `/usr`-Slot (verity-Slot bleibt 64 MiB, der Baum braucht ~32 MiB).
  Heute 86 MB; Compositor, Mesa, NVIDIA-Firmware, Schriften und Audio kommen dazu. Vorbild
  ChromeOS: von 2 auf 4 GiB vergrößert, weil ältere Geräte Updates nicht mehr aufnehmen
  konnten. Die Größe gilt ab der nächsten Neuinstallation – der letzten.
- **Release:** `bz release` (Besitzer, mit 1Password) signiert Bootloader und UKI mit den
  Produktionsschlüsseln, baut daraus `/usr`, schreibt `build/out/<variante>/release/<ver>/`
  mit `beize-<variante>_<ver>_<uuid>.usr.erofs`, `….usr.verity`, `beize-<variante>_<ver>.efi`,
  zu jeder die Blockliste, `SHA256SUMS` und `SHA256SUMS.sig` (ein Strom je Variante, ADR 0025). Die Version steht in
  `layout.rs` und steigt mit jedem Release.

## Konsequenzen

- Neue Pakete: xz und curl (systemd baut sysupdate nur mit importd); importd-Programme, die
  Beize nicht nutzt, löscht das Rezept mit Begründung.
- Das TPM bleibt ohne Eingabe: Das neue UKI erfüllt dieselbe signierte PCR-11-Richtlinie,
  PCR 7 ändert sich nicht. Jedes ältere signierte UKI tut das auch: siehe „Entwurf: Epoche“.
- Eine zurückgespielte alte Liste kann ein Update nur verhindern, nicht ein altes System
  installieren.
- systemds Benachrichtigung an `systemd-pcrlock` nach einem Update ist aus: pcrlock legte ein
  Credential auf die ESP, das systemd-stub in PCR 12 misst – der nächste Start galt als verändert
  und die Daten blieben zu (vom Update-Test gefunden). Beize versiegelt mit der signierten
  PCR-11-Richtlinie, nicht mit pcrlock.
- `/etc` bleibt beim Update unberührt; neue Vorgaben gehören nach `/usr` (systemds
  Vorrangregeln), nicht nach `/usr/share/factory/etc`.
- Image und `bz install` schreiben einen 4-GiB-Slot (das Image bleibt sparse).

## Abnahme

Smoke-Test `update-by-itself`: Ein Ort ohne Release ist kein Fehler; nur wer am Rechner sitzt, darf
prüfen, nur root eine Quelle wählen oder zurückgehen; „Check Now“ in About Beize installiert, der Punkt
steht am Zeichen, „Update and Restart…“ startet die neue Version, obwohl die Firmware einen anderen
Eintrag zuerst hat; nach `rollback` bringt keine Prüfung sie zurück; einen Tag später installiert die
Prüfung des Timers, und der Grußbildschirm startet neu hinein. `interrupted-update`: Ein
abgebrochener Download geht weiter, ein Server ohne Ranges genügt. `broken-update`: Eine falsche
Blockliste kostet nur den ganzen Download. Gegenproben zu Punkt, BootNext, Teilabruf, Fortsetzen, Rechten, falscher
Blockliste, Rückweg, Vorrang und Startvorgabe.

Smoke-Test (Szenarien „Update“, „kaputtes Update“, „dm-verity“): Update A → B aus einem
Test-Release mit Test-Schlüsseln, Start ohne Recovery-Key, Zähler entfernt; ein Start mit
fehlgeschlagener Unit wird nicht gezählt; älterer Bootloader wird ersetzt; zweites Update
überschreibt die älteste Version; kaputtes Update (verity-Baum beschädigt) startet nach jedem
der drei Versuche selbst neu, danach läuft die vorige Version; scheitert auch sie, wartet das
Notfall-Tor, ebenso eine frische Installation mit kaputtem `/usr`. Gegenproben: veränderte
Liste, falsche Signatur, ältere Version und veränderte Datei werden abgelehnt, nichts wird
geschrieben; ohne Neustart-Regel, ohne die Bedingungen „auf Probe“ und „andere Version“ und
ohne das verity-Drop-in wird der Test rot.

## Entwurf: Epoche gegen ältere Versionen (nicht gebaut)

Wer an den Rechner kommt, kann eine ältere, echt signierte Version starten; auch sie bekommt die
Daten vom TPM. Das zählt erst, wenn eine Version eine Lücke hatte, die an die Daten führt. Gebaut
wird es beim ersten solchen Fall (Besitzer 25.12.), so:

- Die signierte PCR-11-Richtlinie nennt schon heute eine Referenz, `initrd`
  (`--tpm2-public-key-policyref`). Mit der Epoche heißt sie `initrd-2`, `initrd-3`, … Die Nummer steigt nur
  nach einer solchen Lücke, nicht mit jeder Version.
- Das erste UKI der neuen Epoche trägt Signaturen für beide Namen. Seine initrd öffnet noch mit dem alten.
  Erst wenn die Version sich bewährt hat (`boot-complete.target`, ein Merkmal in `/var`), schreibt
  `beize-tpm` beim nächsten Start den TPM-Slot auf den neuen Namen um. Vorher bleibt der Rückweg offen.
- Danach öffnet keine ältere Version die Daten mehr von selbst, nur mit dem Recovery-Key. `beize-updated`
  sagt das, bevor jemand zurückgeht.
- Verworfen: ein Zähler im TPM (eigener NV-Index mit eigener Richtlinie, der bei jedem Tausch des TPM neu
  entstehen muss) und die Version selbst als Epoche (nähme den Rückweg nach jedem Update).

## Stromausfall auf der ESP

FAT hat kein Journal. `/usr`-Slot und UKI belegt der Smoke (`interrupted-update`). Für systemd-boot
und `loader.conf` ist jeder Schreibzugriff einmal aufgezeichnet (25.12.2026, QEMU `blklogwrites`,
FAT-Code unseres Kernels, dieselben Schritte wie `bootctl update` und `loader-conf`) und jeder
Zustand geprüft, den ein Stromausfall hinterlassen kann (90, auch mit einzelnen verlorenen
Schreibzugriffen):

- `systemd-bootx64.efi` und `BOOTX64.EFI` werden nacheinander ersetzt; mindestens einer von beiden
  ist immer ganz. Fehlt der andere, nimmt die Firmware den nächsten Eintrag (Platte oder „Beize“).
- Nie ein halber Inhalt: alt, neu oder, wenn genau der eine Zugriff auf das Verzeichnis verloren
  geht, nicht da. Ohne `loader.conf` gelten systemd-boots Vorgaben.
- Was fehlt, legt `beize-boot-update.service` nach dem nächsten gelungenen Start wieder an.

## Offen

- Abzuwägen: reproduzierbarer Bau aus der CI (#5), Herkunftsnachweis (GitHub Attestations/SLSA),
  Ablaufdatum in der signierten Liste gegen eingefrorene Updates (TUF).
- Der echte Weg über GitHub ist erst mit dem ersten Release des Besitzers prüfbar; bis dahin gegen
  bz' Testserver.
- **Selbst heilen** (Besitzer 12.12., keine stillen Fehler): `beize-boot-health` prüft, dass jeder
  Benutzer aus `sysusers.d` existiert, legt fehlende an und sagt es im Journal.
