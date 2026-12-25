# 0036 – Vom Einschalten bis zum Desktop: Startbild, Anmeldung, Sperre

Status: Angenommen · 2026-12-15 (Besitzer; dreimal gegengeprüft von einem Agenten). Gestaltung
und Blenden nimmt der Besitzer auf der Hardware ab.

## Kontext

Heute meldet man sich auf tty1 im Text an und startet den Desktop mit `beize-session`. ADR 0027
§6 beschreibt das ausdrücklich als Übergang, „bis Beize ein eigenes Anmeldefenster hat“. Was dabei
zu sehen ist (0.5.142, STATUS 2.1):

- Das Logo des Boards (Firmware, ~20 s auf dem Z790-F), dann Kernel und initrd auf dem Bild der
  Firmware (simpledrm). nouveau baut es ab: 1,74 s schwarz.
- Die Textkonsole mit `beize login:` bei 60 Hz. Nach Name, Passwort und `beize-session` stellt der
  Compositor auf 240 Hz um: ~2 s schwarz, bis der Monitor einrastet.
- Stürzt der Compositor ab, landet man in der Konsole.
- Es gibt keine Sperre.

Der Besitzer will vom Einschalten bis zum Desktop ein Bild (STATUS 2c): so früh wie möglich
bereit, kein Flackern, kein schwarzer Moment, auf jedem Board gleich, ein eigenes Startbild statt
Herstellerlogo. Anmeldung und Sperre wie macOS 26 (`D:\beize-ref\Sperrbildschirm.jpg`,
`sperrbildschirm-pinjpg.jpg`): oben Datum und große Uhr, unten Bild und Name des Kontos, darunter
das Passwortfeld, oben rechts Tastaturbelegung und Netz. In macOS 26 sehen Anmeldefenster und
Sperre gleich aus, beide zeichnet `loginwindow`.

Was feststeht:

- Der Compositor läuft als angemeldeter Benutzer, nie als root (ADR 0027 §6).
- Keine Datei mit setuid (ADR 0018). pam_unix ruft `unix_chkpwd` auf, das in Beize kein setuid hat.
  Ein Sperrbildschirm, der als Benutzer per PAM sein eigenes Passwort prüft (swaylock, hyprlock),
  kann also nicht prüfen.
- Root ist per TPM ohne Passwort entsperrt (ADR 0009). Das Passwort der Anmeldung ist die eigentliche
  Schranke vor den Daten. Der Besitzer ist in `wheel`, sein Passwort führt über run0 zu root.
- logind verlangt auf seat0, weil er VTs hat, für jede Sitzung eine VT-Nummer
  (`logind-dbus.c:1206-1210`).
- Was der Kernel tut, wenn das letzte Programm eine DRM-Karte schließt (`drm_lastclose`), und was
  er beim Zurückschalten eines VT in den Textmodus tut (`fbcon_blank`): In beiden Fällen stellt er
  die Konsole wieder her, mit Modeset (`drm_file.c:406-441`, `drm_fbdev_client.c:41-53`,
  `fbcon.c:2326-2336`). Jede Übergabe muss das umgehen, sonst blitzt die Konsole auf.
- `DRM_IOCTL_MODE_CLOSEFB` (seit Linux 6.8) gibt einen Framebuffer auf, ohne die Ebene abzuschalten
  (`drm_framebuffer.c:399-422`). Dafür muss man kein Master sein (`drm_ioctl.c:705`). Gegen
  lastclose hilft es nicht: Der fd muss offen bleiben, bis der nächste die Karte hat.

## Wie andere es lösen

- **GNOME (GDM):** Der Systembenutzer `gdm` führt die Anmeldung in einer Sitzung der Klasse
  `greeter`, mit eigener gnome-shell. `gdm-session-worker` (root) führt das Gespräch mit PAM,
  setzt den VT der neuen Sitzung in den Grafikmodus und schaltet erst dann um (`jump_to_vt`). Die
  Sperre zeichnet die Shell des Benutzers, entsperrt wird über GDMs Worker. Plymouth gibt das Bild
  an GDM weiter mit `deactivate` und `quit --retain-splash`: erst loslassen, den fd halten, enden,
  wenn GDM da ist.
- **KWin und kscreenlocker:** KWin startet das Programm der Sperre selbst und gibt das
  Sperr-Protokoll nur ihm. Stirbt es, startet KWin es neu. Scheitert das wiederholt, zeigt KWin
  einen Rückweg statt eines schwarzen Bildschirms.
- **macOS:** `loginwindow` zeichnet Anmeldung und Sperre. Ein Absturz des WindowServers beendet
  die Sitzung, danach erscheint wieder das Anmeldefenster.
- **ChromeOS:** Die Anmeldung zeigt Chrome als Benutzer `chronos`. Nach der Anmeldung startet
  `session_manager` Chrome für die Sitzung neu.
- **greetd:** ein Dienst in Rust (root) mit dem vollen Gespräch mit PAM als JSON. Die Sitzung
  startet er auf dem VT des Greeters. Ein Entsperren bietet er nicht.
- **Wayland:** `ext-session-lock-v1`. Solange gesperrt ist, zeigt der Compositor nur die Sperre.
  Stirbt deren Programm, bleibt gesperrt. In Smithay entsperrt nur `UnlockAndDestroy`
  (`session_lock/lock.rs:181-189`), ein neues Programm kann neu sperren.

### Verworfen

- **Plymouth:** Es lässt sich ohne Pango bauen und würde das Startbild abdecken. Beize braucht davon
  aber nur das Logo, nicht Themen, Fortschritt oder Passwortabfragen (der Recovery-Key bleibt im
  Text, ADR 0009). Selbst bauen muss Beize dafür das Überleben über `switch-root`, die Übergabe,
  das Zurücktreten bei Abfragen, neue GPUs und mehrere Bildschirme (§1.1). Das ist geschätzt ein
  kleines Programm auf den DRM-Bausteinen, die der Compositor schon hat, statt eines großen
  C-Projekts mit eigenem Daemon und Plugins für denselben Bildschirm. Kommt beim Bau ein Punkt dazu, der den Umfang sprengt, wird Plymouth neu
  abgewogen.
- **greetd:** Es startet die Sitzung auf dem VT des Greeters. Beim Abmelden fällt dieser VT in den
  Textmodus zurück, und die Konsole blitzt auf (siehe oben). Ein Entsperren fehlt, Beize bräuchte
  dafür einen zweiten Dienst. Das Gespräch mit PAM übernimmt Beize von greetd als Vorbild (§1.2).
- **Sitzung vorgestartet und gesperrt** (Anmeldung = Entsperren): ein einziger Weg und am
  schnellsten. Es laufen aber Prozesse des Kontos, bevor jemand das Passwort kennt. Bei mehreren
  Konten muss eines gewählt werden. Und PAM-Module, die das Passwort beim Anmelden brauchen
  (Schlüsselbund), bekommen es nicht.
- **systemd-homed:** durch ADR 0019 ausgeschlossen.
- **logind-Klasse `lock-screen`** (`logind-session.h:47`): eine eigene Sitzung nur für die
  Sperre. Das wäre ein VT-Wechsel bei jedem Sperren, mit derselben Übergabe-Mühe wie beim
  Anmelden. `ext-session-lock` sperrt in der Sitzung selbst und braucht keine Übergabe.

## Entscheidung (Vorschlag)

### 1. Die Teile

#### 1.1 Startbild: `beize-splash`

Ein Bild vom ersten Moment an, und ein Licht darüber, bis die Anmeldung da ist (Entwurf
`docs/entwuerfe/startbild.html`, vom Besitzer freigegeben am 23.12.). Text gibt es nur, wenn er
etwas wert ist.

- **Was es zeigt:** die zwei Striche des Beize-Zeichens mittig auf Schwarz. Beim Laden schreibt ein
  Licht das B, und die Farbe dahinter vergeht wieder. Ist geladen, schießt die Farbe durch und
  bleibt, während die Anmeldung einblendet. Form und Licht stehen einmal in `os/beize-mark`, das auf
  der CPU zeichnet, ohne Schrift und Datei.
- **Drei Teile zeichnen es nacheinander:**
  1. **Der Boot-Stub** zeigt die grauen Striche als Bild im UKI (`.splash`, `image.rs`), noch bevor
     der Kernel läuft. Der Stub skaliert nicht, darum hat das Zeichen überall dieselbe Größe in
     Pixeln (die für 1440 Zeilen).
  2. **`beize-splash`** zeichnet das Licht auf der Grafikkarte, sobald deren Treiber da ist, schon in der initrd, bis
     der Greeter dahinter fertig ist. Kommt kein Treiber, zeichnet es auf dem Bild der Firmware (simpledrm).
  3. **Der Compositor des Greeters** (`light.rs`) zeichnet das Ende über seinem Einblenden. Er wartet
     dafür auf nichts: Die Anmeldung kommt, wann sie sonst käme. Das Licht geht weiter, wo es war (`/run/beize-splash` nennt
     den Beginn).
- **Der Grafiktreiber kommt aus dem eingehängten `/usr`, noch in der initrd** (`beize-gpu.service`): Mit seiner Firmware
  (nouveau rund 100 MB) ist er für das UKI zu groß, und das udev des Systems käme erst 1,7 s später. `modprobe -d /sysusr`
  lädt nach den Aliasen der Geräte wie udev, zuerst die Karte, auf der die Firmware zeigt. Nicht das udev der initrd: Es
  endet erst, wenn sein letzter Treiber steht, und der Wechsel zum System wartet darauf. Scheitert es, lädt udev den
  Treiber wie bei anderen Systemen.
- **Zwei Grafikkarten:** Das Licht läuft auf der mit Bildschirm (`status` ihrer Anschlüsse in `/sys`); hat keine einen, wartet
  es, bis alle Treiber da sind.
- **Ein Modus, einmal gesetzt:** Bis der Treiber da ist, steht das Zeichen still. Dann stellt `beize-splash` den endgültigen
  Modus ein; Anschluss, Modus und CRTC wählt dieselbe Funktion wie im Compositor (`os/beize-screen`).
- **Übergabe an den Greeter** wie beim Anmelden (§1.4): Er bereitet sich dahinter vor. Dafür steht VT 15 vorn, solange das
  Licht läuft, denn sonst wäre VT 1 des Greeters schon vorn und logind gäbe ihm sofort die Karte. Auf „vorbereitet“ hält der
  Aufseher die Karten offen, beendet das Licht und schaltet erst um, wenn seine Unit geendet hat (nicht schon bei `deactivating`): Solange es Master ist, bekommt
  der Greeter die Karte nicht (`EBUSY`).
- **Sein letztes Bild bleibt stehen**, auch wenn es getötet wird: Jedes Bild gibt es sofort an den Kernel ab
  (`DRM_IOCTL_MODE_CLOSEFB`, `beize_screen::leave`).
- **Über `switch-root`** (wie Plymouth): Die Unit liegt in initrd und System, mit
  `DefaultDependencies=no` und `IgnoreOnIsolate=yes`; mit `@` am Anfang von `argv[0]` überlebt der
  Prozess das letzte SIGTERM (`killall.c:45-48`). Er braucht danach keine Datei mehr. Was er in
  `/sys` nachsieht, hält er offen. Seine Sandbox darf keinen eigenen Mount-Namespace haben, der
  hielte die Dateisysteme der initrd fest.
- **Es steht nie im Weg:** Es wechselt die Karte, wenn seine verschwindet (`ENODEV`), und endet, sobald die Konsole etwas
  zu sagen hat (nächster Punkt). Schlägt es fehl, startet Beize ohne Licht.
- **Text:** `FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER=y` (wie Fedora): Die Konsole nimmt den Bildschirm
  erst mit dem ersten Text. Mit `quiet loglevel=2` kommt der nur bei Fragen (Recovery-Key,
  Einrichtung), Fehlern, hängenden Units und im Notfall. `beize-splash` sieht das an der Konsole
  des Kernels selbst (`vtcon1`), eine Regel für alle Fälle, und lässt los.
- **Wiederherstellung, Basis-Start und Basis-Variante** behalten den Text (kein `quiet`).

**Beim Herunterfahren dasselbe Zeichen.** Auf loginds `PrepareForShutdown` blendet der Compositor in einer Viertelsekunde
zum grauen Zeichen auf Schwarz, dem Bild, mit dem der nächste Start beginnt. Bis es steht, hält er das Herunterfahren auf
(`Inhibit`, `delay`, wie vor dem Schlaf), dann gibt er das Bild an den Kernel ab. Der Aufseher behält seine Karten auch gestoppt
(`FileDescriptorStorePreserve=yes`), sonst stellte der Kernel mit dem letzten Schließen die Konsole her. Sind die Sitzungen
beendet, übernimmt `beize-splash --down` (`beize-splash-down.service`), sobald logind die Karte loslässt; mit dem `@` in `argv[0]` überlebt es systemds letztes
Töten und hält Karte und Bild, bis der Rechner aus ist. Hat systemd etwas zu sagen (eine Unit hängt), erscheint sein Text.
Nach diesem Bild zeichnet der Compositor nicht mehr; der Kernel vergisst es, sobald ein anderes zu sehen ist. Kommt das
Herunterfahren doch nicht, zeichnet er in neue Puffer weiter, und der Desktop ist zurück.

#### 1.2 `beize-login`: ein Aufseher und Prüfer je Anfrage

Wie GDM: ein kleiner Dienst, der dauerhaft läuft, und Prozesse je Anfrage für PAM.

**Der Aufseher `beize-login.service`** (root, `Type=notify`, ohne Netz, `CAP_SYS_TTY_CONFIG`,
Zugriff auf `/dev/tty*` und die DRM-Karten) kann:

- den Greeter starten und beenden (`beize-greeter.service`) und Sitzungen öffnen (§1.3),
- VTs vorbereiten und umschalten,
- Sitzungen bei logind beobachten.

Er hat immer genau ein Ziel: den Greeter oder den Desktop eines Kontos. Nach allem, was er hört,
arbeitet er darauf hin (`logic.rs`, `settle`): starten, was gebraucht wird, umschalten, sobald es
bereit ist, beenden, was dahinter liegt, sobald es zu sehen ist. Eine Meldung ändert nur, was er weiß;
sie bringt nie selbst etwas nach vorn, denn bis sie ankommt, kann das Nächste schon geschehen sein.
Die Entscheidungen berühren den Rechner nicht selbst (`computer.rs` tut es). Darum geht ein Test jede
Reihenfolge durch, in der sich zwei Leute an- und abmelden und Desktops, Greeter und der Aufseher
selbst abstürzen, bis zu drei Dinge auf einmal: Nie bleibt ein toter Bildschirm, nie wartet eine
Anmeldung für immer.

Jede Sitzung ist bei ihm in einem von drei Zuständen: sie startet, sie ist zu sehen, oder sie endet
(Abmelden). Ein Neustart oder Halt des Aufsehers verliert davon nichts, die Sitzungen laufen weiter:
Er findet sie an ihren Units, wo jede war an einer Marke in `/run/beize-login/sessions`
(`RuntimeDirectoryPreserve=yes`): `shown`, sobald ihr Desktop zu sehen war, `ending` beim Abmelden,
keine, solange sie startet. Der Zustand der Unit kann es nicht sagen, sie ist vom ersten Augenblick
an aktiv. Meldet sich jemand an, dessen Sitzung noch startet, kommt ihr VT nach vorn. Die Units der
Sitzungen und der Greeter sind vor ihm geordnet (`Before=beize-login.service`): Beim Herunterfahren
endet er zuerst und startet nie den Greeter für ein System, das gerade ausgeht. Seine Sockets
bleiben, während er neu startet: Was sich verbindet (das „bereit“ eines Compositors, das Abmelden,
PAM), wartet und geht nicht verloren. Sie enden nur, wenn die Konsolen-Anmeldung VT 1 übernimmt
(§1.4, `Conflicts=getty@tty1.service`), damit dann keine Verbindung ihn wieder startet.

Er hält einen fd auf jede DRM-Karte, ohne Master. So greift lastclose nie, auch nicht, wenn ein
Compositor abstürzt (`open_count`, `drm_file.c:440-441`).
- Wer eine Karte ohne Master öffnet, wird von selbst Master (`drm_auth.c:326-327`). Darum öffnet
  der Aufseher eine Karte erst, wenn das Startbild oder logind sie hat, und gibt den Master sofort
  ab (`DROP_MASTER`).
- Solange der fd offen ist, lässt sich nouveau nicht entladen (`rmmod`). Das betrifft nur
  Entwickler.
- Über einen Neustart des Aufsehers hält systemd die fds (fd-Store, `FDSTORE=1` mit dem Namen der
  Karte, wie logind die Geräte seiner Sitzungen hält). Es gibt keinen Augenblick, in dem ein
  abstürzender Compositor eine Karte als letzter schließt. Zurück nimmt der Aufseher nur eine fd,
  die noch dieselbe Karte ist (Gerätenummer). Eine verschwundene Karte lässt er los, sonst lebte
  ihr Gerät im Kernel ewig weiter. Gestoppt behält er sie, für das Bild beim Herunterfahren (§1.1); nur wenn die
  Konsolen-Anmeldung übernimmt, gibt er sie ab.

**Was der Aufseher von logind nimmt und was nicht** (Gutachten Architektur 4 und 9, entschieden
17.12. mit dem Besitzer: nichts davon gebaut außer dem fd-Store, weil es weder schneller noch
zuverlässiger würde):

- **Wer vorn ist und das Umschalten: weiter der VT.** Auf einem Seat mit VTs ist loginds
  `ActivateSession` nichts anderes als `chvt(vtnr)` (`logind-session.c:756-761`): nicht schneller,
  nicht anders. „Wer ist vorn“ über `ActiveSession` kostete je Entscheidung einen Bus-Aufruf statt
  eines ioctl und einen neuen Wartezustand (umschalten erst, wenn die Sitzung des Greeters bei
  logind steht; heute sofort auf VT 1), ohne dass etwas anders zu sehen wäre. Die
  Konsolen-Anmeldung als Rückfall braucht `VT_ACTIVATE` ohnehin, `getty` ist keine Sitzung. Neu
  abzuwägen, sobald Beize einen Seat ohne VTs hat (dort schaltet nur logind).
- **Das Ende einer Sitzung: ihre Unit, nicht logind.** Die Unit endet im Augenblick, in dem
  `beize-session` endet. logind meldet das Ende erst mit `SessionRemoved`, und das kommt erst, wenn
  alle Prozesse der Sitzung weg sind; im Zustand `closing` kann sie stehen bleiben
  (`KillUserProcesses=no`), und diesen Wechsel meldet logind nicht (`State` wird nie per
  `session_send_changed` gesendet). Mit logind käme das Ende später und ungenauer.
- **Keine feste Verbindung je Compositor.** Jede Meldung (`Prepared`, `Ready`, `NoScreen`,
  `Logout`) bleibt eine eigene Frage mit Antwort. Eine feste Verbindung spart nur den Aufbau einer
  Verbindung je Meldung, wenige je Anmeldung zu je einigen zehn Mikrosekunden. Dafür risse jeder
  Neustart des Aufsehers alle Verbindungen ab (angenommene Verbindungen sterben mit dem Prozess,
  nur die Sockets bleiben), jeder Compositor müsste neu verbinden und neu sagen, wo er steht. Den
  Tod eines Compositors zeigt schon das Ende der Unit, und den Absender prüft der Aufseher schon
  heute an seiner Cgroup.

**Der Greeter wartet auf die GPU.** Bis deren Treiber da ist (nouveau: Sekunden), gibt es nur das
Bild der Firmware (simpledrm, efidrm). Für logind ist auch das ein Bildschirm (`71-seat.rules`
gibt jeder DRM-Karte `master-of-seat`), und ein Greeter darauf verlöre ihn, sobald der Treiber
kommt. Darum fragt der Aufseher `beize-devices` (ADR 0035 §6) und startet den Greeter erst, wenn
keine GPU mehr startet. Das ist ein Ereignis, keine feste Frist: Wie weit eine GPU ist, sagt ihr Treiber
(`/sys/module/<name>/initstate`), und solange keiner geladen ist, udevs Warteschlange. Nach 10 s kommt der Greeter
trotzdem (wie bei GDM), damit eine kaputte Karte niemanden aussperrt.
- Kommt kein Treiber, nimmt der Compositor das Bild der Firmware. Kommt er danach doch, nimmt er es
  weg: Der Compositor endet, und der Greeter kommt auf der GPU wieder.
- Antwortet `beize-devices` nicht, wartet der Aufseher nicht.
- Bleibt eine Lücke: zwischen dem Ende von `systemd-udev-trigger` und dem ersten Eintrag in udevs
  Warteschlange. Der Aufseher startet lange danach; träfe es doch zu, gilt der vorige Punkt.

**Gestartet ist der Aufseher, wenn der Start gelungen ist** (`READY=1`): Der Greeter ist zu sehen,
mit Passwortfeld, oder ein Desktop, oder es ist kein Bildschirm angeschlossen. Letzteres meldet der
Compositor des Greeters (`NoScreen`), der dann auf einen wartet. `graphical.target` wartet darauf,
und danach urteilt `boot-health` (ADR 0020). Eine Version, in der niemand sich anmelden kann, gilt so
nicht als gut und geht zurück; ein Rechner ohne Monitor startet gut.

**Die Sockets** (alle in `/run/beize/`, das nur root beschreibt, alle über Varlink):

| Socket | Rechte | Wer ruft | Wer antwortet |
| --- | --- | --- | --- |
| `greeter` | 0660 `root:beize-greeter`, `Accept=yes` | der Greeter | `beize-login-auth@`: das Gespräch mit PAM |
| `unlock` | 0666, `Accept=yes`, `MaxConnectionsPerSource=1` | jeder Benutzer, nur für sich (`SO_PEERCRED`) | `beize-unlock@`: PAM für das eigene Konto, dasselbe Programm (`beize-login-auth unlock`) |
| `key` | 0600 root, `Accept=yes` | `beize-login-auth@`, `beize-unlock@` | `beize-key-check@` (`beize-tpm check-key`): ist das der Recovery-Key? Nur ja oder nein |
| `session` | 0666 | Compositor und Einstellungen eines Benutzers | der Aufseher: Abmelden, Rückweg der Sperre, Anzeige und Hintergrund |
| `login-control` | 0600 root | `beize-login-auth@` | der Aufseher: „Konto X ist geprüft, Sitzung öffnen“ |

Der Aufseher sieht die echte UID jedes Aufrufers. Er läuft im Namensraum des Systems, anders als
der Compositor (`PrivateUsers=self`, dort erscheint root als 65534).

**Das Gespräch mit PAM in Schritten** (Vorbild greetd):

- `Begin(name)` liefert die Fragen von PAM: Passwort, weitere Fragen (offen oder verdeckt, wie
  PAM sie markiert), Hinweise.
- `Answer(text)` antwortet, bis `Success` oder `Failure` kommt. Der Stapel enthält `account`.
- Die Sitzung öffnet der Aufseher für das Konto, das PAM geprüft hat (`PAM_USER`), nicht für den
  getippten Namen. So machen es sshd und GDM.
- Ein abgelaufenes Passwort lässt sich am Greeter nicht ändern: pam_unix schreibt nur
  `/etc/shadow`, die Konten der Menschen liegen in userdb (ADR 0019). Beize setzt kein
  Ablaufdatum. Tritt es doch ein, sagt der Greeter es in einem Satz. Ändern kommt mit
  `beize-accountsd`.
- pam_unix liest den Hash selbst (`pam_unix-try-getspnam`, `recipes/linux-pam.toml`). Ohne das
  startet es immer `unix_chkpwd`, dessen Kindprozess vor dem Start `setuid(0)` ruft
  (`support.c:564`), und das verbietet der Filter von `beize-login-auth@` (`~@privileged`).

**Raten kostet Zeit** (Anmelden und Entsperren gleich aufgebaut: `pam_faillock` mit `preauth`,
`authfail`, `authsucc` und `account`, sonst setzt ein Erfolg den Zähler nicht zurück; die Prüfer je
Anfrage dürfen `/run/faillock` schreiben, `UMask=0007`). Der Stapel hat die zweite Form aus
pam_faillock(8) (`[success=1 authinfo_unavail=die default=bad] pam_unix.so`): Der Code von pam_unix
kommt unverändert an. Die erste Form (`sufficient`) macht aus jedem Fehler `PAM_PERM_DENIED`, ein
falsches Passwort sähe aus wie ein Fehler von PAM. Was ein Code heißt, entscheidet eine reine
Funktion nach der Phase (`verdict`, mit Tests): in `auth` ist `AUTH_ERR` ein falsches Passwort, in
`account` ein „jetzt nicht“ (pam_nologin), alles andere ist PAM, das scheitert, und zählt nie als
Versuch.

- 2 s je Fehlversuch (`pam_faildelay`).
- Nach fünf Fehlversuchen in Folge ist das Konto 1 min gesperrt (`pam_faillock`, Linux-PAM,
  Zähler in `/run/faillock`). Das gilt über Verbindungen hinweg und für Anmelden und Entsperren
  gemeinsam. Gewollt: Wer fünfmal falsch entsperrt, wartet auch an der Anmeldung 1 min.

#### 1.3 Greeter und Sitzungen

**Der Greeter:** `beize-greeter.service` ist eine feste Systemunit (Vorbild
`gdm-launch-environment`):

- `User=beize-greeter`, `PAMName=beize-greeter`, `TTYPath=/dev/tty1`.
- `Environment=XDG_SESSION_CLASS=greeter XDG_SESSION_TYPE=wayland XDG_SEAT=seat0 XDG_VTNR=1`.
- pam_systemd bekommt diese Umgebung über systemd (`exec-invoke.c:1604-1608`,
  `pam_systemd.c:1865-1868`) und öffnet bei logind eine echte Sitzung der Klasse `greeter`. logind
  startet dafür einen Benutzermanager (`logind-user.c:412-417`).
- Das Home `/var/lib/beize-greeter` legt tmpfiles an. Darin liegen der Mesa-Cache und die
  Einstellungen des Compositors wie bei jedem Konto. Die Unit des Compositors bleibt unverändert.

Im Benutzermanager des Greeters laufen:

- `beize-compositor` im Anmeldemodus: keine Apps, kein Dock.
- `beize-login-ui` (Beize UI). Es liest aus einer Ablage, die nur root schreibt:
  - Konten mit Name, Bild und Hintergrund sowie das zuletzt angemeldete Konto in
    `/var/lib/beize/accounts/`. Die Ablage schreiben `beize-accountsd` und der Aufseher. Vorbild ist
    `/var/lib/AccountsService/icons`.
  - Die Tastaturbelegung des Systems (ADR 0017), oben rechts als Kürzel.
  - Das Netz über die lesenden Teile von `beize-wireless` und networkd.

**Die Sitzung eines Kontos** öffnet der Aufseher als transiente Unit:

- `User=<name>`, `PAMName=beize-session` (nur `account` und `session`, geprüft ist schon).
- `TTYPath=/dev/ttyN`, `XDG_SESSION_TYPE=wayland`, `XDG_SESSION_CLASS=user`, `XDG_SEAT=seat0`,
  `XDG_VTNR=N`. `XDG_VTNR` muss zum TTY passen (`logind-dbus.c:1187-1191`).
- `ExecStart=beize-session`. stdout und stderr gehen ins Journal, nie auf den TTY.
- Der Hauptprozess wandert in `session-N.scope`. `(sd-pam)` bleibt in der Unit und schließt die
  PAM-Sitzung, wenn er endet. So läuft auch run0.
- Die Sitzung erbt nichts von der Abschottung des Aufsehers. Sie ist eine Anmeldung wie jede
  andere.
- Weil sie gleich als `wayland` entsteht, wählt logind sie von Anfang an als Display-Sitzung. Die
  Lücke, die der logind-Patch schließt (ADR 0031, `beize-systemd/src/login.rs:7-10`), entsteht hier
  nicht. Der Patch bleibt für die Basis-Variante.
- Den VT sucht `VT_OPENQRY` (wie GDM). Die Desktop-Variante hat keine Gettys (`NAutoVTs=0`,
  `ReserveVT=0`).
- Ein Konto hat nie zwei Sitzungen, sie teilten sich seinen einen Benutzermanager und damit den
  einen Desktop. Ist seine Sitzung zu sehen, schaltet der Aufseher zu ihr (`ActivateSession`).
  Startet sie noch, wartet die Anmeldung mit. Endet sie gerade, öffnet er die neue, sobald sie
  geendet hat. Ob das Passwort dafür am Greeter oder an der Sperre gefragt wird, regelt Schritt 2
  (Sperre).

#### 1.4 Übergänge ohne Konsole

**Anmelden:**

1. Das Passwort stimmt; `beize-login-auth` sagt das sofort (`opening`). Der Greeter bleibt stehen, wie er ist, bis der
   Desktop dahinter fertig ist; das Feld nimmt nichts mehr an. Dauert es länger als eine Sekunde, drehen sich kleine Punkte im
   Feld, wie bei GNOME (`WORK_SPINNER_ANIMATION_DELAY`). Gewartet wird also vor der Bewegung, nicht in ihr (Besitzer 24.12.:
   vorher ging der Greeter sofort, und eine halbe Sekunde stand der bloße Hintergrund).
2. Der Aufseher öffnet die Sitzung auf VT N. Er setzt VT N in den Grafikmodus (`KD_GRAPHICS`),
   schaltet aber noch nicht um: **erst vorbereiten, dann umschalten** (Gutachten Architektur 2,
   Logik A8). Bis dahin bleibt der Greeter lebendig vorn, nicht eingefroren.
   - Der Compositor des Kontos startet im Hintergrund. logind gibt einer Sitzung, die nicht vorn
     ist, die Geräte pausiert (`TakeDevice`, libseat prüft nichts weiter, `logind.c:103-152`). Er
     baut Vulkan auf dem Render-Knoten, liest die Anschlüsse (ohne Master erlaubt), bietet den
     Bildschirm den Clients an, meldet systemd „bereit“ und wartet auf die Shell. Was den Master
     braucht – die Fläche des Bildschirms mit ihren Puffern und der erste Commit –, kommt erst
     nach dem Umschalten. Die Eingabegeräte ruhen bis dahin.
   - Das geht mit dem eigenen Vulkan-Treiber der GPU (NVK): Render-Knoten darf jeder öffnen (udev,
     `0666`). lavapipe braucht `/dev/udmabuf` für seine Puffer, und das gibt logind nur der Sitzung
     vorn (uaccess). Dahinter erzeugt, böte es den Clients für immer keine dmabufs. Ohne
     `/dev/udmabuf` meldet der Compositor darum sofort „vorbereitet“ und nimmt GPU und Bildschirm
     erst vorn, wie ohne Vorbereitung. Der Smoke prüft beide Wege (die erste Anmeldung ohne, danach
     mit freigegebenem `/dev/udmabuf`).
   - Sind die Leisten der Shell gezeichnet (oder endet sie, oder `SHELL_WAIT` verstreicht), meldet
     er „vorbereitet“ (`io.beize.Session.Prepared`, nur vom Compositor selbst, wie „bereit“).
   - Erst jetzt schaltet der Aufseher um (`VT_ACTIVATE`), wie GDMs `jump_to_vt` nach dem
     Grafikmodus. So gibt es kein Rennen mit logind, das den Grafikmodus erst bei `TakeControl`
     setzt (`logind-session.c:1467-1516`).
   - Zwischen Umschalten und erstem Bild liegen nur noch die Fläche und ein Bild (gemessen
     0.5.144 vorher: 0,62 s Benutzermanager, Vulkan, Shell, alles nach dem Umschalten).
   - Ein Konto, dessen Sitzung der Aufseher nach einem eigenen Neustart im Start findet, holt er
     sofort nach vorn: Ob ihr „vorbereitet“ schon kam, weiß er nicht, und ein Compositor, der
     vorn ist, zeigt sich auch unvorbereitet.
   - Kommt „vorbereitet“ nie, hat das ein Ende: Endet die Sitzung, ist der Greeter ohnehin vorn;
     hängt der Compositor, beendet ihn sein Watchdog (er beginnt mit „bereit“ an systemd).
3. Der Greeter verliert den Master (`PauseDevice`). Das Bild bleibt stehen. `CLOSEFB` braucht es
   hier nicht: Der Greeter endet erst, wenn das erste Bild des Desktops seinen Framebuffer auf der
   Ebene ersetzt hat. Sein RMFB trifft dann keine Ebene mehr. Der Zeiger bleibt, wo er war (Besitzer 24.12.): Der neue
   Master liest seinen Platz an der Zeigerebene ab. Beim Abmelden zeigt ihn der Greeter ab dem ersten Bild. Beim Anmelden ist er
   verborgen: Der Greeter nimmt ihn mit dem ersten Tastendruck weg (AppKit: `setHiddenUntilMouseMoves`) und lässt auf der Ebene einen
   durchsichtigen Pfeil stehen, damit der Platz lesbar bleibt; der Desktop zeigt ihn mit der ersten Bewegung (nach dem Entsperren ebenso). Sonst stünde er still,
   solange die Eingabegeräte wechseln, und spränge dann.
4. Der Compositor des Kontos übernimmt den Modus ohne Umstellung (§2) und zeichnet sein erstes
   Bild. Ab da ist alles eine Bewegung: Das stehende Bild des Greeters, das der neue Master lesen kann (`GETFB2`,
   `Gpu::standing`), vergeht und setzt sich mit dem Hintergrund, Menüleiste und Dock landen. Geht das nicht, kommt alles aus
   Schwarz, und das Journal sagt, warum. Beim Abmelden ebenso, vom Desktop zum Greeter. Dann meldet er „bereit“. Das zählt nur vom
   Compositor selbst: Der Aufseher prüft die Cgroup des Aufrufers (`SO_PEERPIDFD`), nicht nur die
   UID. Ist das Konto schon angemeldet, schaltet der Aufseher zu dieser Sitzung, und der Compositor
   meldet „bereit“ nach seinem ersten Bild danach. Der Test schickt „bereit“ von einem anderen
   Prozess desselben Benutzers: der Aufseher übergeht es und sagt das im Journal.
5. Erst dann beendet der Aufseher den Greeter. Der ist pausiert, also räumt Smithay beim Ende nichts
   ab: Ohne Master überspringt der Drop `clear_state` (`surface/atomic.rs:1032-1037`), und das RMFB
   nach `CLOSEFB` geht ins Leere (`drm_framebuffer.c:450-453`). Ein Patch an Smithay ist nicht
   nötig. Das belegt ein Test mit Gegenprobe.
6. **Scheitert der Desktop**, weil die Unit der Sitzung oder der Compositor vor „bereit“ endet oder
   `failed` meldet, wartet der Aufseher nicht auf eine feste Zeit. Er setzt VT N zurück auf
   `KD_TEXT` (fbcon zeichnet nichts, §1.1) und schaltet auf VT 1. Der Greeter zeigt den Grund in
   einem Satz.
   - Ohne das Zurücksetzen hinge es: Ein VT in `VT_AUTO` und `KD_GRAPHICS` lässt kein Wegschalten
     zu (`vt_ioctl.c:1260-1264`).
   - **Hängt der Desktop**, ohne zu enden, beendet systemd den Compositor (`WatchdogSec=20`, seine
     Schleife meldet sich alle 10 s; SIGABRT für einen Core, nach 5 s SIGKILL,
     `TimeoutAbortSec=5`). Die Sitzung endet mit ihm, und der Greeter kommt wie beim Absturz. Das
     ist die eine Ausnahme von „Ereignisse, keine Abfragen“ (ADR 0027 §6): ein Aufwachen des
     Hauptthreads je 10 s. Die Ruheprüfung lässt genau diesen Ping zu, belegt durch
     systemds Zeitstempel.
   - Das Ende einer Sitzung sieht der Aufseher am Zustand ihrer Unit, nicht erst, wenn systemd sie
     vergisst. Vergessen allein (`daemon-reload`, `daemon-reexec`) ist kein Ende, nur systemds
     Antwort `NoSuchUnit` oder der Zustand `inactive`. Eine Sitzung zählt nur, wenn logind sie als `user`, `wayland` und nicht `closing`
     führt. Jede Unit heißt einmalig (`beize-session-<name>-<ms seit Start>.service`), damit eine
     neue Anmeldung nie an einer abtretenden scheitert.
7. **Kann der Greeter nicht starten** (vier Starts, in denen er nie zu sehen war), übernimmt die
   Konsolen-Anmeldung VT 1 (`getty@tty1`, im Textmodus). Sie steht im Konflikt mit dem Aufseher und
   dem Greeter, die dadurch enden. Laufende Sitzungen bleiben, ein Desktop vorn bleibt vorn. Es gibt
   nie ein schwarzes Bild ohne Weg hinein.
   - Gezählt wird ohne Zeitfenster (`StartLimitIntervalSec=infinity`): Auf einem langsamen Rechner
     oder bei einem Hänger dauert ein Start länger als jedes Fenster, und er begänne ewig neu.
   - Jeder Start hat ein Ende: Compositor und `beize-login-ui` haben je 60 s bis „bereit“ (§1.1),
     dann SIGABRT für einen Core. Der Compositor verlängert das, solange seine Schleife läuft und er
     auf einen Bildschirm wartet (`EXTEND_TIMEOUT_USEC`).
   - **Kann der Aufseher selbst nicht starten**, kommt die Konsolen-Anmeldung über sein
     `OnFailure=`, aber erst, wenn systemd aufgibt (`RestartMode=direct`). Ein einzelner Absturz
     bringt ihn nur zurück.
   - Nur systemds Aufgeben zählt (`Result=start-limit-hit`). Ein Greeter, den der Aufseher selbst
     beendet, endet ohne Fehler, auch wenn er noch startete (`beize-session`).
   - Jeder Start zählt zur Grenze, auch die des Aufsehers. Zeigt sich der Greeter oder geht er mit
     Absicht, setzt der Aufseher sie zurück (`ResetFailedUnit`): Es zählt nur ein Greeter, der nie
     erscheint, nicht häufiges Abmelden.
   - Der Dienstemanager eines Kontos überdauert seine Anmeldungen (`UserStopDelaySec=`), auch der
     des Greeters. Darum beginnt jede Anmeldung mit frischen Grenzen (`beize-session`,
     `ResetFailed`): Sonst zählten Compositor, Shell und Greeter-Oberfläche die Starts früherer
     Anmeldungen mit und verweigerten nach ein paar schnellen den Start.
   - Ohne Passwortfeld ist der Greeter kein Weg hinein. Sein Compositor meldet „bereit“ darum erst,
     wenn `beize-login-ui` gezeichnet hat, nicht mit dem Hintergrund allein. `beize-login-ui` hat
     eine eigene Grenze (viermal), und `beize-greeter.target` hängt an ihm (`BindsTo=`). Es startet direkt neu
     (`RestartMode=direct`): Ein gewöhnlicher Neustart ginge über `failed` und beendete mit dem
     Ziel die ganze Sitzung des Greeters. Scheitert es dauerhaft, endet der Greeter, und nach
     dessen Grenze kommt die Konsolen-Anmeldung.

**Abmelden** (erst umschalten, dann enden):

1. Die Shell bittet den Aufseher über `session` um das Abmelden (`Logout`). Er nimmt das nur von
   der Shell oder dem Compositor des Kontos an (Cgroup wie bei „bereit“), sonst beendet logind die
   Sitzung direkt, wie ohne Aufseher (der Start ohne Desktop). Eine Sitzung, die nicht vorn ist,
   endet sofort, ohne Umschalten.
2. Der Aufseher startet den Greeter auf VT 1 im Grafikmodus und schaltet um, sobald dessen
   Compositor „vorbereitet“ meldet (das Passwortfeld ist gezeichnet), wie beim Anmelden. Bis dahin
   bleibt der Desktop lebendig vorn: kein stehendes Bild mit einem halb ausgeblendeten Dialog
   (0.5.144). Der Compositor des Kontos ist danach pausiert. Endete die Sitzung schon oder stürzte
   sie ab, ist nichts mehr zu zeigen: dann schaltet der Aufseher sofort.
3. Erst wenn der Greeter „bereit“ meldet, beendet der Aufseher die Sitzung bei logind
   (`TerminateSession`), und der Compositor endet. Hätte der Compositor zuerst
   geendet, gäbe logind die Geräte sofort zurück und setzte den VT auf `KD_TEXT`, schon beim Verlust
   des Controllers (`logind-session.c:1604-1619, 1671-1681`).

**Absturz des Compositors:** Hier lässt sich nichts aufgeben.
- Der Kernel räumt die Framebuffer des toten Prozesses ab (`atomic_remove_fb`). Er schaltet dabei
  die Ebene ab. Lehnt der Treiber eine CRTC ohne Primärebene ab, schaltet er die ganze CRTC ab
  (`drm_framebuffer.c:1043-1061, 1095-1097`). Dann stellt der Greeter den Modus neu ein, und der
  Monitor rastet ~2 s neu ein.
- Lastclose greift nicht (der Aufseher hält die Karte), und fbcon zeichnet nichts.
- Zu sehen ist also Schwarz, bis der Greeter kalt gestartet ist (Benutzermanager, Compositor,
  Vulkan), je nach Treiber mit einer Umstellung. Eine Konsole erscheint nicht. Den Grafikmodus von
  VT 1 setzt der Aufseher, solange VT 1 root gehört, sonst hat logind ihn für den Greeter schon
  gesetzt. Ob zwischen dem Umschalten auf VT 1 und dem ersten Bild kurz der Textmodus durchscheint,
  hängt an der Übernahme des Framebuffers und gehört zu Schritt 3 (Startbild,
  `DEFERRED_TAKEOVER`). Was nouveau tut,
  misst der Hardware-Test. Ein Absturz ist der Fehlerfall; hier zählt, dass man sicher bei der
  Anmeldung landet.

#### 1.5 Sperre: `beize-lock`

`beize-lock.service` ist ein eigener Prozess in der Sitzung, wie `loginwindow` neben dem Dock: dasselbe
Programm wie der Greeter (`beize-login-ui lock`), nur für das eigene Konto. Sein Ein-/Aus-Knopf fragt erst (Wunsch des
Besitzers), mit den Worten des Beize-Menüs: Anders als am Greeter enden hier die Apps der Sitzung.

- **Gesperrt ist der Compositor, nicht das Programm** (`lock.rs`): Super+L, „Lock Screen“ im Beize-Menü, der
  Bildschirm, der ohne Eingabe ausgeht, logind (unten). Ab da zeigt er nur den Hintergrund, bis die Sperre
  da ist, und nur ihr gibt er Tasten und Zeiger.
- **Eine Unit statt eines Kindes** (geändert 21.12.; vorher `WAYLAND_SOCKET` und `ext-session-lock-v1`):
  Ein Kind liefe in der Sandbox des Compositors. Der erkennt die Sperre an der cgroup ihrer Unit, wie die
  Shell, und nur von ihr nimmt er „entsperrt“ an (`beize_shell_v1.unlock`). So nimmt sie dieselbe Fläche, dasselbe Glas
  und dieselbe Ankunft wie der Greeter; `ext-session-lock-v1` kennt nichts davon. Ein Programm, das der
  Benutzer ohne Sandbox startet, könnte sich in diese cgroup setzen (wie bei der Shell, `trust.rs`);
  Apps in einer Sandbox können es nicht. Fremde Sperrprogramme gibt es bei Beize nicht.
- **Stirbt sie, bleibt gesperrt.** systemd startet sie neu, mit wachsender Pause (0,1 bis 4 s), ohne aufzugeben.
  Nach dem Entsperren beendet der Compositor ihre Unit, sobald ihr Bild vorbei ist.
- **Was entschieden wird, steht für sich** (`lock/logic.rs`, 22.12., wie in §1.2): welches Programm gerade die Sperre ist,
  welche Fläche die Tastatur hat, wessen Wort entsperrt. Eine Sperre von davor, die noch lebt, ist keine mehr;
  Aufträge an systemd gehen der Reihe nach hinaus. Ein Test geht jede Reihenfolge durch.
- **Rückweg nach fünf Abstürzen in Folge:** Jede Sperre, die sich nach der ersten verbindet, solange gesperrt
  ist, heißt: Die vorige endete ohne Entsperren. Nach fünf fragt der Compositor `beize-login`
  (`io.beize.Session.LockBroken`, nur der Compositor des Kontos) und hält die Verbindung offen. Der Greeter
  kommt nach vorn; meldet sich dort dieses Konto an, antwortet `beize-login` auf dieser Verbindung, der
  Compositor entsperrt, und der Desktop kommt zurück wie bei jedem schon angemeldeten Konto. Anmelden ist
  hier Entsperren: dasselbe Passwort, dieselbe Grenze fürs Raten (§1.2). Die Antwort gilt
  nur für das Sperren, für das gefragt wurde. Vorbild KWin, das nach wiederholten Abstürzen aufgibt (dort
  mit dem Hinweis, an einer Konsole `loginctl unlock-session` zu tippen). Nicht gezählt wird eine Sperre,
  die schon vor ihrer Verbindung stirbt; dann bleibt der Hintergrund ohne Feld.
- **Das Passwort prüft `beize-unlock@`** über `/run/beize/unlock`:
  - Nur für das eigene Konto nach `SO_PEERCRED`. Der Stapel `beize-unlock` hat `auth` und
    `account`, ein gesperrtes oder abgelaufenes Konto entsperrt also nicht.
  - Nur die Sperre darf fragen (ihre cgroup): Ein anderes Programm könnte sonst die eine Verbindung
    je UID halten, und niemand käme mehr hinein. Geraten wird nicht schneller als an der Anmeldung (§1.2).
- **Der Schlüsselbund bleibt offen** (Besitzer 21.12., wie macOS): Das Passwort der Anmeldung schließt
  ihn einmal auf, er schließt sich mit dem Abmelden. Die Sperre braucht das Passwort also nur zum
  Prüfen und gibt es nicht weiter; später genügt ihr ein Fingerabdruck (§8). Der Preis: Der Schlüssel
  liegt auch gesperrt im Arbeitsspeicher. Den Schlüsselbund und den Weg des Passworts von
  `beize-login-auth@` in die Sitzung baut die Stufe mit den Apps (Brave, 1Password).
- **logind:** `Lock` (auch `loginctl lock-session`) sperrt, ebenso der Schlaf (§4): Er wartet (`Inhibit`, `delay`), bis
  alles schwarz und die Sperre dahinter gezeichnet ist, höchstens so lange, wie logind es zulässt. Bis logind sagt, dass der
  Schlaf vorbei ist, weckt keine Eingabe den Bildschirm, und nichts entsperrt: Ein Passwort, das noch geprüft wird, verfällt,
  sonst stünde der Desktop für jeden offen, der den Rechner weckt.
  Eine Sitzung, die gerade erst startet, hört von diesem Schlaf nichts. Darum gilt ein Passwort nur ohne Schlaf dazwischen:
  `beize-login-auth` merkt sich zu Beginn, wie lange der Rechner bisher schlief (`CLOCK_BOOTTIME` minus `CLOCK_MONOTONIC`, zählt der
  Kernel selbst), und lehnt danach ab, wenn es mehr wurde. Der Wert geht mit in die Sitzung (`BEIZE_SLEPT`); schlief der
  Rechner, bevor sie logind zuhört, startet sie gesperrt. Auf `Unlock` hört der Compositor
  nicht, denn das darf jeder Prozess des Benutzers schicken (`logind-session-dbus.c:273-287`).
- **Gesperrt heißt:**
  - Nur die Flächen der Sperre sind zu sehen. Fenster, Popups, Overlays, Cursor der Clients und
    Eingabemethoden sind verborgen.
  - Es gilt kein Tastenkürzel außer denen der Sperre und den Tasten für Lautstärke und Helligkeit.
  - Bildschirmaufnahmen sehen nur die Sperre.
  - Ein neu angesteckter Monitor bleibt schwarz, bis er eine Sperrfläche hat.
- Stürzt die Shell ab, betrifft das die Sperre nicht. Stürzt der Compositor ab, endet die Sitzung
  (wie macOS), und der Greeter kommt (§1.4). Hinter der Sperre wird nichts sichtbar, denn die
  letzte Ebene zeigte die Sperre.

### 2. Ein Modus ab dem Start

- Startbild, Greeter und Compositor wählen den Modus mit **einer** Funktion (ADR 0027 §6: größte
  Bildrate des bevorzugten Modus). Gleich bleiben müssen auch VRR, max bpc, Farbraum und das
  Link-Training (`gpu::retrain`).
- **Anzeige je Rechner, Hintergrund je Konto** (wie macOS):
  - Modus, Maßstab und Drehung liegen in `/var/lib/beize/display`. Startbild, Greeter und
    Compositor lesen sie. Bei einer Einstellung je Konto käme beim Anmelden doch ein Modeset (GDM
    kopiert dafür `monitors.xml`).
  - Den Hintergrund jedes Kontos legt der Aufseher in `/var/lib/beize/accounts/<name>/` ab, damit
    Greeter und Sperre ihn zeigen. Er nimmt dafür nie einen Pfad (sonst könnte ein Benutzer root
    jede Datei in die Ablage kopieren lassen, etwa `/etc/shadow`) und dekodiert kein Bild. Der
    Compositor des Kontos schickt fertige Pixel in Größe des Bildschirms als memfd
    (`SCM_RIGHTS`). Der Aufseher prüft nur Größe und Format, höchstens 64 MiB, und schreibt.
  - `session` nimmt je UID höchstens vier Verbindungen an, damit niemand den Dauerdienst flutet.
  - Geschrieben wird beides über `session`, nur von der aktiven Display-Sitzung am Platz. Geprüft
    wird mit `sd_uid_get_display` und „aktiv“ wie `beize-systemd/src/login.rs`, denn Compositor und
    Einstellungen laufen nicht in der Sitzung.
- Smithay setzt beim ersten Commit immer `ALLOW_MODESET` (`atomic.rs:816-829`). Ob umgestellt
  wird, entscheidet der Kernel. Darum prüft der Compositor vorher mit einem `TEST_ONLY`-Commit
  ohne `ALLOW_MODESET` und meldet ins Journal, was er tut (`mode: taken over` oder `mode: set`).

### 3. Ablauf, wie er zu sehen ist

1. Firmware mit Herstellerlogo (nicht änderbar).
2. systemd-boot ohne Menü, dann sofort das Beize-Zeichen (Boot-Stub), kurz darauf das Licht darüber.
3. Der Grafiktreiber kommt, noch in der initrd, und mit ihm die eine Umstellung in den Modus, der bleibt. Dabei wird es einmal
   schwarz, bis der Monitor eingerastet ist; das ist seine Zeit, nicht die von Beize. Je früher die Umstellung, desto früher das
   nächste Bild: darum steht vor ihr nichts, was warten kann. Auf einem schnellen Rechner ist das Licht dann schon vorbei und das
   nächste Bild die Anmeldung (Besitzer-PC, 0.5.156); es hält nichts auf, um gesehen zu werden.
4. Der Greeter blendet vom Zeichen in die Anmeldung über (Hintergrund, Uhr, Konto).
5. Nach dem Passwort bleibt die Anmeldung stehen, bis der Desktop fertig ist, und geht dann in einer Bewegung in ihn über
   (§1.4).

Sperren und Entsperren sind dieselben Überblendungen in der Sitzung. Gestaltung, Maße und Dauer
der Blenden folgen ADR 0032 und 0033 und den Bildern des Besitzers. Der Besitzer nimmt sie auf der
Hardware ab.

### 4. Wann gesperrt wird

- **Super+L:** Windows hat Win+L, GNOME Super+L. macOS' Strg+Cmd+Q passt nicht, denn Beize spricht
  Strg wie Windows (ADR 0028). Dazu „Lock Screen“ im Beize-Menü.
- **Vor dem Schlaf:** Der Bildschirm wird in einer Viertelsekunde schwarz, die Sperre entsteht dahinter (Besitzer 24.12.: Sie
  zu zeigen, solange der Kernel noch die Platten schreibt, sah nach Sperren aus, nicht nach Schlaf). Die Sitzung hält bei
  logind eine `delay`-Sperre (wie GNOME) und gibt sie erst frei, wenn alles schwarz und die Sperre gezeichnet ist. Die CRTC
  bleibt an: So stellt der Kernel den Monitor schon beim Aufwachen wieder an, und die Sperre blendet mit dem ersten Bild ein.
- **Der Einschaltknopf am Gehäuse schläft** (Besitzer 24.12., wie Windows, macOS und GNOME; `HandlePowerKey=suspend`).
- **Nach Leerlauf:** Der Bildschirm geht nach 10 min aus und sperrt dabei, gesperrt schon nach 1 min. So machen es GNOME und
  macOS. Einstellbar wird das mit den Einstellungen.

### 5. Rechte

| Aktion | Wer | Nachfrage? |
| --- | --- | --- |
| Konten auflisten (Name, Bild, Hintergrund, zuletzt angemeldet) | `beize-greeter` (liest die Ablage) | nein |
| Anmelden (`Begin`/`Answer`) | `beize-greeter` über `greeter` | Passwort des Kontos; 2 s je Fehler, 1 min nach fünf |
| Zu einer bestehenden Sitzung schalten | `beize-greeter` | Passwort des Kontos |
| Neustart, Ausschalten vom Greeter oder von der Sperre | `beize-greeter` bzw. `beize-lock` über logind | an der Sperre ja (Rückfrage, keine Anmeldung: die eigene Sitzung). Am Greeter nein. Die Vorgaben von logind erlauben der aktiven Sitzung am Platz das auch, wenn andere angemeldet sind (`reboot-multiple-sessions`: `allow_active=yes`); Beize übernimmt sie. |
| Entsperren (`Unlock`) | Benutzer, nur für sich | Passwort; dieselben Pausen |
| Entsperren mit Fingerabdruck oder Schlüssel (§8) | Benutzer, nur für sich, nicht nach dem Einschalten | der Finger oder Schlüssel; dieselben Pausen |
| Passwort neu setzen (§8) | `beize-greeter` über `greeter`; die Sperre über `unlock`, nur für sich | Recovery-Key; 3 s je Fehler |
| Eigene Sitzung sperren | Benutzer (Tasten, Menü, logind `Lock`) | nein |
| Rückweg der Sperre | der Compositor des Kontos über `session` | Passwort im Greeter |
| Anzeige und eigenen Hintergrund schreiben | aktive Display-Sitzung am Platz über `session` | nein |
| Abmelden | der Benutzer selbst | Bestätigungsdialog (ADR 0028), kein Passwort |
| Alles | root | – |

Das Passwort liegt nur in Puffern, die nach dem Senden genullt werden (ADR 0031), und steht in
keinem Log.

### 6. Mehrere Konten

Der Greeter zeigt das zuletzt angemeldete Konto. Gibt es mehrere, steht darüber eine Reihe mit den
Bildern aller Konten (macOS). Benutzer wechseln, ohne abzumelden, geht mit diesem Aufbau (eine
Sitzung je VT) und kommt später.

### 7. Text-Anmeldung

Strg+Alt+F1…F12 tun in der Desktop-Variante nichts und erreichen kein Fenster: Es gibt keine
Konsolen, zu denen sie führen könnten. Am Greeter führten sie am Passwort vorbei zu einer Sitzung,
die noch da ist (eine abmeldende, später eine gesperrte). Zwischen Sitzungen schaltet nur der
Aufseher, wie bei macOS.

Die Desktop-Variante hat keine Gettys mehr (`NAutoVTs=0`, `getty@tty1` aus `running-units.txt`,
dort als `!getty@tty1.service` verdrängt, ADR 0025). `getty@tty1` bleibt eingeschaltet. Der Aufseher
steht mit ihm im Konflikt wie GDM, so läuft er im Start mit Desktop nicht. Im Start ohne Desktop und
als Rückfall, wenn der Greeter nicht starten kann (§1.4), meldet er wieder an.
Basis-Variante, Basis-Start (ADR 0026) und Wiederherstellung (ADR 0018) behalten sie. Für Notfälle
gibt es die Wiederherstellung.

### 8. Was sonst dazugehört (Besitzer 17.12.)

- **Nur seat0.** Mehrere Arbeitsplätze an einem Rechner (Multi-Seat) bieten weder macOS noch
  Windows; für normale Nutzer ist es kein Fall.
- **VTs bleiben.** Ein Kernel ohne VTs (ChromeOS, Android) nähme die Vorsicht mit Grafikmodus,
  Konsole und lastclose weg, und logind schaltete selbst, erst pausieren, dann umschalten. Dann
  stünde aber nirgends mehr Text auf dem Bildschirm: nicht die Abfrage des Recovery-Keys, nicht
  die Notfall-Shell, nicht die Wiederherstellung. Beize bräuchte ein eigenes Terminal auf DRM wie
  ChromeOS' `frecon`. Neu abzuwägen mit `beize-splash` (Bau Schritt 3), das ohnehin auf DRM
  zeichnet.
- **Fingerabdruck und Sicherheitsschlüssel wie macOS:** Nach dem Einschalten verlangt die
  Anmeldung immer das Passwort, denn nur es schließt den Schlüsselbund auf (Gutachten 5). Danach
  entsperren Fingerabdruck (fprintd) oder ein FIDO2-Schlüssel (pam_u2f) die Sperre. Das Gespräch
  mit PAM trägt beides schon: Hinweise und weitere Fragen (§1.2). Gebaut nach der Sperre.
- **Keine automatische Anmeldung.** Root entsperrt per TPM ohne PIN (ADR 0009); das Passwort ist
  die einzige Schranke vor den Daten. macOS schaltet sie mit FileVault aus.
- **Passwort vergessen** (gebaut 25.12.): Nach drei Fehlversuchen bieten Greeter und Sperre an (Klick oder
  Tab), das Passwort mit dem Recovery-Key (ADR 0009) neu zu setzen, wie macOS. Er ist eine Frage desselben
  Gesprächs wie das Passwort (`Begin` mit `recover`), danach zweimal das neue. Geschrieben wird es
  von `beize-accountsd`, die Zähler von `pam_faillock` für dieses Konto gehen, und am Ende entscheidet PAM mit
  dem neuen Passwort. Den Key prüft ein eigener Prozess, der nur die Platte liest: Das Gespräch mit dem
  Bildschirm kommt nicht an sie heran. Der Key steht beim Tippen offen da, 64 Zeichen blind tippt niemand richtig.
  Einen neuen Zugang öffnet das nicht: Mit dem Key setzt man es heute schon in der Recovery (ADR 0018).
- **Später, mit eigenem ADR:** Barrierefreiheit am Greeter (Bildschirmleser,
  Bildschirmtastatur), schneller Benutzerwechsel (§6).

## Prüfungen (Smoke, Desktop)

Keine festen Wartezeiten: Gewartet wird auf Meldungen im Journal oder auf der seriellen Konsole,
erst danach kommt `screendump`. Flackern zählen die eigenen Zähler (Modesets, abgeschaltete
Ebenen, wiederhergestellte Konsole über `drm.debug`), nicht `screendump`.

- **Startbild** (`greeter-start`): Das Licht läuft auf der Grafikkarte, von der initrd über den Wechsel der Wurzel, bis der
  Greeter dahinter fertig ist, im selben Modus wie er, und die Konsole nimmt den Bildschirm nie. Kommt der Treiber spät,
  läuft es auf dem Bild der Firmware und wechselt mit ihm. Beendet lässt es sein Bild stehen. Braucht es dafür eine
  Sekunde, wartet der Greeter und startet nur einmal. Text auf der Konsole
  beendet das Licht und ist zu sehen.
- **Herunterfahren** (`desktop-lock`): Vom ersten Bild des Zeichens an zeigt `screendump` nichts anderes, auch wenn Dienste
  noch Sekunden brauchen, auch nicht für einen Moment. Kommt das Ende nicht (systemd lehnt es ab), zeichnet der Desktop weiter.
- **Aufseher und Master:** Nachdem der Aufseher eine Karte geöffnet hat, bekommt der Greeter den
  Master. Gegenprobe: ohne `DROP_MASTER` scheitert `TakeDevice`.
- **Anmelden über QMP-Tasten:** Die Sitzung ist `wayland`, Klasse `user` und von Anfang an
  Display-Sitzung. Der Greeter ist danach beendet, der Compositor meldet `mode: taken over`, keine
  Ebene ging aus. Gegenproben: Mit absichtlich anderem Modus meldet er `mode: set`, der Test ist
  rot. Ein Greeter, der vor dem Pausieren endet, lässt die Ebene ausgehen, der Test ist rot.
- **Falsches Passwort:** Der Greeter bleibt, mit Hinweis.
- **Raten:** Von zwei gleichzeitigen `Unlock`-Verbindungen derselben UID wird die zweite
  abgewiesen. Nach fünf Fehlversuchen nimmt auch das richtige Passwort nichts an, bis die Sperre
  abläuft (im Test 5 s statt 1 min, `unlock_time`). Gegenprobe: ohne `pam_faillock` gelingt es
  sofort.
- **Rechte:** `Begin` von einem Benutzer wird abgewiesen (Socket). `Unlock` für ein fremdes Konto
  wird abgelehnt. Ein anderer Client bekommt `ext-session-lock` nicht.
- **Sperre:** Nach Super+L zeigt `screendump` nur die Sperre, Tasten erreichen kein Fenster. Mit
  dem Passwort ist entsperrt.
  - `kill -9` von `beize-lock` lässt gesperrt, der neue übernimmt.
  - Fünf Abstürze in Folge führen zum Greeter, nicht zu Schwarz. Dort entsperrt das Passwort.
  - Gegenprobe: Ein Compositor, der beim Tod der Sperre entsperrt, fällt durch.
  - Nach dem Entsperren läuft `beize-lock` nicht mehr.
- **Abmelden:** Greeter ohne abgeschaltete Ebene und ohne Konsole. Gegenprobe: Endet der Compositor
  vor dem Umschalten, zählt der Test die Konsole.
- **Absturz** (`kill -9` des Compositors): Greeter, keine Konsole. Ob dabei umgestellt wird,
  hängt am Treiber; der Hardware-Test misst es für nouveau.
- **Hänger** (`kill -STOP` des Compositors): Der Watchdog beendet ihn, der Greeter kommt.
- Nach Abmelden, Absturz, Hänger und scheiterndem Desktop ist VT 1 vorn
  (`/sys/class/tty/tty0/active`), nicht ein liegen gebliebener VT.
- **systemd lädt neu und startet sich neu** (`daemon-reload`, `daemon-reexec`): Der Desktop bleibt
  vorn, keine Sitzung gilt als beendet.
- **Falsche Absender:** „bereit“ und `Logout` von einem Prozess des Benutzers, der weder Compositor
  noch Shell ist, bleiben ohne Wirkung. Gegenprobe: die echten des Desktops im selben Test.
- **Greeter-Oberfläche stürzt ab** (`kill -SEGV`): Sie kommt wieder, der Compositor des Greeters
  bleibt derselbe.
- **Oft abmelden:** Sechs Greeter-Starts hintereinander, jeder erscheint, führen nicht zur
  Konsolen-Anmeldung.
- **GPU-Treiber kommt spät** (eine udev-Regel hält sein Ereignis auf): Der Greeter wartet und
  kommt auf der GPU. Gegenprobe: ohne das Warten kommt er nicht.
- **Kein GPU-Treiber, kein `beize-devices`:** Der Greeter kommt auf dem Bild der Firmware und, wird
  der Treiber geladen, auf der GPU wieder. Gegenprobe: ohne das Ende bei verschwundener Karte bleibt
  er aus.
- **Kein Bildschirm:** Der Start gilt als gelungen; kommt einer, erscheint der Greeter.
- **Aufseher stirbt** (`kill -KILL`): Er kommt wieder, ohne Konsole. Kann er nicht starten, hat die
  Konsolen-Anmeldung VT 1.
- **Greeter ohne Passwortfeld** (`beize-login-ui` hängt): Konsolen-Anmeldung, und der Boot gilt nicht
  als gut. Gegenprobe: meldet der Compositor schon mit dem Hintergrund „bereit“, ist der Test rot.
- **Greeter startet nie:** Die Konsolen-Anmeldung hat VT 1, Aufseher und seine Sockets sind
  beendet, eine Verbindung zum Socket startet ihn nicht wieder.
- **Hintergrund:** Ein Pfad statt Pixel wird abgelehnt, ebenso mehr als 64 MiB.
- **Scheiternder Desktop** (Compositor startet nicht): zurück im Greeter, mit Grund. Gegenprobe:
  ohne das Zurücksetzen auf `KD_TEXT` bleibt VT N stehen, und der Test ist rot.
- In keinem Journal steht ein Passwort.

## Konsequenzen

- Neu sind `beize-splash`, `beize-login` (Aufseher, `beize-login-auth@`, `beize-unlock@`),
  `beize-login-ui` (Greeter und, als `beize-lock.service`, die Sperre) und der Systembenutzer
  `beize-greeter`.
- Der Compositor bekommt dazu: den Anmeldemodus, das Sperren (§1.5), die
  Übernahme des Modus und das Abmelden mit erst umschalten, dann enden.
- Kernel: `FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER=y`.
- `beize-session` startet nicht mehr aus der Konsole. ADR 0027 §6 „Start“ wird ersetzt, sobald
  dieses ADR angenommen ist, dort und im Code (`beize-session/src/main.rs`).
- Die Smoke-Tests melden sich über den Greeter an statt über tty1.
- Anzeige-Einstellungen gelten je Rechner, der Hintergrund je Konto.
- Wann die Anmeldung erscheint, hängt an der GPU. Das Zeichen steht vorher da.

## Reihenfolge beim Bau

Jeder Schritt mit Smoke-Test und Gegenprobe, jeder für sich lauffähig:

1. **`beize-login` mit Greeter, Übergänge in den Desktop und zurück.** Das ist der Kern. Danach gibt
   es keine Text-Anmeldung mehr, und ein Absturz führt zur Anmeldung.
2. **Sperre** mit Rückweg.
3. **Startbild** (§1.1).
4. Gestaltung und Blenden am Vorbild, Abnahme auf der Hardware.
