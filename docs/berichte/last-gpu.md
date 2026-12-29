# GPU- und CPU-Last von Beize: Bericht (21.12.2026)

Nur gelesen, nichts geändert. Grundlage: Quelltext auf `main`, Pacing-Log des Messbaus 0.5.146
(`~/hw-logs/results-20261221-191012/user-journal.log`, `greeter.log`; RTX 3070 Ti, NVK, 2560×1440 @ 240 Hz),
Mesa 26.3.1 aus `build/cache` (WSI-Quelltext). VM-Zahlen sind nicht verwendet.
Status je Fund: **BELEGT** (Quelltext oder Messung), **ERSCHLOSSEN**, **MESSEN** (mit genauer Messung).
Alle Zahlen für die UHD 620 sind **Schätzungen** mit der genannten Annahme.

## Kurzfassung

1. **Auf einem Laptop mit UHD 620 läuft Beize heute gar nicht auf der GPU:** Der Kernel hat kein i915/xe
   und Mesa kein ANV. Es bliebe simpledrm mit lavapipe (Zeichnen auf der CPU). Das kommt vor jeder
   Optimierung.
2. Die Effekte selbst sind nicht zu teuer. Teuer ist, **wie viel neu gezeichnet wird**:
   - Jede Beize-UI-Fläche meldet bei jedem Bild ihre ganze Fläche als geändert (Mesa-WSI ohne
     `VkPresentRegionsKHR`). Bei Sperre und Greeter ist das der ganze Bildschirm, bei jeder Taste und
     jedem Bild des Wackelns.
   - Glas, das sich nur verschiebt, wird jedes Bild neu unscharf gerechnet.
   - Das Glas einer Fläche wird über das umschließende Rechteck aller Teile gerechnet (bei der Sperre
     Feld + Profil + Ein/Aus-Knopf in der Ecke: etwa 3,7-mal zu groß).
3. Unverhältnismäßige Effekte habe ich **keine** gefunden. Die Einschätzung des Besitzers stimmt.
4. Gewinn ohne sichtbaren Unterschied, geschätzt auf UHD 620 @ 4K: Wackeln der Sperre von etwa 26–30 ms
   auf unter 1 ms je Bild, Tippen in der Sperre von etwa 18 ms auf unter 1 ms, Kommen der Sperre und
   Greeter-Start etwa ein Drittel weniger.

## Was das Log zeigt (0.5.146, 3070 Ti)

| Szene | Bilder | GPU Median/Max ms | Blur Median ms, in Bildern | Quads | spät |
| --- | --- | --- | --- | --- | --- |
| Desktop, Tippen im Terminal (vor dem Schlaf) | 18–70 je 1–3 s | 0,09 / 0,10 | – | 9 | 0 |
| dasselbe nach Schlaf und Aufwachen | 19–115 je 1–6 s | **0,30** / 0,30 | – | 9 | 0 |
| Polkit-Dialog erscheint | 68 | 0,14 / 2,25 | 1,23, in 2 | 11 | 1 |
| Dialog wackelt | 37 | 0,46 / 0,52 | 0,29, in **26** | 11 | 1 |
| Dialog schließt | 61 | 0,47 / 0,96 | 0,29, in 47 | 11 | 0 |
| Beize-Menü auf/zu | 51 | 0,36 / 1,32 | 0,25, in 48 | 13 | 0 |
| Sperre kommt (1.) | 460 | **2,09** / 5,31 | 0,23 (max 3,12), in 102 | 10 | 14 |
| Sperre: falsch, Wackeln, Tippen (1.) | 203 | 0,34 / 5,27 | **3,05**, in 21 | 17 | **98** |
| Aufsperren (1.) | 388 | 1,35 / 2,54 | 0,19, in 192 | 51 | 4 |
| Sperre kommt (2., nach dem Schlaf) | 390 | 1,16 / 1,67 | 0,10, in 80 | 10 | 0 |
| Wackeln + Aufsperren (2.) | 680 | 1,54 / 4,66 | 0,22, in 224 | 51 | 17 |
| Greeter beim Start | 418 | 1,73 / 5,43 | **2,67**, in 39 | 24 | **103** |

Was daraus folgt:

- **Die späten Bilder beim ersten Wackeln** (210,743–210,818 s) brauchen auf der GPU je **4,9–5,25 ms**,
  CPU-Teil „glass“ nur 0,01 ms. Das sind etwa 3,05 ms Blur und etwa 2,1 ms, in denen der ganze Bildschirm
  neu zusammengesetzt wird. **BELEGT** aus den Zeilen `late frame`.
- **Ein ganzes Bild der Sperre kostet etwa 2 ms GPU bei nur 10 Quads** (Median beim Kommen der Sperre).
  Das ist Arbeit je Pixel, nicht je Quad. Bei rund 89 MB Verkehr je Bild (3,7 MP × ~24 B) sind das etwa
  45 GB/s, weit unter den 608 GB/s der Karte. Die Karte lief also wohl mit niedrigem Speichertakt.
  **ERSCHLOSSEN**; das passt zum Verdacht „Takt“ aus STATUS 1.3.
  Damit sind diese Zahlen ein brauchbares Abbild einer schwachen GPU, etwa 1,5- bis 2-mal so viel
  Bandbreite wie eine UHD 620 mit Dual-Channel-DDR4 (38 GB/s theoretisch, ~20 GB/s nutzbar).
- **Gleiche Arbeit, andere Zeit:** Dieselben Bilder mit 9 Quads im Desktop kosten vor dem Schlaf 0,09 ms
  und danach 0,30 ms (3,3-mal). Das ist ein zweiter Beleg, dass der Takt der GPU wechselt. **BELEGT**
  (Messung), Ursache **MESSEN**.
- **Achtung beim Deuten der GPU-Zeit:** Sie läuft vom ersten bis zum letzten Zeitstempel des Bilds des
  Compositors. Rechnet zugleich ein Client auf derselben GPU (beim Wackeln zeichnet `beize-login-ui` jedes
  Bild ganz, siehe F1), kann dessen Arbeit in der Spanne liegen. **ERSCHLOSSEN**, nicht belegt.

**Umrechnung auf UHD 620 @ 4K (3840×2160, 60 Hz):** 2,25-mal so viele Pixel wie 1440p und etwa 2,25-mal
weniger Bandbreite als die 3070 Ti im gemessenen Zustand, also **Faktor ~5 auf die gemessenen ms**.
Grobe Schätzung; mit Single-Channel-RAM (häufig bei billigen Laptops von 2018) ist es noch einmal das
Doppelte. Das Budget bei 60 Hz ist 16,7 ms.

## Funde, nach Gewinn auf schwacher Hardware

### F0: Für Intel- und AMD-Grafik fehlen Kernel- und Vulkan-Treiber (BELEGT)

- **Wo:**
  - `kernel/beize.config:3287` `# CONFIG_DRM_I915 is not set`, `:3327` XE und `:3266` AMDGPU ebenso;
    nur NOUVEAU (`:3289`) und SIMPLEDRM (`:3313`).
  - `recipes/mesa.toml:107` `-Dvulkan-drivers=nouveau,swrast`.
- **Folge:**
  - Ein Laptop mit UHD 620 hätte nur simpledrm, also das Bild der Firmware: kein Moduswechsel,
    kein vblank, und ein externer 4K-Monitor bleibt sehr wahrscheinlich dunkel (ERSCHLOSSEN).
  - Gezeichnet würde mit lavapipe auf der CPU. Flüssig ist das bei keiner Optimierung unten.
- **Fix:**
  - Kernel: `CONFIG_DRM_I915=m` und `CONFIG_DRM_XE=m` (dazu `AMDGPU` für AMD), mit den Firmware-Dateien
    für i915 (DMC, GuC/HuC; ohne DMC keine tiefen Stromsparzustände).
  - Mesa: `-Dvulkan-drivers=nouveau,intel,amd,swrast`. ANV deckt Gen9 (Skylake, Kaby Lake, also
    UHD 620) und neuer ab.
  - Vorbild: Fedora Workstation und jede große Distribution liefern i915, xe, amdgpu, ANV und RADV aus.
    Dazu die Regel „Wertig auf jeder Hardware“ und Issue #17.
- **Gewinn:** die Voraussetzung für alles andere. **Risiko:** neue Treiberwege ohne Test-Hardware beim
  Besitzer; die VM prüft sie nicht. **Aufwand:** klein im Code, aber ein Hardware-Test auf Intel ist
  nötig. **Sichtbar:** nein.

### F1: Jede Beize-UI-Fläche meldet bei jedem Bild ihre ganze Fläche (BELEGT)

- **Wo:**
  - `os/beize-ui/src/window.rs:461–520` (`draw_once`) präsentiert ohne `VkPresentRegionsKHR`; im ganzen
    `os/` gibt es keinen Treffer für `incremental_present` oder `PresentRegions`.
  - Mesa `src/vulkan/wsi/wsi_common_wayland.c:3421–3432`: Ohne Regionen setzt die WSI
    `wl_surface_damage_buffer(0, 0, INT32_MAX, INT32_MAX)`.
  - Der Client zeichnet zudem jedes Bild ganz. Bei durchsichtigen Flächen sind das zwei volle Durchgänge:
    die Szene in ein RGBA16F-Bild, dann `ENCODE` ins Ziel (`os/beize-ui/src/renderer.rs:235–325`;
    `load: false` → `DONT_CARE`).
- **Folge im Compositor:** Der Damage-Tracker (`output.rs:934`) zeichnet die ganze Fläche neu.
  `LiveGlass::changed_in` (`backdrop.rs:1148–1171`) sieht diese Damage über dem Glasbereich und rechnet
  das Glas neu, obwohl sich nur ein Teil geändert hat.
- **Wie oft:**
  - Sperre und Greeter (`cover`, Vollbild 2560×1440, durchsichtig): bei jeder Taste, bei jedem Bild des
    Wackelns, beim roten Abklingen (0,9 s) und beim Ein- und Ausblenden des Hinweises.
    Gemessen: etwa 2,1 ms je solchem Bild im Compositor (siehe oben).
  - Desktop: Terminal, Menüleiste, Dock, Dialoge. Die 47 Blurs beim Schließen des Dialogs
    kamen nicht daher: Das Glas ging mit seiner Fläche und wurde je Bild neu gerechnet (behoben 23.12.).
- **Schätzung UHD 620 @ 4K, eine Taste in der Sperre:**
  - Compositor: ganzer Bildschirm (Hintergrund, Abdunklung, Cover), 8,3 MP × ~24 B ≈ 200 MB ≈ 10 ms.
  - Client: 8,3 MP × ~20 B (16F schreiben und lesen, 8 Bit schreiben) ≈ 166 MB ≈ 8 ms.
  - Zusammen ~18 ms, also mehr als ein Bild bei 60 Hz **für einen Punkt im Passwortfeld**.
  - Nachher: Damage etwa das Feld, unter 0,1 MP, unter 1 ms.
- **Fix in zwei Stufen:**
  - (a) Beize UI berechnet die Damage aus dem Unterschied zur letzten Szene (Quads vergleichen) und
    übergibt sie mit `VkPresentRegionsKHR` (Mesa setzt sie in `damage_buffer` um). Das entlastet sofort
    den Compositor und das Glas.
  - (b) Der Client zeichnet nur diesen Bereich: Damage je Swapchain-Bild aufsummieren (Vulkan kennt kein
    Buffer-Age), Scissor, `LOAD` statt `DONT_CARE`, den 16F-Umweg ebenso begrenzen.
  - Vorbild: GTK 4 (`gdkvulkancontext.c`: `VkPresentRegionsKHR`, Regionen je Swapchain-Bild; die
    Damage aus `gsk_render_node_diff`). Chromium (Partial Swap) und Firefox WebRender (Partial Present)
    machen es ebenso.
- **Risiko:** Ein vergessener Bereich lässt alte Pixel stehen. Ein Test vergleicht dieselbe Szenenfolge
  voll und teilweise gezeichnet, Pixel für Pixel, auf lavapipe. Gegenprobe: eine Damage, die einen Quad
  auslässt, muss rot werden.
- **Aufwand:** (a) klein bis mittel, (b) mittel. **Sichtbar:** nein (gleiche Pixel).

### F2: Bewegtes Glas wird je Bild neu unscharf, obwohl dahinter nichts sich ändert (BELEGT)

- **Wo:**
  - `backdrop.rs:1119–1120`: `again = changed || !blur.drawn || self.region != Some(region) || …`.
    Jede Verschiebung ändert `region`, also neuer Blur.
  - Dazu wird der ganze Bereich neu gezeichnet, Fenster davor ohne Verdeckung (`scene.rs:226–233`,
    `hides_nothing`).
- **Zwei Fälle:**
  - **Dialog wackelt** (Compositor): `animation/dialog.rs:179` verschiebt mit `shift`.
    `Glass::reads` (`backdrop.rs:583–596`) enthält die verschobenen Grenzen, also ändert sich der
    Bereich jedes Bild. Gemessen: **26 Blurs in 37 Bildern**, je 0,29 ms.
  - **Sperre wackelt** (Client): `beize-login-ui/src/main.rs:541` schiebt die Glasformen selbst
    (`look.rs:155`, `:204`). Gemessen: **21 Blurs zu 3,05 ms** (beim zweiten Mal 0,22 ms).
- **Fix:**
  - Dialog: `reads` um die Reichweite des Wackelns erweitern, wie es für das Skalieren schon geschieht
    (`reads`, Prüfung von 0.5.130). Dann bleibt der Bereich gleich, und das Glas liest den letzten Blur
    verschoben (`texture`/`covers` gibt es schon). Exakt dasselbe Bild.
  - Sperre (der Compositor kennt den Weg nicht): Solange sich dahinter nichts ändert, wächst der
    Bereich nur, statt zu wandern (Vereinigung aus altem und neuem Bereich). Neu gerechnet wird nur, wenn
    die neuen Grenzen plus Rand nicht im gerechneten Bereich liegen. Beim Wackeln um ±10 pt sind das
    2–3 Blurs statt ~20.
  - Vorbild: Windows Mica (nimmt das Hintergrundbild einmal unscharf und liest es danach nur) und
    Hyprland `blur:new_optimizations` (der unscharfe Hintergrund wird einmal gerechnet, bewegte Fenster
    lesen ihren Ausschnitt).
- **Bedingung:** `changed_in` vergleicht nur `id`, `commit` und `geometry`, nicht `alpha` und `src`.
  Smithays Damage-Tracker vergleicht beides (`damage/mod.rs:145–148`). Ein Element dahinter, das nur
  ausblendet oder zoomt (Abdunklung, `wallpaper(nearer)`), gilt der Glas-Prüfung als unverändert.
  Vor F2 mit aufnehmen, sonst bleibt beim Wiederverwenden ein veralteter Blur stehen.
  **BELEGT** aus dem Quelltext; ob man es heute sieht, ist offen (das Glas blendet mit der Sperre).
- **Schätzung UHD 620 @ 4K, Wackeln der Sperre:** heute etwa 5,2 ms × 5 ≈ 26 ms je Bild, dazu der Client
  aus F1, also etwa 30 fps. Mit F1 und F2 bleibt die Damage von Feld und Profil (~0,2 MP) und kein Blur:
  **unter 1 ms**.
- **Risiko:** gering beim Dialog (exakt). Bei der Sperre ist der Rand mal weiter, mal näher, wie heute
  auch. Screenshot-Vergleich vorher und nachher (Gegenprobe).
- **Aufwand:** Dialog klein, Sperre klein bis mittel. **Sichtbar:** nein.

### F3: Ein Glas für weit verstreute Teile wird über das ganze umschließende Rechteck gerechnet (BELEGT)

- **Wo:** `backdrop.rs:582` (`bounds` = Vereinigung aller Teile) und `:1093–1101` (Bereich = `bounds` +
  64 pt Rand).
- **Bei der Sperre** sind die Teile das Profil (`look.rs:155`), das Feld (`:204`) und der Ein/Aus-Knopf
  unten rechts (`:81–88`). Bei 2560×1440:
  - heute: ein Bereich von x 1096–2560, y 1116–1440, also 1464 × 324 = **0,47 MP**;
  - getrennt: Feld+Profil etwa 368 × 288 = 0,11 MP, Knopf etwa 168 × 124 = 0,02 MP, zusammen
    **0,13 MP (3,7-mal weniger)**;
  - und der Knopf bewegt sich beim Wackeln nie und müsste nicht mitgerechnet werden.
- **Wie oft:** bei jedem Blur der Sperre und des Greeters (Kommen: 102 bzw. 39 Blurs; Wackeln).
- **Fix:** Teile, deren Bereiche samt Rand sich nicht überlappen, bekommen je ein eigenes `LiveGlass`.
  Vorbild: macOS (jede `NSVisualEffectView` rechnet ihren eigenen Hintergrund) und Windows (jeder
  Acrylic-Pinsel für sich). KWin nimmt dagegen auch das umschließende Rechteck (`boundingRect`); das ist
  also kein Vorbild.
- **Schätzung UHD 620:** Greeter-Start Blur 2,67 ms × 5 ≈ 13 ms → etwa 4 ms je Blur-Bild.
- **Risiko:** gering, mehr Elemente. **Aufwand:** klein bis mittel. **Sichtbar:** nein; jedes Teil
  behält seinen 64-pt-Rand.

### F4: Die Abdunklung hinter der Sperre ist eine eigene Vollbild-Schicht (BELEGT, Gewinn MESSEN)

- **Wo:** `state/frame.rs:430–438` legt `backdrop.shade(covered)` als eigenes Element über den
  Hintergrund; `backdrop.rs:484–493` ist eine Spalte, über den Bildschirm gestreckt und überblendet.
- **Wie oft:** in jedem Bild, das den ganzen Bildschirm zeichnet: Sperre kommt/geht, Greeter-Start,
  Abmelden, Wackeln heute (wegen F1).
- **Kosten:** etwa 8 B von rund 24 B je Pixel eines solchen Bilds. Schätzung UHD 4K: Sperre kommt
  2,09 ms × 5 ≈ 10,5 ms Median (max ~27 ms), davon etwa ein Drittel weniger.
- **Fix:** Den Hintergrund mit dem Faktor der Abdunklung je Zeile im selben Quad zeichnen
  (Multiplikator im Shader, `covered` als Wert); ebenso die Leiste (`scrim`).
  Vorbild: GNOME Shell dunkelt den Hintergrund der Sperre über `MetaBackgroundContent`
  (`brightness`, `vignette`) im selben Zeichenweg ab, nicht mit einer Schicht darüber.
- **Risiko:** Die Rundung kann in der letzten 8-Bit-Stufe abweichen, weil im selben Shader statt mit
  Blending gerechnet wird. Mit einem Pixelvergleich prüfen. **Aufwand:** klein bis mittel.
  **Sichtbar:** nein.

### F5: Kein Direct Scanout für Vollbild-Apps (BELEGT, wichtig mit den Apps, C3)

- **Wo:** `output.rs` zeichnet immer über `OutputDamageTracker` in den eigenen Puffer; es gibt kein
  `ScanoutCandidate` und keine Primary- oder Overlay-Zuweisung. ADR 0027 (Abschnitt „Schwache
  Rechner“) verspricht es, ADR 0028 sagt „noch nicht gebaut“.
- **Kosten:** Ein 4K-Video mit 60 fps kopiert je Bild 8,3 MP × 8 B ≈ 66 MB, also etwa 4 GB/s oder ~20 %
  der Bandbreite einer UHD 620. Dazu kommen GPU-Wecken und Strom.
- **Fix:** ein Vollbild-dmabuf direkt auf die Primary-Ebene (Test-Commit, Rückfall aufs Zeichnen).
  Vorbilder: Mutter, KWin, wlroots, Weston, niri. Animierte Fenster sind ausgenommen (ADR 0032).
- **Wann:** mit Stufe 4 (Apps); heute gibt es keine Vollbild-App. **Aufwand:** mittel bis groß.
  **Sichtbar:** nein.

### F6: Durchsichtiges Vollbild-Cover, fast nur leere Pixel (MESSEN, nicht empfohlen ohne Zahl)

- Das Cover von Sperre und Greeter ist 2560×1440 und größtenteils durchsichtig. Bei
  Vollbild-Übergängen liest und überblendet der Compositor es ganz (12 B je Pixel).
- **Möglich wären:**
  - Teilflächen (Subsurfaces) für Uhr, Leiste und den Block unten. Vorbild: Chromiums Delegated
    Compositing, GTKs `GtkGraphicsOffload`.
  - oder `discard` bei Alpha 0 im Shader. Dafür kenne ich kein Vorbild.
- Erst messen, wenn F1 und F4 stehen: Nach F1 fällt das nur noch beim Kommen und Gehen an
  (zwei bis drei Mal je Sitzung).

## Schon effizient (nicht neu bauen)

- **Nur Geändertes zeichnen:** Damage-Tracker mit Buffer-Age; deckende Bereiche verdecken, was darunter
  liegt, auch bei runden Ecken (`corners.rs:240–259`); `FB_DAMAGE_CLIPS` an KMS (`output.rs:967`).
- **Nichts zu tun, kein Bild:** Hat sich nichts geändert, gibt es keinen Commit (`output.rs:957`).
  - In Ruhe stellt nichts einen Timer. Es gibt kein Polling. Verdeckte Fenster bekommen 1 Rückruf je
    Sekunde (`state/mod.rs:133`).
  - Die Uhr der Shell ist ein `timerfd` zur vollen Minute. Die Dienste der Shell arbeiten mit Fristen.
- **Hardware-Cursor:** eigene Ebene, wenn das Bild passt. Der Zeiger löst kein Neuzeichnen aus.
- **Zeichnen direkt in den Bildschirmpuffer** auf echten GPUs (keine Schattenkopie).
- **Ein Shader, bindless:** etwa 2 Draws je Bild. CPU je Bild Median 0,03–0,4 ms, 99 % unter 1 ms
  (Log).
- **Glas:**
  - Es wird nur neu gerechnet, wenn sich dahinter etwas ändert; im Ruhezustand gibt es 0 Blurs (Log).
  - Dual Kawase auf ein Viertel der Auflösung (KWins Verfahren), im selben Submit wie das Bild.
  - Beim Skalieren eines Dialogs bleibt der Bereich gleich (`reads`, 2 Blurs beim Erscheinen).
- **Schatten:** in geschlossener Form, nur außerhalb des Werfenden gezeichnet (`render/frame.rs:233–260`).
- **Hintergrund:** einmal je Größe und Erscheinungsbild, das andere vorab. Die Helligkeit wird mit einer
  Tabelle gemessen (statt `powf` je Pixel).
- **Animationen:** für den Ziel-vblank gerechnet, in Ruhe ohne Wecken. Eigene Bilder (Schließen,
  Einrasten) entstehen im selben Submit.
- **Clients:** takten über Frame-Callbacks im MAILBOX-Modus. Deckende Fenster setzen eine Opaque-Region.

## Unverhältnismäßige Effekte?

**Keine gefunden.**

- Kontinuierliche Ecken (`atan` nur in der Eckzone), Korn (zwei Hashes), Lichtkante (nur im 1,5-px-Ring),
  analytische Schatten und Kawase-Blur sind gängig und billig.
- Der 16F-Umweg für durchsichtige Clients ist eine bewusste Qualitätsentscheidung (Textkanten in
  linearem Licht). Er ist nur deshalb teuer, weil heute jedes Bild ganz gezeichnet wird (F1).
- Zoom und Blende des Hintergrunds beim Sperren gibt es bei macOS und iOS ebenso.

Was Last kostet, ist der **Umfang des Neuzeichnens** (F1–F4), nicht ein Effekt.

## Nebenbefunde

- ADR 0027 („Schwache Rechner“): Laut ADR schaltet Beize auf lavapipe teure Effekte selbst ab
  (Unschärfe als deckende Fläche). Im Code habe ich das nicht gefunden (kein Zweig nach Gerätetyp in
  `backdrop.rs`, `glass.rs`, `scene.rs`). Zweitrangig, sobald F0 steht; das ADR sollte es aber nicht
  behaupten.
- Für Clients gibt es kein Pacing-Log: Was `beize-login-ui` oder das Terminal je Bild auf CPU und GPU
  kosten, ist ungemessen (MESSEN). Eine Zeile wie die des Compositors (Bilder, CPU, GPU-Zeitstempel,
  gezeichnete Fläche) würde F1 belegen.

## Empfohlene Schritte (in dieser Reihenfolge)

1. **Erst messen, dann sparen.**
   - Messbau wie in STATUS 1.3: Wackeln sofort, nach 5 s, nach 60 s Ruhe und nach dem Aufwachen.
   - Vorher in die Zeile `pacing:` zusätzlich **gezeichnete Fläche (MP, Summe der Damage) und
     Blur-Fläche (MP)** aufnehmen. Dann ist **GPU-ms je MP** der Takt-Anzeiger, unabhängig von der
     Arbeit. Er trennt Takt (gleiche ms/MP, aber schwankend mit der Ruhezeit) von Konkurrenz durch den
     Client (ms/MP steigt nur, wenn der Client zeichnet).
   - Beleg dafür: ms/MP der Idle-Bilder vor und nach dem Schlaf (heute 0,09 gegen 0,30 ms bei 9 Quads).
2. **F2 und F3 im Glas** (klein, exakt):
   - `reads` mit der Reichweite des Wackelns; der Bereich wächst nur, solange dahinter nichts sich
     ändert; ein `LiveGlass` je Gruppe von Teilen; `changed_in` vergleicht auch `alpha` und `src`.
   - Beleg im Pacing-Log:
     - Dialog wackelt: „blur … in 26 frames“ → ≤ 2;
     - Sperre wackelt: „in 21“ → ≤ 3, Blur-Fläche 0,47 → ~0,11 MP;
     - Sperre kommt: Blur-Fläche je Bild −70 %.
3. **F1 (a): Damage aus dem Unterschied der Szenen**, mit `VkPresentRegionsKHR` übergeben.
   - Beleg: Bilder beim Tippen in der Sperre heute ~2 ms GPU bei Vollbild-Damage, danach < 0,1 ms;
     gezeichnete Fläche je Taste 3,7 MP → < 0,05 MP.
   - Dazu: Dialog schließt über dem Terminal, „in 47“ Blurs → nur noch, wenn die Ausgabe unter dem Glas
     liegt.
4. **F1 (b): Client zeichnet nur die Damage**, und **F4: Abdunklung im Hintergrund-Quad**.
   - Beleg: neue Client-Pacing-Zeile, GPU je Taste in `beize-login-ui` (vorher Vollbild,
     nachher Feldgröße).
   - Sperre kommt: GPU-Median 2,09 ms (1. Sperre) bzw. 1,16 ms (2. Sperre) → etwa −30 %, Quads −1.
5. **F0: Intel-, xe- und AMD-Treiber in Kernel und Mesa**, dann ein Messbau auf einem echten Gerät mit
   UHD 620.
   - Beleg: dieselben Pacing-Zeilen (Sperre kommt, Wackeln, Tippen) auf 1080p und am 4K-Monitor; Ziel:
     kein Bild über 16,7 ms, späte Bilder 0.
   - F0 steht hier zuletzt, weil es eigene Hardware braucht. Es ist aber die Voraussetzung, dass Beize
     auf einem solchen Laptop überhaupt auf der GPU läuft.
   - Direct Scanout (F5) kommt mit den Apps (Stufe 4).

## Nach dem Bau (F1 bis F4, 0.5.147)

- Apps melden (`os/beize-ui/src/damage.rs`) und zeichnen nur, was sich geändert hat: ein Buchstabe an
  der Sperre 0,017 statt 1,024 MP im Compositor (VM; das Wackeln 0,111); ein Buchstabe bei 2560×1440 auf lavapipe 6,9 → 2,1 ms.
  `beize-ui-test --partial` vergleicht im Gate Pixel für Pixel. `BEIZE_LOGIN_UI_LOG=debug` sagt je Bild
  Fläche, CPU und GPU.
- Die Abdunklung (Sperre, Greeter, Leiste) steckt im Quad des Hintergrunds: ganzes Bild auf lavapipe
  5,4 → 4,1 ms, in Ruhe kein Pixel anders, unterwegs höchstens eine Stufe (bis 4 Pixel um zwei).
- Späte Bilder beim Wackeln der Sperre: weg. 0 von 1.178 (0.5.146: 98 von 203), GPU im Median 0,05 ms je
  Bild. Die ms je MP hängen nicht an der Ruhezeit davor (1,08 / 0,75 / 0,96 / 1,00 nach 54 / 4 / 57 / 21 s):
  den Takt als Ursache belegt das nicht.

## Entsperren (0.5.166, 29.12.)

- **Gleiche Arbeit, zehnmal so teuer.** Entsperren malt je Bild 3,686 MP. Kurz nach dem Aufwachen aus dem Schlaf kostete das 0,05 ms je MP,
  sonst 0,45 bis 0,58, bei gleich viel Glas und gleich vielen Quads. **BELEGT**
- **Der Takt erklärt es.** Nach dem Aufwachen läuft die Karte voll, sonst im Ruhetakt. Unter Windows steht sie in Ruhe auf 210 MHz und der Speicher auf
  405 MHz, das sind rund 26 GB/s: so viel wie DDR4 in einem Notebook von 2018 (19 bis 38). **ERSCHLOSSEN**, denn nouveau sagt den Takt nicht.
- **Folge:** Wer auf der RTX im Ruhetakt in 4,17 ms fertig wird, hat auf einer UHD 620 mit 60 Hz (16,7 ms) Luft, soweit der Speicher bremst. Gemessen ist
  das auf Intel noch nicht.
- **Was seitdem fehlt:**
  - Nichts wird mehr kopiert: Glas und Rauch lesen das Bild, wo es liegt, der Rauch legt sich halb durchsichtig darüber. Die Kopie war die Hälfte des
    Speicherverkehrs eines Blurs.
  - Glas wechselt sich ab (`Turns`): auf Bildschirmen über 60 Hz höchstens alle 15 ms ein neuer Blur je Glas und möglichst einer je Bild, das älteste
    zuerst. Bei 60 Hz hat ein Bild viermal so viel Zeit wie bei 240, dort ändert das nichts.
  - Glas, das um einen Pixel wächst, rechnet nicht mehr sofort neu; der Rauch reicht nur noch, so weit man ihn sieht, nicht über die ganze Fläche der Liste.
  - Die gehende Sperre wird nicht mehr gezeichnet, sobald sie unsichtbar ist (nach etwa 0,6 von 1,6 s); der Hintergrund geht die letzten Pixel in Achtelschritten.
- **In der VM (1280 × 800):** höchstens 0,32 statt 0,81 MP Blur je Bild beim Entsperren, mit Liste 0,53 statt 1,10.
- **Aussehen:** in Ruhe jedes Bild gleich bis auf eine von 255 Stufen, an der Sperre bis auf drei. Der Rand des Rauchs über Text ist nur vergrößert anders.
