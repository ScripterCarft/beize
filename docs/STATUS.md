# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs` (ausgewertete in `archiv/`). Hier wird
ersetzt, nicht angehängt; Erledigtes wird gelöscht, nur was daraus offen bleibt, steht hier.

## Stand (19.12.2026)

- **M3 Compositor:** Desktop mit Shell läuft auf dem PC des Besitzers (RTX 3070 Ti, NVK,
  2560×1440 @ 240 Hz). `main` ist 0.6. Messbau **0.5.142** (14.12., ausgewertet 15.12.,
  `D:\beize-test\results-20261215-173707`, Zweig `measure/desktop-0.5.142`): alles, was das
  Skript misst, grün – 0 fehlgeschlagene Units, keine Anzeige beim Start der Sitzung und beim
  Kommen der AirPods, das Kontrollzentrum öffnet mit seinen Werten (nichts kam nach), die Anzeige
  kommt bei Stiel, Tasten (auch bei 100 %) und App (3 von 3). **Stufe 1 (die vier Regeln) ist
  damit auf Hardware abgenommen.** Zwei Funde des Besitzers, beide am Log belegt:
  (1) „der Regler ploppt beim Erscheinen hart, ohne Animation“ ist kein Fehler, sondern die Regel
  aus 0.5.140 (`glide` in `shell/control.rs`: bevor die Anzeige ihr erstes Bild zeigte, steht der
  Regler gleich auf dem neuen Wert, eine Bewegung nach der anderen); ob er stattdessen vom alten
  Wert gleitet, entscheidet das Facelift am Vorbild.
  (2) „auf 100 % gezogen, dann am Stiel lauter: springt zurück“: Beize schickte im ganzen Mitschnitt
  kein `SetAbsoluteVolume` (83 Werte, alle von den AirPods), weil kein Ton lief (kein AVDTP
  Start). PipeWire hält die Lautstärke eines ruhenden A2DP-Transports zurück und schickt sie erst
  beim Abspielen (`transport_set_volume`, `bluez5-dbus.c` ~4077, seit 80f6ddf52 2021: „AVRCP
  volume would not applied on remote sink device if transport is not acquired“); der Stiel meldete
  den alten Wert der AirPods (62 → 56 %), und der gilt. Mit laufendem Ton nicht betroffen. Nächster
  Messbau: im Ruhezustand `Volume` am Transport setzen und mit btmon sehen, ob die AirPods es
  annehmen; wenn ja, mit Beleg an PipeWire. Weggehen bleibt ungemessen (überall Empfang).
  Daves Patch (240 Hz, EDID über DP-1) ist auf 0.5.141 gemessen; Antwort an Dave steht aus.
- **Fertig und auf Hardware abgenommen:** Animationen (ADR 0032, Werte von 0.5.131),
  Anmeldedialog (ADR 0031), Fokus (ADR 0030), Einrasten (0.5.134), Glas (B3.1, 0.5.133),
  Skalierung je Bildschirm (C0, ADR 0034). Fertig: Phase A, Phase B (B1, B3, B4), ADR 0035
  Stufen 1–4 (Treiber, Ton, Bluetooth, Geräte-Kette `beize-devices`, WLAN
  `beize-wireless`, rfkill, Medien über MPRIS, Helligkeit über DDC/CI `beize-brightness`).
- **Upstream:** `docs/upstream.md` (10.12. geprüft). Offen dort u. a. #44842 v3 (gesendet 11.12.) und
  der Dave Airlie zugesagte EDID-Test.
- **Beizes eigene Apps ohne KI-Assistenten** (Besitzer 11.12., für Mail, Übersetzer usw.): klassische
  Werkzeuge, die der Nutzer selbst beherrscht und deren Bedienung man sieht (etwa, dass *so* fett
  schreibt). Stille, kleine, örtliche Helfer wie Code-Vervollständigung sind gut; KI-Agenten im
  Terminal auch. Nichts, was gegen den Nutzer arbeitet: keine Werbung, keine Popups (Vorbild Brave,
  nicht Chrome).
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren.
- **CI:** `bz check` hängt nur vom Baum ab; Meldungen prüft `bz cve` jede Nacht als eigener Job
  (ADR 0022). `bz cve` vergleicht Versionen seit 10.12. selbst (NVD änderte seine
  Suche); das behebt die roten Nachtläufe bis 10.12., also dort nichts mehr suchen.

## Als Nächstes (Plan 28.11., Facelift 29.11.)

**Regel der Reihenfolge:** erst das, worauf alles Spätere steht, dann die Formensprache, dann
die Systeme. Nach jeder Stufe läuft Beize (`bz gate` grün). Beize wird erst fertig gebaut, dann
einmal von Grund auf gestaltet (Phase D, Auftrag in `docs/facelift.md`; der Besitzer startet
dafür einen neuen Chat auf hoher Stufe). Bis dahin ist alles funktional, nicht gestaltet.

**Zuerst, eigener Chat, vor allen Punkten unten (Besitzer 19.12.):** der Rettungsplan für Bauen,
Prüfen und CI, Auftrag in `docs/tempo-auftrag.md`.

0. **Stufe 1 fertig (15.12.):** die vier Regeln (erstes Bild vollständig, eine Ursache löst aus,
   kein stilles Aufgeben, eine Quelle je Wert) sind gebaut (Einzelheiten in Git und ADR 0032/0035)
   und mit 0.5.142 auf Hardware abgenommen. Daraus offen: Regel 3 für Medien (Sitzungsbus) und
   Helligkeit (ohne Dienst keine Reihe); fehlende Systembenutzer heilt `boot-health` (Stufe 5).

1. **ADR 0035 zu Ende** (Board des Besitzers: ASUS ROG Strix Z790-F, ALC4080 per USB,
   AX211). Bausteine sind geprüft (`follow`, `Following`, `polkit::Check`; Gutachten 2.12. ganz
   eingearbeitet, kein zweites am Ende der Stufe).
   - **Offen aus der Untersuchung 11.12.:**
     1. **Start**: scheitert `boot-health`, sagt es niemand (kommt mit den Mitteilungen, C1); ein Hänger
        ohne Panik braucht den Hardware-Watchdog (nach dem Messbau prüfen, ADR 0020).
     2. **Upstream (Einzelheiten `docs/upstream.md`):** iwd v2 an die Liste (13.12.); #45397
        geschlossen, unser Test von yuwatas #45405 dort kommentiert; #44842 wird nach dem nächsten
        Release gemergt. **Beim Besitzer:** #45396 dritte Fassung hochladen (siehe upstream.md),
        Dave antworten (240 Hz mit seinem Patch); iwd-Shutdown-Patch senden (`docs/upstream.md`). Danach warten (frühestens nach 4–6 Wochen nachfassen).
        In Beize danach `recipes/patches/systemd/0003` auf die dritte Fassung bringen (mit Gate). Im Smoke beobachtet, nicht
        Beizes Sache: iwds AP-Modus ließ nach Stop/Start das alte Passwort zu; ein bekanntes WPA3-Netz nimmt iwd
        nicht als WPA2. Echter Router beim Messbau: Handy-Hotspot mit WPA3, Passwort am Handy ändern.
     Später, für den Release (Firmen): WPA2/WPA3-Enterprise (802.1X), heute tut ein Klick nichts (`wifi.rs` `press`).
     Mit C3: Dialoge über ihrem Fenster (`set_parent`), xdg-activation mit dem Serial des Klicks oder aus einem
     Menü, relative-pointer und pointer-constraints für Spiele.
   - **Stufe 5:** Messbau 0.5.141 ausgewertet. Offen danach:
     - **Selbst heilen** (Besitzer 12.12.: keine stillen Fehler): `beize-boot-health` prüft, dass
       jeder Benutzer aus `sysusers.d` existiert, legt fehlende an und sagt es im Journal (das
       neu Fragen der Shell ist mit Regel 3 gebaut); was nicht heilt, zeigt das Modul mit Grund, später als Mitteilung (C1).
     - **Supervision Timeout upstream:** Antwort in Chen Zhangs Thread vorbereiten (`docs/upstream.md`),
       vorher BlueZ' `mgmt-tester`/`l2cap-tester` mit Patch 0005, neuer Testfall in `mgmt-tester`.
     Für den nächsten Messbau (`hw-test.sh` auf dem Messzweig): **Weggehen** an einem anderen Ort
     (btmon `Disconnect Complete` etwa 5 s nach dem Abreißen, Ton zurück auf dem EDIFIER); AirPods-
     Lautstärke im Ruhezustand (siehe Stand). `kernel/patches/0001` ist auf `main` noch drin; ob
     Daves Patch es ersetzt, entscheidet seine Antwort.
   - Quellen zum Lesen in WSL `~/upstream/quellen` (pipewire, wireplumber, bluez, iwd, pulseaudio,
     alsa-ucm-conf, rtkit).
2. **Updates, Start und Anmeldung als eine Stufe** (C4, ADR 0020, #15; Besitzer 15.12.).
   **Auftrag für einen neuen Chat** (Besitzer 15.12.: Updates und Sperrbildschirm macht ein anderer
   Chat, gut durchdacht, mit Agenten): Updates übers Internet, dabei Start, Herunterfahren und
   Update messen und kürzen; die Anmeldung/Sperre gleich mit, damit beim Wechsel in die Sitzung
   keine Umstellung 60 → 240 Hz mehr wartet. Der Chat arbeitet selbständig (Agenten für Prüfung und
   Gegenprüfung), fragt nur, was wirklich der Besitzer entscheidet, und löst jeden Punkt an der
   Wurzel; eigene Patches ohne Risiko kommen nach Beize, auch wenn Upstream sie (noch) nicht nimmt.
   **Reihenfolge**, damit nichts doppelt gebaut wird und Messdaten früh kommen:
   a. **Erledigt 15.12.** (je mit Gegenprobe, `bz gate` grün): `beize-update-cleanup` nur mit der
      Marke von `beize-updated` (ADR 0020); iwd beendet sich, sobald sein Aufräumen fertig ist
      (`recipes/patches/iwd/0003`, upstream vorbereitet); `DEFERRED_STRUCT_PAGE_INIT=y`; `boot-chain`
      auch für `getty@tty1`, `bluetooth`, `iwd`, `systemd-rfkill`. Wirkung auf Hardware misst b.
   b. **Messbau 0.5.143 gemessen (15.12., `D:\beize-test\results-20261215-195112`, nur ein Start):**
      RAM-Löschen parallel 659 ms (vorher 1,87 s), Cleanup übersprungen, xHCI-Trace vollständig
      (127 130 Zeilen, nichts verloren) – Auswertung offen. Die Neustarts ohne/mit ST100 fehlen:
      der Besitzer misst erst wieder mit 2c. Der Hänger beim
      Neustart steht unten (2b, „Hänger beim Neustart“).
      Weggehen mit den AirPods erst vor dem Release testen, nicht in jedem Messbau (Besitzer). Mit den Debug-Schaltern aus 1. (USB-Audio, udev, TPM, Herunterfahren), dazu die
      Gewinne aus a. (Kernel „deferred pages initialised“, iwd-Stopp, Weg bis zum Prompt) und
      `systemd-analyze plot` (gehört nicht ins Journal, darum hier); während der
      Besitzer misst, weiter mit c. Danach die belegten Ursachen beheben (Quirk/Fix im Kernel,
      udev, TPM-Aufräumen).
   c. **ADR 0036 angenommen (15.12.), Bau ab 16.12.** in seiner Reihenfolge: Anmeldung mit
      Übergängen, Sperre, Startbild, Gestaltung. **Schritt 1 (Anmeldung) gebaut 16.12.**, mit allen
      Punkten zweier Review-Agenten an der Ursache (Zustände je Sitzung, Neustart und Halt des
      Aufsehers, Reihenfolge beim Herunterfahren, PAM-Stapel nach pam_faillock(8), keine VT-Tasten,
      Hänger über den Watchdog, Rückfall zur Konsolen-Anmeldung, Sockets überdauern einen Neustart,
      frische Startgrenzen je Anmeldung, Frame nach Verlust des Bildschirms) und je einem
      Smoke-Test mit Gegenprobe; Dauerlauf (8× an- und abmelden) im Desktop-Smoke. Testwerkzeug:
      Zeitfenster per Journal-Cursor statt Uhr (der Gast springt bei der ersten NTP-Zeit ~2 s),
      rote Läufe behalten ihr ganzes Log (`build/work/logs/failed`), DCS-Folgen der Konsole
      (`ESC P+q…` nach `daemon-reexec`) werden entfernt. **Offen:** ein seltener roter Desktop-Lauf (1 von etwa 40; die
      Schleife vom 16.12. war 12/12 grün): nach Neustart des Aufsehers und sofortigem Absturz kam der
      Greeter 60 s nicht („the greeter starts“), Ursache unbelegt. Kommt er wieder, sichert der
      Fehler-Dump (`JournalOnFailure`) Journal des Greeters, Sitzungen, VT und Units. Beobachtet:
      WirePlumbers GLib-Assertion (einmal), Terminal-Probe in `desktop-menus` (einmal).
      **Sicherheitsnetze des Starts gebaut 17.12.** (aus den Gutachten unten: Architektur 1, Logik
      A1, A2, A4, A5, A6; Regeln in ADR 0036 §1.2 und §1.4, ADR 0035 §6), geprüft vom Szenario
      `greeter-start`, grün, sieben Gegenproben rot. Dabei gefunden: scheiterte das Ziel einer
      Anmeldung (`beize-greeter.target`), lief ihr Compositor weiter, und jede nächste Anmeldung
      endete nach 25 ms mit „the desktop already runs“ – `beize-session` stoppt ihn jetzt. Das
      kann auch der seltene rote Lauf oben gewesen sein (unbelegt). Gepusht (5143428). Der seltene rote Lauf
      wird nicht weiter gesucht (Besitzer: ohne Spur sinnlos), nur wenn er wiederkommt.
      **Messbau 0.5.144 gemessen (17.12., `~/hw-logs/results-20261217-160534`):** Der Greeter
      wartete auf nouveau (6,7 s „waits“, 8,27 s „no GPU starts“), kam auf `card0 (nouveau)`, nie
      auf dem Firmware-Bild, gezeigt bei 8,96 s; Start 31 s (20 s Firmware). Passwort → Desktop
      0,84 s, Abmelden → Greeter 0,69 s, kein Neueinrasten des Monitors (beide 240 Hz). Der
      Besitzer sieht beide Wechsel **hart**: beim Anmelden ~0,6 s stehendes Bild/schwarz (VT-Wechsel
      62,884 → erstes Bild des neuen Compositors 63,500, dann Hintergrund ohne Leisten bis 63,70),
      einmal kurz etwas Rotes unten (unbelegt, im Log nichts); beim Abmelden friert das letzte Bild
      mit dem halb ausgeblendeten Dialog ~0,5 s ein (der Compositor der Sitzung endet mitten in der
      Animation, der des Greeters samt neuem `user@` braucht bis 327,106). → Weiche Übergänge
      gehören zu 8 (Startbild/Übergaben): die Sitzung blendet vor dem Ende aus, der nächste
      Compositor übernimmt das stehende Bild und blendet von ihm über; der Greeter muss beim
      Abmelden nicht ganz neu starten. Die zwei Neustarts (mit/ohne ST100) fehlen noch; die
      Greeter-Oberfläche selbst findet der Besitzer „noch naja“. **Architektur 2 mit A3 und A8
      gebaut 17.12.** (erst vorbereiten, dann umschalten, ADR 0036 §1.4): VM 112 ms vorbereitet
      hinter dem Greeter, 108 ms vom Umschalten bis zum Desktop; Abmelden: der Desktop bleibt
      lebendig vorn, bis der Greeter vorbereitet ist (272 ms). lavapipe ohne `/dev/udmabuf`
      (uaccess, nur die Sitzung vorn) bereitet ohne GPU vor. Drei Gegenproben rot. Nächster
      Messbau: die Lücke auf NVK messen. **Reihenfolge ab hier (mit dem Besitzer 17.12.):**
      2. vor der Sperre: die kleinen Punkte A9, die fehlenden Tests – **gebaut
      18.12.**; **Messbau 0.5.145 gemessen (19.12., `~/hw-logs/results-20261219-112223` und
      `…-112647`):** Passwort → Desktop 1,08 s, Abmelden → Greeter 0,78 s, jeder Wechsel `mode: taken
      over`, nur der erste Greeter setzt den Modus; `sync` auf NVK höchstens 0,02 ms. Start 29,0 s:
      Firmware 18,1, Loader 0,6, Kernel 1,1, initrd 4,1, System 5,2; Greeter sichtbar nach 8,8 s,
      wartet auf nouveau. Der Besitzer: vor der Anmeldung noch Logs; beim Anmelden ~0,5 s schwarz,
      wirkt wie „Bild verloren“ (stört 2 von 5); beim Abmelden zu schnell und ohne Zeichen, dass der
      Klick ankam. Die zwei Neustarts mit/ohne ST100 fehlen weiter (Hänger).
      **Hänger beim Neustart** (zweimal: 15.12. 0.5.142 nach dem Update, 19.12. 0.5.145 „Restart“ im
      Greeter; 2 von 16 Neustarts auf 7.3.8, auf älteren Kerneln keiner bekannt): hinter dem letzten
      Journal-Eintrag, **Ursache nicht bewiesen**. Wahrscheinlichster Verdacht: nouveau macht bei jedem
      Neustart ein volles Suspend (`nouveau_drm_shutdown`, `nouveau_drm.c:1090`); möglich ist auch die
      Firmware nach dem Reset. Der Wächter war wirkungslos. Gebaut: drei Netze (ADR 0020). Bericht eines
      Agenten: `~/scratch/haenger/bericht.md`. Das Szenario `hanging-restart` hält die Platte an und
      verlangt, dass Kernel-Panik (mit Protokoll) und Wächter den Neustart beenden. **Nächster Messbau:** echte Wächterfrist (iTCO startet
      evtl. erst beim zweiten Ablauf neu), läuft der Timer nach einem guten Neustart weiter (dann träfe er
      Windows), mindestens 25 Neustarts, beim Hänger die Q-LED am Board ansehen und 10 min warten; danach
      `/var/lib/systemd/pstore` und das Journal des Starts vom 19.12. holen (liegt auf der Beize-Platte).
      nouveau erst ändern, wenn ein Protokoll ihn belegt (gehört dann upstream).
      **Große Schlussprüfung (Besitzer 19.12.): erst, wenn der Inhalt steht** (nach 3–8 und 2d:
      Anmeldung, Sperre, Startbild, Updates, offene alte Punkte), sonst schließt der Agent zu viel aus
      und wir drehen uns im Kreis; 2b endet mit einer Prüfung nur seiner eigenen Änderungen. Davor
      der Bericht an ihn (was ist messbar besser, wie weit sind wir, welche Nachteile), dann ein oder
      mehrere Agenten über ganz Beize: alle Dokumente und ADRs gegen den Code, Architektur und Plan; tut jeder
      Weg wirklich, was er soll; Leistung ohne Rückschritt, jeder Schritt gemessen; wo Werte gesetzt
      sind und warum; ob Ursachen behoben oder nur verdeckt sind; ob zu viel Eigenes da ist und der
      Code für seine Lösung minimal; Produktqualität. Kritisch, mit Beleg je Fund.
      **Designauftrag des Besitzers (19.12.), zu Punkt 4 und 6:** das Feeling fehlt, „weil nichts
      wirklich schwer ist“: An- und Abmelden brauchen einen Übergang, der Gewicht hat; eine klare
      Rückmeldung beim Abmelden; der Greeter eine echte Komposition statt „alles steht überall“; keine
      Logs vor der Anmeldung. Klänge später. Maßstab für alles: sauber, modern, schnell, effizient, wenige
      Fehlerquellen, ausgewogen.
      **2b. Durchsicht von ganz Beize** (Besitzer 17.12.; Bericht `docs/durchsicht-2026-12.md`).
      **Repariert 19.12.**, je mit Gegenprobe: der Compositor wartet nicht mehr auf die GPU (lavapipe
      hat keine Fences für KMS, ein Thread wartet, `render/waiter.rs`; auf NVK unverändert); der Smoke
      verlangt `sync` unter 1 ms und keine verworfenen Tasten; `beize-login` ruft systemd und logind
      ohne zu blockieren und sagt jeden Fehler; Neu-Koppeln wertet das Ergebnis, gleich welche Seite
      schneller ist; das Testwerkzeug folgt dem Journal, statt alle 200 ms zu fragen; rote Logs tragen
      Fehler und Stand. **Dauer:** längste Szenarien zuerst (ohne Gewinn: Smoke weiter 352 s); in der CI läuft der Bau neben der Prüfung,
      und der Kernel kommt aus dem Cache (war bei jedem Push 47 s). Bewusst nicht: schnellere
      Kompression nur für Tests (geprüft würde dann ein anderes Abbild als das, was ausgeliefert wird).
      **Offen daraus:** `pam.rs` `recv()` ohne Grenze (eigene Instanz `beize-login-auth@`); weniger
      vCPUs für die Szenarien ohne Desktop (B4); Shader-Cache in der VM (B5); die Fundstellen B10.
      Danach: 3. Architektur 5 mit dem
      Besitzer klären; 4. Design-Agent für Greeter und Sperre (Wünsche unten, „Greeter/Sperre neu
      denken“), Ergebnis in ADR 0036, Besitzer gibt frei; 5. neuer Greeter, dann Sperre (7), danach
      Fingerabdruck/Schlüssel zum Entsperren und Passwort neu setzen mit dem Recovery-Key (ADR 0036
      §8, Besitzer 17.12.; keine automatische Anmeldung);
      6. Startbild, Bild beim Herunterfahren, weiche Übergänge vom stehenden Bild (8); 7. der
      schnelle Start (6), Messbau; 8. Checkliste A1–A9/B1–B9 gegen den Code. Schnellere Tests:
      nach 7, früher wenn der Besitzer will. Dazu aus dem Bau: der Greeter wartet auf jede GPU,
      auch auf eine zweite, langsame, wenn die des Bildschirms schon da ist (mit 6); ein
      `beize-login-ui`, das erst nach „bereit“ hängt, beendet nichts (kein Watchdog, mit 4).
      **Gutachten Architektur (16.12., Agent; Urteil: Aufteilung bleibt, Übergabe ändern, vor
      Sperre und Startbild). Nichts davon ist vergessen, alles wird besprochen und umgesetzt
      (Besitzer):** (1) auf die echte GPU warten: **gebaut**. (2) **erst vorbereiten, dann
      umschalten: gebaut 17.12.** War: heute VT-Wechsel sofort (`main.rs:639`) und erstes Bild schwarz
      (`state/session.rs:124`), also Greeter → schwarz → Desktop; künftig `Prepared`/`Shown`,
      der Greeter läuft weiter bis der Desktop fertig ist (Windows, macOS). (3) Modus übernehmen
      statt neu setzen: **belegt 17.12.** Der Greeter setzt den Modus des Desktops (dieselbe
      `best_mode`), der Kernel stellt beim Anmelden nicht um (0.5.144: kein Neueinrasten); der
      Compositor fragt vor dem ersten Commit den Kernel (TEST_ONLY ohne ALLOW_MODESET) und sagt
      `mode: taken over`/`mode: set`, der Smoke verlangt beim Anmelden „taken over“ (Gegenprobe:
      Greeter mit anderem Modus, rot). (4) Aufseher
      schlanker: GPU-Dateien im fd-Store **gebaut 17.12.**; logind folgen statt Units und eine
      feste Verbindung je Compositor **entschieden: nicht** (Besitzer 17.12., ADR 0036 §1.2: weder
      schneller noch zuverlässiger) (Smoke `greeter-start`:
      nach `kill -KILL` hält der neue Aufseher die Karten aus dem Store, Gegenprobe rot). (5) Passwort
      erreicht kein PAM-Sitzungsmodul (Schlüsselbund für Brave, 1Password) – mit dem Besitzer
      klären. (6) Start schneller: gemeinsamer Pipeline-Cache, Wayland-Socket per systemd,
      Greeter-Manager vorab, GPU früher bereit – am Ende, erst muss der langsame Start gehen.
      (7) Sperre: sofort, „gesperrt starten“, derselbe PAM-Weg. (8) Bild beim Herunterfahren
      (mit dem Startbild). (9) Aufseher ohne VT-Nummern: **entschieden: nicht**, solange Beize nur
      Seats mit VTs hat (`ActivateSession` ist dort `chvt`, ADR 0036 §1.2).
      **Gutachten Logik (16.12., Agent, Schwere nachgeprüft):** (A1), (A2), (A4), (A5: Messung), (A6),
      (A3), (A8): **gebaut** (A3/A8 17.12.; A3 noch ohne eigenen Test, mit den fehlenden Tests). War: (A3) Neustart des Aufsehers während eine Sitzung startet: `adopt` zeigt den Greeter, später
      stoppt `desktop_shows` ihn, ohne zum VT der Sitzung zu wechseln – VT 1 tot vorn. (A7) = Gutachten (5). (A8) während der Desktop startet, steht der Greeter eingefroren mit
      gedimmtem Feld, dann schwarz = Gutachten (2). (A9) klein: auslaufende Sitzungen beim
      `adopt` **gebaut 17.12.** (wer sich gleich wieder anmeldet, wartet auf ihr Ende); doppeltes `Logout` **gebaut 17.12.** (dabei einmal ein Hänger:
      der Greeter kam nie, der VT blieb auf dem Desktop; das „bereit“ des Greeters schaltet jetzt
      nach dem, was vorn ist, ohne Merker – dafür keine sicher rote Gegenprobe, es ist ein
      Wettlauf); Weg zum Greeter **gemessen 17.12.** (VM, zweiter Start, zweimal 483/494 ms von
      `beize-login` bis „the greeter shows“): Unit und logind-Sitzung 50 ms, bis zum
      Benutzerdienst des Greeters (darin `pcrlogin` 60 ms, `beize-compositor-check` läuft
      daneben) 160 ms, bis der Compositor startet 50 ms, bis zum ersten Bild 90 ms, Greeter-UI
      bis gezeigt 130 ms. Kein einzelner Fresser; auf echter Hardware nachmessen (0.5.145);
      Neustarten/Ausschalten im Greeter **gebaut 17.12.** (schlichte Knöpfe unten wie macOS, ohne Rückfrage; mit jemand anderem angemeldet sagt der Greeter, dass es nicht geht; Aussehen mit dem Design-Agenten). (`hold_gpus` lässt entfernte Karten los: gebaut
      17.12., geprüft im Smoke `greeter-start` an simpledrms `card0`.)
      Fehlende Tests: gebaut 17.12. (Neustart des Aufsehers im Start: der Smoke tötet ihn nach „prepared“; zwei Konten: „guest“ per Pfeiltaste, eigener VT, danach wieder der Besitzer). Besitzer: keine Logs mehr, sobald die Firmware das
      Bild abgibt; die Lücke von 1,74 s (nouveau übernimmt) und die Zeit bis zur GPU (8,73 s) müssen
      besser – direkt nach dem Startbild angehen, das sie sichtbar und messbar macht.
      Vorbilder: `D:\beize-ref\Sperrbildschirm.jpg`, `sperrbildschirm-pinjpg.jpg` (macOS 26,
      „semi, aber richtig“). ADR 0036 (Start bis Desktop als ein Bild: Startbildschirm, Anmeldung, Sperre, Übergänge),
      gegengeprüft, dann bauen. Ziel: so früh wie möglich bereit, kein Flackern, kein schwarzer
      Moment, auf jedem Board gleich (eigener Startbildschirm statt Herstellerlogo; Vorbild Fedoras
      flicker-free boot, macOS, ChromeOS).
      **Greeter/Sperre neu denken (Besitzer 17.12., nach 0.5.144; Design-Agent vor dem Bau der
      Sperre, mit macOS vergleichen, „was will ein Nutzer“):** heute „halb designt“: Profilkreis zu
      durchsichtig, Passwortfeld komisch, Uhr. Gewünscht: oben dieselbe Leiste wie im Desktop, aber
      ganz minimal, nur Anzeige (kein Beize-Menü, kein Kontrollzentrum, nichts zum Bedienen):
      WLAN/Netz und die Tastatur (Kürzel mit Tastatur-Symbol), später Akku. Das
      Tastatur-Symbol nur dort, im Desktop nicht. Uhr und Datum groß, Tage abgekürzt
      („Thu Dec 17“); wie viel Gewicht sie bekommen, entscheidet der Entwurf. Unten zuerst nur das
      Profil (oder zwei); das Passwortfeld kommt erst mit Klick, Leertaste oder sobald man tippt.
      Ausschalten, Neustarten (alles, was geht, außer Abmelden) im Greeter, so platziert, dass es
      nicht stört und man es doch findet. Platz für spätere Mitteilungen. Offen: dasselbe
      Hintergrundbild für Sperre und Greeter? Zusammen mit den weichen Übergängen (8) und
      schnelleren Wegen: GPU bereit erst bei 8,3 s nach dem Kernel, Anmelden/Abmelden je ~0,7 bis
      0,8 s – verbessern, soweit Sicherheit es zulässt.
   d. ADR 0020 erweitern und Updates bauen (3. unten), samt Messung „Update-Neustart bis wieder
      angemeldet“.
   1. **Zeiten, geprüft 15.12. (Agent, nachgeprüft; 0.5.142, 38 Starts seit 26.10.).** Achtung: in
      `system-journal.log` sind Kernelzeilen um den Wechsel ins System Empfangszeiten von journald;
      echte Zeiten nur aus dem Binärjournal (`_SOURCE_MONOTONIC_TIMESTAMP`). Größte Posten:
      - **Firmware 17,5–29 s:** ~15,5 s POST (alle BIOS-Einstellungen gesetzt, `docs/hardware.md`),
        der Rest ist die Zeit im F8-Bootmenü (zählt mit). Nicht Beizes.
      - **USB-Hub 1-10.4 steht 4,27 s** (seit 0.5.137, snd-usb-audio): alle USB-Audio-Proben laufen
        nacheinander unter `register_mutex` (`sound/usb/card.c`), `hub_event` hält derweil den Hub;
        dahinter Tastatur (tippbar erst 11,54 s), Bluetooth, WLAN (systemd-rfkill bereit erst 12–24 ms
        nach dem Ende, 6/6 Starts) – „Startup finished“ +4 s. **Welches Gerät** (Verdacht ALC4080
        1-2, ST100 nicht ausgeschlossen) und **welche Anfrage**, ist offen; die Meldungen sind
        `dev_dbg`, `DYNAMIC_DEBUG` ist aus. Lösung nach Beleg: Quirk/Fix in `sound/usb` upstream.
      - **Kernel 1,87 s RAM löschen** (`INIT_ON_FREE`, ADR 0015, bleibt) auf einem Kern: seit a.
        parallel (`DEFERRED_STRUCT_PAGE_INIT`), ~1 s geschätzt, messen.
      - **initrd 1,7 s udevd-Stopp:** bekannt (`docs/hardware.md`, Patch usb-string-attrs, Greg
        lehnte v2 ab); neu: der ALC4080 braucht 1,66 s zwischen „device found“ und „strings“ (6/6).
        Greg will es in udev (`usb_id` liest keine Hub-Strings) – Vorschlag an systemd nach Beleg.
      - **Herunterfahren 1,36–1,56 s, davon 1,0 s iwd:** seit a. ohne feste Sekunde, messen.
      - **`beize-update-cleanup` 0,9 s vor dem Prompt:** seit a. nur nach unterbrochenem Update.
      - **TPM:** Setup 0,64–0,71 s, 0,23–0,32 s davon auf der Kette; „NV index space is exhausted“
        in jedem Start – NV-Belegung prüfen (alte Installationen?), sonst aufräumen.
      - **GPU nutzbar erst 8,73 s** (nouveau nicht in der initrd, GSP 1,8 s): ein Anmeldefenster
        beim Start wartet so lange; Prompt sichtbar erst 8,75 s.
      **Nächster Messbau misst:** `initcall_debug log_buf_len=16M`, xHCI-Tracepoints
      (`trace_event=xhci-hcd:…`, vorher in der VM prüfen) oder Messkernel mit `DYNAMIC_DEBUG` und
      `snd_usb_audio.dyndbg=+pt`, `udev.log_level=debug rd.udev.log_level=debug`, Debug-Log für
      systemd-rfkill und tpm2-setup-early, `printk.always_kmsg_dump=1` fürs Herunterfahren;
      Gegenprobe ein Start ohne ST100-Kabel. Nicht gemessen bisher: Dauer eines Updates (Holen,
      Prüfen, Schreiben) und „Update-Neustart bis wieder angemeldet“ – in den Smoke `update`.
   2. **ADR 0036 Anmeldefenster und Sperre** (ADR 0027 §6 verlangt es; Vorbild macOS loginwindow,
      ChromeOS): der Compositor läuft ab dem Start, zeigt die Anmeldung im Modus des Desktops (die
      eine Umstellung fällt in den Start), die Sitzung beginnt ohne VT-Wechsel und ohne neuen Modus;
      die Sperre ist derselbe Bildschirm (`ext-session-lock-v1`, sicher auch bei abgestürzter
      Shell). Zu klären: wer den Compositor vor der Anmeldung führt (eigener Systembenutzer wie GDM
      oder Übergabe), mehrere Konten, Recovery-Key/TPM-Tor, Rechte-Tabelle. Löst „abgestürzter
      Compositor führt in die Konsole“. Gegenprüfung durch einen Agenten vor dem Bau.
   3. **ADR 0020 erweitern – Updates übers Internet** (Besitzer 15.12.):
      - **Quelle GitHub Releases** des Repos; kein eigener Server. Bauen, Signieren und Hochladen
        „total professionell und komplett, mit allen modernen Techniken, damit es simpel ist“;
        Signieren und Veröffentlichen bleibt beim Besitzer (`bz release` mit 1Password, Claude nie).
        Abwägen: reproduzierbarer Bau aus der CI, Herkunftsnachweis (GitHub Attestations/SLSA),
        SBOM (gibt es), Ablaufdatum in der signierten Liste gegen eingefrorene Updates (TUF), Deltas
        statt ~245 MB je Version (`/usr` erofs zstd 214 MB, UKI 29 MB; ChromeOS/Android A/B),
        Fortsetzen abgebrochener Downloads, im Hintergrund mit niedriger Priorität.
      - **Ablauf bleibt A/B:** im Betrieb schreiben, aktiv beim nächsten Start von Beize, egal wann
        (auch nach Stunden oder über Windows hinweg), nie erzwungen; ein Neustart reicht.
      - **BootNext nur auf Wunsch** (Besitzer 15.12.): wartet ein Update, heißt der Menüeintrag
        „Aktualisieren und neu starten“ (später auch der Knopf der Mitteilung); nur er setzt EFI
        `BootNext` auf Beize, damit der Rechner ohne F8 zurückkommt. Normales Neustarten und
        Herunterfahren setzen es nicht. Nur `beize-updated` darf es setzen (Rechte-Tabelle).
      - Tägliche Prüfung, „Zurück zur vorigen Version“ durch den Nutzer, Bedienung erst im Terminal
        (`beize-update`), die Frage als Mitteilung mit C1.
      - **Neustarten und Ausschalten sauber auf jedem Board** (Besitzer 15.12.: „Hänger dort regen
        mich am meisten auf“): der Hänger von 0.5.143 (oben, b.) belegt am Code oder im Test (viele
        Neustarts hintereinander, letzte Kernel-Meldungen sichtbar), dann an der Wurzel beheben;
        der Watchdog als Netz, wie kurz am Vorbild.
      - **Stromausfall überall** (Besitzer 15.12.): `/usr`-Slot und UKI sind belegt (Smoke
        „Interrupted update“); ungeprüft ist die ESP (FAT, ohne Journal) beim Ersetzen von
        systemd-boot (`bootctl update`) und `loader.conf` – eigenes Smoke-Szenario mit Stromausfall
        dort; dasselbe Muster (erst daneben schreiben, dann in einem Schritt umschalten) für Apps (C3).
   Danach **eine unabhängige Prüfung**: `beize-reviewer` den Code, ein zweiter Agent die Oberfläche
   in der VM wie ein Benutzer; jeden Fund nachprüfen, beheben, wiederholen, bis keiner offen ist.
   **Nach den Updates** (Besitzer 15.12.): (1) **Tests wieder schnell** – `bz gate` (~365 s) und
   Smoke messen, wo sie warten, und kürzen, ohne eine Prüfung zu verlieren; (2) **schlankes OS** –
   Größe des Images und von `/usr` je Paket messen (`sizes.toml` ist nur eine Ratsche), was nur
   Entwickler brauchen, raus; ein Update soll klein und schnell sein (zusammen mit den Deltas).
3. **Apps installieren** (C3) – vor dem Bau Optionen mit Abwägung vorlegen, dann ADR. Der
   Besitzer will kein Store-UI, sondern ein verlässliches System: saubere Deinstallation,
   überwachte Updates, erkannte Lücken, schnell; Beize sieht jede App genau. **Nur offizielle
   Quellen der Hersteller** (kein Flathub mit Fremd-Paketen), die Pakete nutzen, die es gibt.
   Seine Apps: Thunderbird, Brave Origin, JetBrains Toolbox, Prism Launcher, Bruno, 1Password,
   Docker (Docker ist ein Systemdienst). Ansatz zum Prüfen: App-Rezepte wie `recipes/*.toml`
   (gepinnt, signiert, release-monitoring), Sandbox und Identität je App-Unit
   (`wp_security_context_v1` vor der cgroup-Erkennung, Modul „Client-Identität“),
   xdg-desktop-portal mit Beize-Backend, SBOM/CVE wie `bz cve`.
4. **Mitteilungen** (C1): Server `org.freedesktop.Notifications` in der Shell (wie GNOME Shell,
   plasmashell), auf Beize-Glas; der allgemeine Weg „eine Fläche geht mit ihrem Bild“ (A2) kommt
   damit. Gestaltung im Facelift.
5. **AirDrop und AirPlay nativ** (Besitzer 2.12.): im iPhone steht „Beize“, ohne App, ohne
   Fremdprogramm, eigene Dienste; Hardware bis ~20 € darf gekauft werden. Nach C3/C4, vor dem Facelift; eigenes ADR
   mit Belegen vorab. **Reihenfolge: AirDrop zuerst, dann AirPlay senden, AirPlay empfangen
   zuletzt. Null Last ohne Nutzung** (kein Prozess, kein Funk offen, nur ein Ereignis weckt).
   Nichts als „geht nicht“ abhaken: selbst belegen (Quelltext, eigene Mitschnitte mit iPhone).
   Vorbild: Pixel 10/9 spricht AirDrop selbst (Google, Rust).
   - **AirDrop:** BLE (BlueZ), AWDL, mDNS `_airdrop._tcp` auf `awdl0`, HTTPS (`/Discover`,
     `/Ask`, `/Upload`, rustls), Annahme als Dialog der Shell. Zu belegen: (1) was das iPhone in
     „Jeder für 10 Minuten“ prüft („Nur Kontakte“ braucht Apples Belege – anderen Weg suchen);
     (2) welcher Funk: AWDL auf dem AX211 neben der Verbindung oder zweiter USB-Stick (mt76,
     erst kaufen, wenn belegt), und ob iOS 26 AirDrop über Wi-Fi Aware (NAN, iwlwifi ab 7.0)
     führt; (3) null Last: BLE-Filter im Controller (`AdvertisementMonitor1`, MSFT-Offload)
     weckt `beize-airdrop` per Bus-Aktivierung, `awdl0` nur während einer Übertragung.
   - **AirPlay senden:** mDNS-Suche nur bei offenem Ausgabe-Menü, Ziel als PipeWire-Ausgabe.
   - **AirPlay empfangen:** `beize-airplay` per Socket-Aktivierung, `_airplay._tcp`/`_raop._tcp`,
     HomeKit-Pairing, PTP, ALAC/AAC nach PipeWire; Spiegeln braucht FairPlay „fp-setup“
     (rechtlich prüfen, Entscheidung des Besitzers).

**Nebenher, in Wartezeiten:** systemd-Entwürfe kompilieren; Journal-Leser auf dem Host (folgt einmal statt ~260 Abfragen, je 200 ms das ganze
Journal); `cargo --timings` messen, dann gemeinsames Target je gleiche Features, lld.

## Offen aus erledigten Stufen

- **Ton:** gehaltene Lautstärketasten wiederholen nicht (mit der Rückmeldung im Facelift);
  Systemklänge, wenn das Facelift Klänge wählt. pipewire-alsa prüft der Smoke nicht (keine
  ALSA-App im Image). Exposition wie die Units kommen (rtkit 7,0, pipewire 7,4, pipewire-pulse
  6,7, wireplumber 7,4); eigene Härtung per Drop-in wäre ein eigener Schritt.
- **libsndfile 1.2.2** (letztes signiertes Release): zwei NVD-Lücken in gebautem Code (IRCAM,
  IMA-ADPCM), erreichbar erst, wenn ein Programm im Image Dateien darüber öffnet – dann neu prüfen.
- **Bluetooth:** „Gerät vergessen“ mit den Einstellungen; eingehendes Koppeln prüft der Smoke
  nicht; kein UPower (kein Akkustand fürs Headset; mit Laptops neu prüfen). Supervision Timeout: Beize setzt
  5 s (wie Android und das iPhone, gemessen 0.5.140), Kernel-Patch 0005 bringt ihn zum Controller;
  der Smoke prüft es mit btvirt (BlueZ-Patch 0003), Gegenprobe ohne 0005 rot. Upstream: siehe
  `docs/upstream.md`; vor dem Senden BlueZ' `mgmt-tester` mit dem Patch laufen lassen und einen
  Testfall dafür schreiben. Dass die Shell neue Bluetooth-Ausgaben zur Vorgabe
  macht, prüft nur ein Unit-Test (btvirt hat kein A2DP). systemd-growfs: `crypt_resize` EPERM im
  Journal von 0.5.137 (harmlos? ungeprüft).
- **WLAN:** der Smoke prüft nur den Admin (Standardnutzer kommt mit dem Konto-Smoke); Einfügen
  und Caps Lock im Dialog (Baustein aus `auth.rs`); Schloss-Symbol, Vergessen und Passwort
  ansehen in den Einstellungen; Enterprise/WEP „Not Supported“. Aus und Neustart binnen 5 s geht
  verloren (systemd-rfkill speichert nach 5 s Ruhe, wie GNOME).
- **Helligkeit:** auf Hardware ungeprüft (QEMU-Bildschirme können kein DDC/CI, der Smoke nimmt einen
  Test-Monitor anstelle des Dienstes); eingebaute Bildschirme und Helligkeitstasten kommen mit den
  Laptop-Treibern; NVIDIA über HDMI geht nicht (nouveau mit GSP, ADR 0035 §5).
- **Medien:** kein Cover (braucht einen abgeschotteten Bild-Dienst, ADR 0035 §5); ein Druck auf
  die Kachel neben den Knöpfen holt die App noch nicht nach vorn (macOS); mit den ersten Apps (C3)
  echte Spieler prüfen.
- **Treiber:** die Gegenprobe für die Firmware-Regel `runtime` ist nur ein Unit-Test.
- **Skalierung:** kein Gate-Szenario bei Faktor ≠ 1 (1,5 nur in der Galerie); erst, wenn das
  Facelift Skalierungsfehler zeigt (~2 min je Gate). Benannte Größen in den Einstellungen.
- **Einrasten:** Apps mit eigenem Schatten (GTK, Chromium) auf Hardware ansehen, sobald es sie gibt.
- **GPU:** 9 späte Bilder je Sitzung „GPU“ (Zeit von `queue_submit` bis zum Beginn auf der leeren
  GPU, NVK/nouveau); Werkzeug wäre die Zeit bis zum ersten Zeitstempel je Bild in Mesa.

## Fürs Facelift (Phase D)

- Gutachten-Werte: Dialog-Ränder 20 statt 12, Knopf 35 statt 32, Text bei 28 (dann konzentrisch);
  Menüzeilen 30 statt 28; Alt+Tab-Auswahl und Pillen der Leiste „Fläche gewählt“ (ADR 0033 §6).
- Platzhalter im dunklen Feld: Tinte 2 hält im schwersten Fall nur 2 : 1 (`tokens.rs`, Test).
- Ampelfarben der Titelleiste stehen in `titlebar.rs`, nicht in `tokens`.
- Kontrollzentrum-Module: das Raster blendet beim Öffnen bis zur Hälfte des Wachsens aus, beim
  Zurückgehen in der zweiten Hälfte des Schrumpfens ein, samt Glas (`beize_glass_v1.set_opacity`,
  je Fläche eine Multiplikation im Shader); der Inhalt der Kachel kommt an ihrem Ort, Schließen
  0,15 s statt 0,2 s. Auf Hardware ungesehen: beim nächsten Messbau ansehen, GPU-Zeit im
  Pacing-Log mit 0.5.139 vergleichen (dort Median 0,15 ms, Blur 0,35 ms).
- Bluetooth, neu koppeln nach verlorenem Schlüssel: die Zeile steht mit „Pairing…“; ein Hinweis,
  das Gerät sichtbar zu machen (Etui-Knopf), wäre besser (Gutachten 12.12.).
- Galerie-Zustand des WLAN-Moduls mit Netzen (heute nur ohne WLAN-Gerät, mit Ethernet; Netze
  zeigt der Smoke `radio`, aber ohne Bild).
- Galerie wackelt (schon vor 0.5.139, auf 8209e7a nachgestellt): nach einigen Modulen geht ein
  Klick ins Kontrollzentrum daneben, ein Testfenster taucht kurz im Dock auf und wieder ab, das
  Kontrollzentrum schließt; mal beim Netzwerk-Modul, mal beim Ton-Modul im dunklen Durchgang.
- Feinschliff für den neuen Chat (Besitzer 12.12.):
  - Hover als ein System (Besitzer 12.12.): der Knopf des Reglers erst beim Überfahren, schnell
    eingeblendet, beim Ziehen mit Rasterung; Dock-Vergrößerung beim Überfahren; alle Elemente
    gleich. Gegen den Entscheid „Knopf auch in Ruhe“ (ADR 0035, 12.12.) abwägen: ohne Maus (Tastatur,
    Touch) braucht der Wert einen sichtbaren Griff; Vorbild prüfen (macOS 26 zeigt ihn in Ruhe).
  - Regler mit leichter Rasterung (Detents) statt Gummi: wenige Rastpunkte (0, 50, 100, beim
    Monitor seine Strom-Grenze), schwach, nur langsam spürbar, Knopf pulsiert kaum merklich;
    Tastatur und Mausrad in Schritten, „Bewegung reduzieren“ ohne Puls; jeder Wert erreichbar.
  - Helligkeit: nach dem Loslassen einmal vom Monitor zurücklesen (~1 s) und den Regler sanft
    dorthin gleiten lassen; der Monitor des Besitzers fragt über 65 % nach und bleibt beim alten
    Wert, der Regler zeigte 100 % bis zum Wiederöffnen. Kein ständiges Abfragen (DDC langsam).
  - Neu koppeln: Zeile bleibt stehen mit Ladekreis wie Apples (nicht nur drehend) und kurzem
    Text, Wortlaut nach `D:\beize-ref\` und HIG.
  - Alle Texte des Kontrollzentrums prüfen und überarbeiten; mehr Tiefe und Materialität in allen
    Elementen, ohne Gummi.
- Vom Besitzer nach Messbau 0.5.139 (erledigt seither: Zahl beim Drücken, Gleiten bei Änderung von
  selbst; jedes Gerät behält seine Lautstärke schon):
  - Das Kontrollzentrum erscheint, während Elemente noch nachladen: 0.5.140 beantwortet, es waren
    die Regler beim ersten Öffnen (glitten von 0, behoben, siehe Stand). Ob das Kontrollzentrum
    selbst beim ersten Öffnen „schnell reinfliegt“ (Besitzer, „ähnlich wie das Popup“), ist nicht
    belegt: beim nächsten Messbau ansehen, sonst mit langsamen Animationen filmen.
  - Idee (Besitzer 12.12., für später): ein Status oben in der Mitte, wie die Dynamic Island,
    für Laufendes: Timer, AirDrop, Aufnahme, beim Verbinden der AirPods ihr Name mit Akku. Am
    Monitor ohne Aussparung reine Oberfläche, muss sich durch Inhalt lohnen; mit den
    Mitteilungen (C1) und eigenem ADR planen. Lautstärke bleibt oben rechts. Den Akku der AirPods
    bekommt Beize heute nicht (0.5.140: kein `Battery1`, nur A2DP); einen Gesamtwert gäbe es über
    HFP (PipeWire), links/rechts/Case nur aus Apples BLE-Werbung.
  - Eigenes Symbol für In-Ears (Besitzer 12.12., „morgen vielleicht“): zwei Ohrhörer nebeneinander,
    voneinander weggedreht, inspiriert von AirPods, nicht Apples Zeichen.
  - Lautstärke-Anzeige gebaut (`shell/hud.rs`, `control_center::Hud`, Galerie
    `control-center-level-*`): die Ton-Kachel allein oben rechts, wo das Kontrollzentrum öffnet,
    Zahl über dem Knopf, gleitet, bleibt 1,5 s, Klicks gehen durch. Auf Hardware abgenommen
    (0.5.140); ob macOS 26 genau so aussieht, ist nicht an einem Bild belegt (in `D:\beize-ref\`
    keins). Die Helligkeit nutzt dasselbe, sobald Tasten sie ändern (Laptops). Der Besitzer fand
    den Wechsel des Symbols im Knopf zum Kopfhörer „hektisch“: im Facelift überblenden.
  - Beim Trennen der AirPods springt die Vorgabe kurz über den HyperX (47 %) zum EDIFIER (WirePlumber
    wählt neu); mit dem Gleiten sieht man es kaum, prüfen, ob die Shell Zwischenstände zeigen muss.
- Zur Entscheidung des Besitzers: Tinte der transparenten Menüleiste (weiß auf hellem Grund
  2,3 : 1, bewusst wie macOS, ADR 0028 §3).
- **Liquid Glass im Dock** (Besitzer 10.12.): echt, mit Brechung, Spiegelung und Einfärbung, kein
  bloßer Blur, ohne viel Last (messen). Das frühere (156f655, entfernt in dda690c) wirkte nicht
  aus einem Guss. Wird es nicht richtig gut, bleibt das Glas von heute. Menüs bleiben, wie sie sind.
- Medien-Kachel: Play größer als Zurück und Weiter (heute alle 20 px), wie macOS.
- Die Bilder in `D:\beize-ref\` sind Anregung, keine Vorlage.

## Offen, mit Ort

- **Shell, PipeWire-Client:** der eigene Client von `sound/routes.rs` schickt keine Eigenschaften;
  `wpctl status` zeigt ihn als „Beize Shell [(null), (null)@(null), pid:(null)]“ (0.5.142).

- **PipeWire:** eine Lautstärke-Änderung an Bluetooth-Kopfhörern (AVRCP) kommt 200 ms später an
  (`TRANSPORT_VOLUME_TIMEOUT_MSEC`, `spa/plugins/bluez5/bluez5-dbus.c` ~3930, nur A2DP-Sink und
  BAP als Initiator; der Zeitgeber startet bei jeder Meldung neu). Seit „bluez5: add hardware
  volume support“ (80f6ddf52, 2021), ohne Begründung in Nachricht oder Code; vermutlich fasst er
  schnelle Folgen zusammen. Vor einer Frage an PipeWire belegen, was ohne ihn passiert (Echo der
  eigenen SetAbsoluteVolume?).

- **PipeWire, Bluetooth, zweimal (13.12., Smoke `sound`, auch auf dem Stand vor Regel 3):** 2,3 s nachdem der Smoke Bluetooth aus- und
  wieder einschaltete, warnte WirePlumber `spa.bluez5: device …: unexpected call, connected_profiles:00000004
  connected:0` (`bluez5-dbus.c` `device_connected` aus `spa_bt_device_add_profile` mit `BT_DEVICE_INIT`: ein
  Gerät hatte schon ein Profil verbunden, war aber noch nicht `added`; `-EINVAL`, das Gerät wird nicht
  angelegt). Zweimal in fünf Läufen an diesem Tag, in den 95 Start-Logs davor nie; Beizes Code ist
  nicht auf dem Weg. Welches Gerät und welche Reihenfolge, ist nicht belegt: gleich nach dem roten Lauf
  das Journal mit `bz debug --machine smoke-sound` und `journalctl -b <Boot-ID>` lesen (jeder
  `bz debug` ist ein neuer Start; der nächste Smoke installiert neu). Dann WirePlumber mit
  `spa.bluez5:4` im Smoke, dann upstream.

- **logind:** `session_stop()` wählt das Display neu und speichert nur die gehende Sitzung, nicht
  die neue (`logind-session.c` ~1033, systemd main); prüfen, ob es nach einem logind-Neustart
  falsch wird, dann upstream.
- **Dienste:** A7 TPM aus + SMBIOS-Kommandozeile → Recovery-Abfrage in verändertem Start
  (`beize-tpm/src/main.rs:83`); Keyring-Fehler zählt als „TPM entsperrt“ (`main.rs:149`);
  Recovery-Keys in beize-tpm als `String`; ein abgestürzter Compositor führt zurück in die
  angemeldete Konsole (vor dem Sperrbildschirm lösen).
- **Compositor:** Glas der Vorschau meldet sich als undurchsichtig, `take_shown` löst FIFO der
  Fenster dahinter (`backdrop.rs` `opaque_regions`). Popups eines Fensters liegen während des
  Trichters ungebogen am Ziel (`scene.rs` ~115).
- **Terminal:** Schrift-Verzeichnis je Zelle neu gelesen (`beize-draw/src/text.rs:183`).
- **NVK:** Tabelle im Shader las Unsinn (Index belegt im Bereich) – Treiberfehler erschlossen,
  Reproduzierer auf Hardware fehlt; Kommentare in `quad.frag`, `backdrop.frag`, `quad.vert`.
- **Tests:** der Dialog-Test wartet 26 s (prüft polkits Timeout echt).
- **CI, Zeitbudget Start (17.12.):** Phase „system“ im zweiten Start zweigeteilt: 2,80/2,84 s
  oder 3,71/3,82/4,07 s (Lauf 50112477581 rot, 0,07 s über `BOOT_BUDGET` in
  `tools/bz/src/vm/checks.rs`). In den langsamen Läufen ist jede Unit langsamer, also der Runner.
  Seit 19.12. steht die CPU im Log („CPU:“): nach etwa zehn Läufen nach Modell ordnen, dann das
  Budget je Modell oder begründen, warum der Start seit Oktober ~0,3 s mehr braucht.
- **WirePlumber** meldet `g_closure_unref: ref_count > 0` und „Stale file handle“ an
  `api.bluez5.device`, wenn bluetoothd mit einem Gerät endet (19.12., zweimal): sein eigener Fehler;
  der Smoke nimmt ihn nur im Zeitfenster von `lost_key` aus. Reproduzierer fehlt, dann upstream.
- **bluetoothd stand einmal still (19.12.):** Über zwei Minuten keine Antwort auf D-Bus, als die Shell
  direkt nach `Disconnect` wieder verband (das tut sie nicht mehr). In 312 schnellen Wechseln aus
  Trennen und Verbinden nicht wieder aufgetreten; kommt es wieder, steht sein Kernel-Stack in der
  Diagnose des Smoke (`radio::DIAGNOSIS`). Dann auch `WatchdogSec` für bluetooth.service erwägen.
- **Beim nächsten Messbau:** AirPods mit verlorenem Schlüssel neu koppeln (Kernel-Patch 0006, Shell).
- **VM / Smoke, je einmal:** 17.11. erster Start wartete auf
  `/dev/gpt-auto-root-luks`; 18.11. Terminal zeigte
  nur „/r“ (der Smoke zählt jetzt die IRQ-1-Bytes). Verlorene Tasten unter Last (17.12.) sollten
  seit 19.12. weg sein (2b); der Smoke nennt sie jetzt beim Namen (`SYN_DROPPED`). Bei Rot zuerst `build/work/logs/boot` sichern.
- **Anmeldedialog:** Auswahl zwischen mehreren Admins per Menü fehlt (ADR 0031); der Cursor im
  Feld blinkt nicht. Im Smoke nicht abgedeckt: `CancelAuthentication` und die Warteschlange; das
  Klicken ins Terminal wartet fest 300 ms statt auf den Fokus.
- **Issues:** `gh issue list` (M3-Plan: #14, #17, #34, #35). xkeyboard-config bleibt 2.48 (#20).

## Beim Besitzer

- **Upstream senden:** Liste mit Stand je Patch und Bericht in `docs/upstream.md`.
- **Windows:** `nvlddmkm` 153 nach Messbauten zählen (`docs/hardware.md`); 0 seit 30.10. 22:23.
- Bilder, die ihm gefallen, in `D:\beize-ref\` sammeln; den Zeitpunkt für Apps installieren wählen.
- **Entscheidungen, die nur hier stehen:** Menüleiste über Vollbild darf dunkel satter/hell
  blasser wirken; fremde App-Symbole behalten ihre Form; Apples Icons und „macOS-Look“-Sets tabu
  (VISION); Kontrollzentrum-Pille grau 34 %, Menüleiste weiß 12 %, Menü-Glas 80 %;
  Animationswerte von 0.5.131, Alt+Tab-Ring 0,1 s, Schließen 0,2 s.
