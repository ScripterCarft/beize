# Stand und offene Punkte

Was gerade gilt. Verlauf steht in den Commits (`git log`), Entscheidungen in den ADRs,
Messwerte der Hardware-Tests in `~/hw-logs/results-*`. Hier wird ersetzt, nicht angehängt.

## Stand (29.11.2026)

- **M3 Compositor:** Desktop mit Shell (ADR 0028 (a)–(f)) läuft auf dem PC des Besitzers
  (RTX 3070 Ti, NVK, 2560×1440 @ 240 Hz). `main` ist 0.6. **Messbau 0.5.135**
  (Branch/Tag `measure/desktop-0.5.135`) ist am 29.11. getestet und ausgewertet (unten): der
  **letzte Messbau vor Phase D** (Besitzer, 29.11.).
- **Animationen (ADR 0032) fertig, auf Hardware abgenommen** (0.5.131: „viel besser“, 0.5.132:
  „sah schon gut aus“). Schließen animiert seit 0.5.132 auf Hardware (Beize-UI-Apps rissen beim
  Beenden die Verbindung ab, a716d2d). Alt+Tab-Ring 0,1 s (Besitzer, 28.11.).
- **Anmeldedialog (ADR 0031), Fokus (ADR 0030):** auf Hardware gut. run0 ohne 25-s-Grenze über
  den eigenen systemd-Patch 0002.
- **Updates 27.11.:** Linux 7.3.6 (Start ab Loader 8,5 s statt 13,6 s, #11 erledigt), Mesa
  26.3.1, LLVM 23.1.6, Vulkan 1.4.369, linux-firmware 20261124, neun Basis-Pakete, Rust-Locks.
  xkeyboard-config bleibt 2.48 (#20). Dependabot #45 (parley 0.13, skrifa 0.49, resvg 0.50,
  xkbcommon 0.9) rot: parleys API (`Layout::align`) – gehört zur Schrift im UI-Overhaul.
- **0.5.135 ausgewertet (29.11.,** `~/hw-logs/results-20261129-121345`**):**
  1. **Hell/Dunkel: gelöst.** 6 Wechsel, 0 Tintensprünge (genau ein Ton an die Shell je
     Wechsel), 2 späte Bilder in 50 ms nach allen 6 zusammen (0.5.134: 16 bei 8, zwei je
     Wechsel).
  2. **„late (GPU)“: Shell und Terminal widerlegt.** Sie brauchen auf der GPU im Mittel 0,12 ms
     je Bild (Shell 731 Bilder, längstes 0,17 ms; Terminal 1172, längstes 0,80 ms). Von 31
     Compositor-Bildern, die > 1 ms warteten, bevor die GPU begann, war bei **30 kein Client**
     auf der GPU (bei einem das Terminal). Mittel gewartet 2,23 ms (max 4,55) vor 1,10 ms
     Arbeit: die Zeit von `queue_submit` bis zum Beginn auf der GPU, bei leerer GPU – also
     NVK/nouveau (Einreichen, GSP), nicht die Clients. Nicht weiter untersucht; ein
     Werkzeug dafür wäre die Zeit von Submit bis zum ersten Zeitstempel je Bild in Mesa.
  3. **Menüs:** 43-mal geschlossen, 49 späte Bilder dabei. Der Besitzer sah beim Wechsel mit
     den Pfeiltasten: „sieht aus wie 10 fps, hängt bisschen“. **Behoben (9cf9036):** Jeder
     Wechsel schloss das Popup (eigenes Bild, 0,2 s Ausblenden) und öffnete ein neues; jetzt
     setzt die Shell dasselbe Popup um (`xdg_popup.reposition`), wie macOS sofort. Auf
     Hardware zu bestätigen im Messbau zur Skalierung (Besitzer, 29.11.).
- **Upstream:** `docs/upstream.md` (27.11. geprüft): nouveau GSP-IRQDEST in Mainline (7.4, Cc
  stable); systemd #44842 „needs-rework“, v2 und die run0-Fassung für main liegen in `~/upstream`.
- **1Password läuft auf Beize noch nicht:** kein Weg, Apps zu installieren.
- **CI:** schneller Lauf je Push, nachts voll; zuletzt alles grün. Push braucht entsperrtes 1Password.

## Als Nächstes: der Gesamtplan (28.11., Facelift 29.11.)

**Wo wir stehen (29.11.):** Phase A fertig, **Phase B fertig** (B1, B3.1–B3.4, B4; B2
entfallen). B4 gepusht (9cf9036, abbeae6, 296fc5b, a92cd7a). Das Gutachten zum Ende von B
(`beize-reviewer` über B3.2–B4) ist eingearbeitet: eine ausgeblendete App kommt auch über ihr
minimiertes Fenster zurück, Unmap vergisst „ausgeblendet“, ein umgesetztes Menü zeichnet erst
in neuer Größe, der Dock-Klick wieder wie macOS/GNOME.

**Nächster Schritt:**
1. Phase C ohne eigene Oberfläche: **C0 Skalierung nach ADR 0034** (angenommen 29.11.: gleiche
   physische Größe überall, keine Prozent-Stufen; Schritte 1–5 erledigt, weiter mit 6, dem Messbau), dann Ton, dann Updates. Apps installieren:
   der Besitzer möchte ein eigenes Format, aber jede App wie bei macOS installierbar (z. B.
   JetBrains Toolbox) – vor dem Bau gemeinsam besprechen. Mitteilungen bekommt das Facelift.
   Was der Besitzer will (29.11.): kein Store mit Such-UI nötig, sondern ein verlässliches
   System in Beize – saubere Deinstallation, Updates überwacht, Sicherheitslücken erkannt,
   schnell; Beize hat die Oberhand und sieht jede App genau. Kein Einpflegen jeder App von
   Hand: die Pakete, die es im Netz schon gibt, nutzen. **Nur offizielle Quellen der
   Hersteller** (Besitzer, 29.11.: kein Flathub mit Fremd-Paketen von Nutzern). Seine Apps:
   Thunderbird, Brave Origin, JetBrains Toolbox, Prism Launcher, Bruno, 1Password, Docker.
   Dazu eine sehr gute Oberfläche, die sie perfekt einbindet. Ansatz zum Prüfen: App-Rezepte
   wie `recipes/*.toml` (gepinnte, signierte Quellen der Hersteller, release-monitoring),
   Sandbox und Identität je App über die App-Unit, SBOM/CVE wie `bz cve`; Docker ist ein
   Systemdienst, kein App-Fall. Vor dem ADR Optionen mit Abwägung vorlegen.
2. Ein Messbau vor D: die Skalierung je Bildschirm (C0), die der Besitzer genau prüft, und
   der Menüwechsel (Besitzer, 29.11.).

**C0 Schritt 1 erledigt (5207246, 29.11.):** Der Compositor zeichnet mit dem Faktor des
Ausgangs (`scale.rs`, `State::scale()`, `BEIZE_SCALE` eingerastet wie Mutter, nie unter 1;
`bz debug --scale F`). Belegt: bei Faktor 1 alle 28 Galeriebilder pixelgleich bis auf die
Uhrzeit (Vergleich mit Gegenprobe); 3840×2160 mit 1,5 legt wie 1440p an, Ecken, Glas,
Schatten, Einrasten und Zeiger (36 px aus 48) stimmen (Probe `~/scratch/scale-probe.sh`).
Was die Probe fand: Der Damage-Tracker der Ausgabe rechnete fest mit 1,0 (Flächen in 1×);
das Theme behält nur 24/48 px (jetzt nächstgrößere Größe flächengetreu verkleinert).

**C0 Schritt 2 erledigt (4354fa9, 29.11.):** Apps zeichnen mit dem Faktor. Szenen bleiben
in Punkten; `Scene::quads(…, scale)` rastert: Rechteckkanten auf Pixeln, Kreise, Striche und
Dreiecke exakt, Glyphen in Größe × Faktor, Symbole und Bilder ebenso. Beize UI je Fläche
`wp_fractional_scale_v1` + `wp_viewport`, Swapchain in Pixeln, ein neuer Faktor zeichnet wie
ein Configure. Compositor: Global, jede Fläche hört den Faktor (Anlage, jeder Commit,
Änderung am Ausgang), aufgerundet als `preferred_buffer_scale` für Apps ohne Protokoll;
Titelleisten fremder Apps mit dem Faktor gerastert. Belegt: Faktor 1 pixelgleich bis auf die
Uhr; 4K mit 1,5 Text, Menüs und Terminal scharf in 1440p-Größe.

**C0 Schritt 3 erledigt (dfe9f3e, 29.11.):** Die Shell liegt in Punkten.
- App-Symbole tragen alle Größen ihres Themes (`beize_draw::IconFiles`); die Datei wählt erst
  `Scene::quads` nach Größe × Faktor (Icon Theme Specification). Vorher galt die Datei für
  56 px überall: Alt+Tab und das Abzeichen des Dialogs bekamen sie verkleinert, bei 1,5 das
  Dock hochgezogen.
- Zeigerbilder von Clients sind so groß wie ihre Fläche in Punkten, aus dem Puffer auf den
  Faktor umgerechnet, beim Wechsel des Faktors neu (wie Mutter). Vorher Pixel für Pixel, der
  Hotspot (Punkte) als Pixel genommen.
- `measures::SCALE` heißt `MACOS_TO_BEIZE`; Kommentare sagen Punkte, wo sie Punkte meinen.
- Rundungen in Punkten bleiben (wie GTK 4: ganze logische Einheiten, der Renderer rastet auf
  Pixel); Regel an der Szene und in ADR 0034 §5. Belegt: alle 28 Galeriebilder pixelgleich
  (auch die Uhr); Tests mit Gegenprobe.

**C0 Schritt 4 erledigt (71aaee4, 29.11.):** Ohne `BEIZE_SCALE` kommt der Faktor aus dem
EDID (`scale::default`), wie Mutters `calculate_scale` (Quelltext main 24.11. gelesen):
- ppi über die Diagonale ÷ 109, der nächste von Mutters angebotenen Faktoren (1–4 in
  Schritten bis Vierteln, ganze Punkte, ≥ 600 × 600 Punkte). Hält den Schirm des Besitzers
  auch bei gerundetem EDID auf 1.
- Unter 20" Bezug ≈ 134 ppi (Mutters 135/110), nach Größe statt Anschluss wie Mutter.
- 0 mm oder Seitenverhältnis als Größe → 1. Die „4K → 2“-Regel im ADR war falsch belegt
  (weder Mutter noch KWin), ADR berichtigt.
- Belegt: Unit-Tests mit den ADR-Beispielen, drei Gegenproben; 28 Galeriebilder pixelgleich.
  QEMU meldet bei jeder Auflösung 100 ppi → die VM bekommt 1.

**C0 Schritt 5 erledigt (d146642, 34244c2, 74efde2, 29.11.):** Die Galerie zeigt jeden
Zustand auf HD (1), 1440p (1) und 4K (1,5), in `build/gallery/{hd,1440p,4k}/`, ~5 min.
- Faktor über `~/.config/environment.d` wie ein Nutzer; Klicks in Punkten (dem Tablet die
  Bildschirmgröße in Punkten); Menüleisten- und Dock-Prüfung in Punkten × `Machine::scale`.
- Jedes 4K-Bild, auf 1440p verkleinert, gleicht dem 1440p-Bild (im Mittel 0,5 von 255).
- Fund: Der ins Bild gezeichnete Zeiger (ohne Cursor-Ebene) war bei 1,5 zu groß und
  abgeschnitten – Smithays `from_buffer` nimmt ohne `src` die Punktgröße als Quelle.
  Behoben. Bibata behält zusätzlich 32 und 40 px (Theme 2 → 3,6 MB).
- Kein Gate-Szenario läuft bei Faktor ≠ 1: Den Zeiger und alles bei 1,5 belegt nur die
  Galerie (Augenschein). Ein Szenario bei 1,5 kostet ~2 min je Gate; erst wenn das
  Facelift Skalierungsfehler zeigt.

**C0 Schritt 6: Messbau 0.5.136 liegt auf dem Stick** (29.11., Tag lokal, Smoke grün); der Besitzer
prüft auf 1440p Faktor 1 (sieht aus wie bisher), als Probe `BEIZE_SCALE=1.25` in
`~/.config/environment.d/60-beize-scale.conf`, dazu die B4-Abläufe (Menüwechsel mit Pfeilen,
Ausblenden/Dock, Titel). `hw-test.sh` misst nur den Menüwechsel (späte Bilder); der
Zeiger zeigt auf Hardware die Cursor-Ebene, den gezeichneten Weg sieht er nicht.

**Was sich mit B3.2/B3.3 sichtbar änderte** (Regeln aus ADR 0033, keine neuen Werte):
Dialog-Radius 26 → 28; Feld und Menü-Hervorhebung Radius 10 → 12, die Hervorhebung 4 statt 6
eingerückt (konzentrisch); Alt+Tab konzentrisch (Fläche 28, Kachel 16 im Abstand 12,
Vorschaubild 12); Fehlertext „Gefahr“ statt Apples Rot; Kürzel und Platzhalter in Tinte 2;
Dialogtitel 600 statt 700; Fenstertitel in der Tinte der Palette (#1d1d1d / #f2f2f2 statt
#1a1a1a / Weiß); dunkles Feld Weiß 8 % statt 9 % (der Kontrast-Test).

**Der Weg bis zum Facelift (Besitzer, 29.11.):** Beize wird erst fertig gebaut, dann einmal von
Grund auf gestaltet.
- **Erst das Grundgerüst** – alles, worauf das Design später steht:
  - B3.2/B3.3 nur noch technisch: Menüs, Dialog, Feld, Alt+Tab, Pillen, Fenster, Titelleiste
    und Menüleiste aus `tokens` statt eigener Zahlen, damit das Facelift Werte an einer Stelle
    ändert. Keine Wertefeinarbeit mehr (die offenen Gutachten-Werte unten wandern ins
    Facelift).
  - B4, soweit es Verhalten ist (Ausblenden als Zustand, Dock-Klick, polkit-Text).
  - Phase C ohne eigene Oberfläche: C0 Skalierung je Bildschirm (Voraussetzung, um im Facelift
    HD, 1440p und 4K zu prüfen), Ton, Apps installieren, Updates.
- **Dann das Facelift (Phase D):** Der Auftrag steht fertig in `docs/facelift.md`. Der
  Besitzer startet einen neuen Chat auf hoher Stufe mit einem Satz.
  - Der Agent hat Freiheit über alles, prüft in HD, 1440p und 4K und löst das Vollbild.
  - Er entscheidet selbst, ob Sperrbildschirm, Mitteilungen (C1) und alles andere mit eigener
    Oberfläche gleich mitkommen.
  - Abgenommene Entscheidungen schützt die Reihenfolge Bestandsaufnahme → Entwurf → Gegenprobe.
  - Ein Commit je Bereich: So lässt sich ein einzelner Bereich zurückholen.
  - Das Urteil des Besitzers gilt je Element und dämpft nie den Ehrgeiz.

**Einrasten neu (3c61fa9, e14c249, dd6ec7c; auf Hardware abgenommen in 0.5.134):**
- Der Besitzer sah auf 0.5.133, wie die Titelleiste beim Einrasten wuchs und überblendete:
  altes und neues Bild wurden auf den animierten Rahmen gestreckt.
- Jetzt federt nur der Rahmen und wirft seinen eigenen Schatten. Das Fenster steht ab dem Commit
  in neuer Größe, auf den Rahmen zugeschnitten. Wo der Rahmen noch größer ist, laufen Leiste und
  Hintergrund bis zu seinem Rand weiter (`reshape::extended`, ab der Ausdehnung der Ecken
  `corners::corner`, vom Rahmen des Fensters, nicht seinem Bild) – wie macOS, das Leiste und
  Inhalt beim Rahmen-Animieren nie skaliert.
- Beim Maximieren bleibt das Fenster rund und mit Schatten. Über die letzten Pixel (so weit die
  Ecken reichen) werden Ecken und Schatten kleiner, ohne Sprung bis eckig.
- Gutachten 28.11. eingearbeitet. Offen: Apps mit eigenem Schatten (GTK, Chromium) auf Hardware
  ansehen, sobald Beize solche Apps hat.

**Vom Besitzer auf Hardware (28.11.):** Das neue Glas gefällt (Kontrollzentrum, Dock-Glas,
Haarlinie, dunkle Menüs, Dock-Menü an der Kante). B3.1 ist damit abgenommen, B3.2 baut darauf auf.

**Offen fürs Facelift (Gutachten und Funde aus B3.2/B3.3):**
- Dialog-Werte: Ränder 20 statt 12, Knopf 35 statt 32, Text bei 28 (dann ist auch der Dialog
  konzentrisch).
- Menüzeilen 30 statt 28.
- Alt+Tab-Auswahl „Fläche gewählt“; die Pillen der Leiste „Fläche gewählt“ (ADR 0033 §6; heute
  die vom Besitzer gewählten Werte, `tokens::Bar`).
- Platzhalter im dunklen Feld: Tinte 2 hält im schwersten Fall (dunkles Glas über Weiß) nur
  2 : 1 (`tokens.rs`, Test); vorher ~2,5 : 1, im Hellen ~1,7 → jetzt ~6 : 1.
- Die Ampelfarben der Titelleiste stehen in `titlebar.rs` (zum `Look` gehörig, nicht in
  `tokens`).
- Zur Entscheidung des Besitzers: die Tinte der transparenten Menüleiste (weiß auf hellem
  Hintergrund 2,3 : 1, Regel aus ADR 0028 §3, bewusst wie macOS).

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
- **B2 entfallen (28.11.):** Die zwei Wertesätze (ohne/mit Referenzen) wurden nie gewählt.
  - Der erste Anlauf von B3.1 gefiel dem Besitzer nicht („hingerotzt“: Kontrollzentrum als eine
    große Fläche, Dock 84/R28). Damit erübrigten sich die Sätze.
  - Gebaut wurde stattdessen das abgenommene Layout auf dem neuen System (31993f1).
  - Es gibt einen Satz Tokens, keine Unterordner in `build/gallery/`.
  - Die Bilder in `D:\beize-ref\` bleiben Anregung, keine Vorlage: Aufnehmen, was zu einem
    Desktop für Maus und Tastatur passt.
- **B3 Umbau in Stufen.** Die Hardware-Abnahme läuft gebündelt mit 0.5.135.
  1. **Material: erledigt**, auf Hardware abgenommen (0.5.133, 28.11.). `beize-draw::tokens` mit
     Kontrast-Test (Compile-Zeit-Prüfung für Raster und Radien); `beize_glass_v1` mit Dichten
     und Schattenhöhen (`floating`, `resting`); flüssiges Glas, Grundglas, Rauch und Gauß-Pässe
     entfernt; Kontrollzentrum und Dock im abgenommenen Layout auf Beize-Glas, Haarlinie,
     Menüleiste über Vollbild dicht. Smoke `control_center_glass`.
  2. **Erledigt (8bead68), technisch:** Menüs, Dialog, Feld, Alt+Tab, Pillen auf `tokens`.
  3. **Erledigt (8bead68), technisch:** Fenster, Titelleiste, Menüleiste auf `tokens`. Die
     Menüleiste über Vollbild liegt seit B3.1 auf dichtem Glas, Tinte nach Erscheinungsbild.
  4. **Erledigt:** parley 0.13, skrifa 0.49, resvg 0.50, xkbcommon 0.9 (Dependabot #45);
     `Layout::align` entfällt (parley richtet beim Umbruch aus). Die Gewichte der Menüleiste
     aus `tokens` (App-Name 600 statt 700).
- **B4 Abläufe: erledigt (29.11.),** je mit Smoke und Gegenprobe:
  - Menüwechsel entlang der Leiste setzt das Popup um statt zu schließen (9cf9036, ADR 0032);
  - „Ausblenden“ ist ein eigener Zustand des Compositors (`hide_app`, `hidden`), ohne Trichter;
    die App kommt ganz zurück; „Alle einblenden“ holt nur Ausgeblendetes (abbeae6, ADR 0028);
  - Dock-Klick wie macOS und GNOME: gezeigte Fenster nach vorn, ein minimiertes nur, wenn
    keins gezeigt ist. Die geplante „GNOME-Regel“ (minimiert holen) war falsch belegt
    (Gutachten; `shell_app_compare_windows`, Mutter `window.c:1806`), zurückgenommen;
  - „Minimized“ in der Kürzelspalte statt der Raute (abbeae6);
  - Terminal-Titel = Ordner der Shell aus `/proc/<shell>/cwd` (296fc5b);
  - run0-Dialog: „Terminal wants to run a command as administrator.“ (a92cd7a, ADR 0031).
  - **Auf Hardware ansehen** (Hinweis an den Besitzer mit dem nächsten Messbau): Menüwechsel
    mit Pfeilen, Ausblenden/Dock, Titel.

### Phase C: Systeme, je mit eigenem ADR, auf A und B

0. **Skalierung je Bildschirm** (Besitzer 28.11.: in HD groß, auf 1440p wie heute, auf 4K
   kleiner): ADR 0034, Schritte 1–5 erledigt (oben).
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
