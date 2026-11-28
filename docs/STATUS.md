# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs/results-*`. Hier wird ersetzt, nicht angehängt.

## Stand (28.11.2026)

- **M3 Compositor:** Desktop mit Shell (ADR 0028 (a)–(f)) läuft auf dem PC des Besitzers
  (RTX 3070 Ti, NVK, 2560×1440 @ 240 Hz). `main` ist 0.6, der letzte Messbau 0.5.133
  (`~/hw-logs/results-20261128-193402`, mit binärem Journal), ausgewertet 28.11.
- **Animationen (ADR 0032) fertig, auf Hardware abgenommen** (0.5.131: „viel besser“, 0.5.132:
  „sah schon gut aus“). Schließen animiert seit 0.5.132 auf Hardware (Beize-UI-Apps rissen beim
  Beenden die Verbindung ab, a716d2d). Alt+Tab-Ring 0,1 s (Besitzer, 28.11.).
- **Anmeldedialog (ADR 0031), Fokus (ADR 0030):** auf Hardware gut. run0 ohne 25-s-Grenze über
  den eigenen systemd-Patch 0002.
- **Updates 27.11.:** Linux 7.3.6 (Start ab Loader 8,5 s statt 13,6 s, #11 erledigt), Mesa
  26.3.1, LLVM 23.1.6, Vulkan 1.4.369, linux-firmware 20261124, neun Basis-Pakete, Rust-Locks.
  xkeyboard-config bleibt 2.48 (#20). Dependabot #45 (parley 0.13, skrifa 0.49, resvg 0.50,
  xkbcommon 0.9) rot: parleys API (`Layout::align`) – gehört zur Schrift im UI-Overhaul.
- **Späte Bilder, 0.5.133 ausgewertet (28.11.):** je Animation gegen 0.5.132 „dialog closes“
  57 → 1, „comes back“ 44 → 2, „dialog appears“ 38 → 4, „menu closes“ 52 → 20, „moves“ 18 → 15.
  Die Phase `begin` (dort lag 0.5.132 die Freigabe) ist leer. Was blieb, hat drei Ursachen, alle
  im Code belegt:
  1. **Hell/Dunkel umschalten** (alle späten Bilder mit Szene ~21 ms im Kontrollzentrum):
     `Backdrop::new` las den Hintergrund-Streifen über `read_image` zurück, das einreichte und
     sofort wartete. Behoben (ed3c3ac): Kopie wie Smithays GLES zweistufig, abgeholt im ersten
     Bild danach (`Backdrop::measure`); Smoke wartet auf die gemessene dunkle Tönung.
  2. **Lange Freigaben** (326 ≥ 1 ms, bis 18,65 ms): NVK gibt jedem gekachelten Bild auf
     Turing+ einen eigenen Adressbereich (PTE-Art `GENERIC_MEMORY` 0x06,
     `nvk_image_plane_bind`), auch im Sub-Allokator; `nvkmd_nouveau_va_free` löst ihn mit
     synchronem `VM_BIND`, der Kernel wartet auf den Bind-Job (`nouveau_sched.c`
     `dma_fence_wait`). Beim Ziehen/Größe-Ändern stand die Bildschleife so bis 18 ms (zählt nicht
     als „late“, zeigt sich als „change to screen“ bis 17 ms). Anlegen kostet dagegen kaum
     (Szene ≤ 0,4 ms beim Öffnen). Behoben mit eigenem Mesa-Patch (37bb708,
     `recipes/patches/mesa/0001`, asynchrones Lösen; der Besitzer sendet ihn, `docs/upstream.md`).
     Darum **kein Pool** (A1): ohne die synchronen Lösungen bringt er nichts mehr.
  3. **„late (GPU)“ beim Schließen von Menüs und Ziehen:** eingereicht 2–4 ms vor dem vblank,
     die GPU braucht in diesen Bildern 2–3,8 ms statt median 0,4 (Blur bis 2 ms statt 0,25).
     Erschlossen, nicht belegt: der GPU-Takt nach Leerlauf (§9 CLAUDE.md) oder die Shell, die
     zugleich zeichnet (NVK ohne GPU-Priorität). Klärt 0.5.134 mit den GPU-Zeiten der Shell.
- **Upstream:** `docs/upstream.md` (27.11. geprüft): nouveau GSP-IRQDEST in Mainline (7.4, Cc
  stable); systemd #44842 „needs-rework“, v2 und die run0-Fassung für main liegen in `~/upstream`.
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren.
- **CI:** schneller Lauf je Push, nachts voll; zuletzt alles grün. Push braucht entsperrtes 1Password.

## Als Nächstes: der Gesamtplan (28.11.)

**Nächster Schritt: Messbau 0.5.134** (`ci/measure.sh start 0.5.134`): misst (a) Freigaben mit
dem Mesa-Patch (`freed … in X ms` soll unter 1 ms fallen; kein `vm_bind failed`, kein Fehler im
Kernel-Log), (b) Hell/Dunkel im Kontrollzentrum ohne spätes Bild, (c) für Ursache 3 die GPU-Zeit
der Shell neben der des Compositors in denselben Bildern. Der Besitzer sieht dabei das neue
Einrasten (Hinweis in der Release-Nachricht). Danach B3.2.

**Einrasten neu (3c61fa9, auf Hardware noch nicht gesehen):** Der Besitzer sah auf 0.5.133 die
Titelleiste beim Einrasten wachsen und überblenden: das alte und das neue Bild wurden auf den
animierten Rahmen gestreckt. Jetzt federt nur der Rahmen und wirft seinen eigenen Schatten; das
Fenster steht ab dem Commit in neuer Größe, auf den Rahmen zugeschnitten (rund), und wo der Rahmen
noch größer ist, laufen Leiste und Hintergrund bis zu seinem Rand weiter (`reshape::extended`) –
wie macOS, das Leiste und Inhalt beim Rahmen-Animieren nie skaliert. Kein Überblenden mehr, kein
altes Bild. Belegt auf 30-fach verlangsamten Bildern in der VM.

**Vom Besitzer auf Hardware (28.11.):** das neue Glas (Kontrollzentrum, Dock-Glas, Haarlinie,
dunkle Menüs, Dock-Menü an der Kante) gefällt – B3.2 baut darauf auf.

B3.1 ist auf Hardware abgenommen (s. o.). Offen aus dem Gutachten für B3.2: Dialog-Werte (Ränder 20 statt 12,
Knopf 35 statt 32, Text bei 28), Menüzeilen 30 statt 28, Alt+Tab-Auswahl „Fläche gewählt“; die
Tinte der transparenten Menüleiste (weiß auf hellem Hintergrund 2,3 : 1, Regel aus ADR 0028 §3,
bewusst wie macOS) zur Entscheidung des Besitzers.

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
  - Positive Marken statt ~45 fester Pausen, allein 29 in `menus.rs`: „Menü offen“, „Taste an
    App“.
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
- **B2 Mock-ups (Besitzer, 28.11.): zwei Wertesätze, nach B3.1.** Die Mechanik (Tokens, Glas in
  drei Dichten) wird einmal gebaut, dann zwei Token-Sätze, je Satz die Galerie am üblichen Ort:
  `build/gallery/ohne-ref/` und `build/gallery/mit-ref/` (die Galerie bekommt dafür einen
  Unterordner je Satz). Der Besitzer wählt (oder „Mischung“), der gewählte Satz geht auf Hardware.
  - **ohne-ref:** nur ADR 0033.
  - **mit-ref:** angeregt von den 16 Bildern in `D:\beize-ref\` – **keine Designvorlage**
    (Besitzer, 28.11.): Sie zeigen UIs, die ihm gefallen, mal wegen des Layouts, mal wegen des
    Designs, mal einfach wegen der Stimmigkeit; nicht alles davon passt zu einem PC-Betriebssystem
    oder ist seine Vorstellung davon. Aufnehmen, was zu einem Desktop für Maus und Tastatur passt,
    nichts übernehmen, weil es dort so aussieht. Am 28.11. gesehen (visionOS, smart, Li Auto,
    Zeekr, Volvo, Rivian, tvOS-Kontrollzentrum, Sperrbildschirme, PS5), gemeinsam und
    desktop-tauglich: mattes, warm-neutrales Glas, durch das die Farbe des Hintergrunds weich
    scheint, ohne Lichtkanten; große Radien und viel Luft; Auswahl als Fläche statt Akzentblau;
    Farbe sparsam; ein Kontrollzentrum als eine Fläche mit Kacheln. Ein möglicher Satz: wärmere
    Tönung (etwa #F2F1EF / #2E2D2B), dicht ~70 % (Kontrast-Test entscheidet), Radien eine Stufe
    größer (32/20/12), großzügigere Abstände, Menü-Hervorhebung als „Fläche gewählt“. Die Bilder
    selbst ansehen und eigen urteilen.
- **B3 Umbau in Stufen**, jede vom Gutachter geprüft. Die Hardware-Abnahme läuft gebündelt mit
  der Messung der späten Bilder.
  1. **Material: gebaut 28.11.**, auf Hardware noch nicht gesehen. `beize-draw::tokens` mit
     Kontrast-Test (Compile-Zeit-Prüfung für Raster und Radien); `beize_glass_v1` mit Dichten
     und Schattenhöhen (`floating`, `resting`); flüssiges Glas, Grundglas, Rauch und Gauß-Pässe
     entfernt; Kontrollzentrum und Dock im abgenommenen Layout auf Beize-Glas, Haarlinie,
     Menüleiste über Vollbild dicht. Smoke `control_center_glass`.
  2. Menüs, Dialog, Feld, Alt+Tab und Pillen auf Tokens (Radien aus `tokens`, bei mit-ref die
     Menü-Hervorhebung als „Fläche gewählt“):
     - konzentrisch;
     - Fehlerrot mit 4,5:1;
     - Alt+Tab-Auswahl leiser als Vollblau.
  3. Fenster (Radius = Element aus `tokens`, heute fest 16 in `corners.rs`), Titelleiste und
     Menüleiste; dabei die Menüleiste über Vollbild: helle Schrift auf dunklem dünnem Glas über
     einem weißen Vollbild hält nur ~1,3 : 1 (vor ADR 0033 ebenso).
  4. Schrift: parley 0.13 (Dependabot #45) zusammen mit der Schriftskala.
- **B4 Abläufe:**
  - „Ausblenden“ als eigener Zustand (heute minimiert es; „Alle einblenden“ holt auch absichtlich
    Minimiertes);
  - Dock-Klick holt das zuletzt benutzte Fenster, auch minimiert (GNOME-Regel);
  - keine Raute, stattdessen „Minimiert“ in der Kürzelspalte;
  - Terminal-Titel mit Ordner;
  - polkit-Text in menschlicher Sprache statt `run-p….service` (VISION 4).

### Phase C: Systeme, je mit eigenem ADR, auf A und B

0. **Skalierung je Bildschirm** (Besitzer 28.11.: in HD groß, auf 1440p wie heute, auf 4K
   kleiner): heute ist `measures::SCALE` 1,25 fest einkompiliert und gilt für jeden Bildschirm.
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
