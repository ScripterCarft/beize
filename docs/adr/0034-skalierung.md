# 0034 – Skalierung je Bildschirm

Status: Angenommen · 2026-11-29 (mit dem Besitzer besprochen)

## Kontext

Beize kennt heute keine Skalierung (belegt im Code):

- Der Compositor rechnet überall mit `Scale::from(1.0)` (`scene.rs`, `backdrop.rs`,
  `animation/picture.rs`, `corners.rs`): ein logischer Punkt ist ein Pixel.
- `beize_draw::measures::SCALE` (1,25) ist **kein** Bildschirmfaktor, sondern der gewählte
  Faktor „Beize gegenüber macOS bei 1×“ (Besitzer, 25.10.). Die Tokens (ADR 0033) sind damit
  heute Pixel des 27"-1440p des Besitzers (109 ppi).
- Die Größe des Bildschirms in mm liest der Compositor aus dem EDID (`output.rs:144`) und
  reicht sie nur an `wl_output` weiter.
- Smithay bringt `wp_fractional_scale_v1` mit; `wp_viewporter` ist schon an.
- ADR 0027 §3 legt die Schärfe fest: Fenster rendern direkt in physischen Pixeln
  (`wp_fractional_scale_v1` + `wp_viewporter`), der Compositor skaliert nie herunter.

Folge: Auf einem 24"-HD-Schirm (92 ppi) ist Beize physisch größer als beim Besitzer, auf einem
27"-4K (163 ppi) winzig. Der Besitzer (29.11.): sauber skaliert, die zuverlässigste auf dem
Markt; keine Prozent-Stufen, denn 100 % auf 4K ist schlicht falsch (viel zu klein) – ein Wert
in Pixeln sagt nichts darüber, wie groß etwas aussieht. Das Facelift (Phase D) prüft jedes
Element in HD, 1440p und 4K – ohne Skalierung geht das nicht.

Vorbilder: **Mutter** und **KWin** wählen den Faktor je Ausgang aus Auflösung und physischer
Größe (EDID), unterscheiden eingebaute Laptop-Schirme (näher am Auge) von externen, und geben
ihn gebrochen über `wp_fractional_scale_v1` an die Apps; Apps ohne das Protokoll bekommen den
aufgerundeten ganzzahligen Faktor, und der Compositor skaliert ihr Bild herunter. **macOS**
wählt je Bildschirm eine Vorgabe („sieht aus wie …“) und lässt sie in den Einstellungen
ändern. **Windows** empfiehlt je Bildschirm 100/125/150/175 %.

## Entscheidung

1. **Ein Faktor je Bildschirm**, gebrochen (`Scale::Fractional`, auf 1/120 genau wie das
   Protokoll), am `Output`. Die Tokens werden ausdrücklich zu **logischen Punkten**: Der
   1440p-Schirm des Besitzers bleibt Faktor 1, bitgleich zu heute (Galerie unverändert).

2. **Gleiche Größe auf jedem Bildschirm – der Faktor folgt der Physik, nicht Stufen.**
   Bezug ist, was der Besitzer abgenommen hat: Beize auf seinem 27"-1440p, **109 ppi = 1**.
   - `ppi` aus der Diagonale in Pixeln und in mm des EDID (Mutters `calculate_scale`).
     Idealer Faktor = ppi / 109, damit ein Menü, ein Text, ein Knopf überall gleich groß
     aussieht (gleicher Winkel im Auge bei gleichem Abstand) – macOS' Weg: Es wählt je
     Bildschirm die Vorgabe „sieht aus wie …“ nach seiner Pixeldichte, ohne Prozent.
   - **Vorgabe:** der nächste der Faktoren, die Mutter anbietet
     (`meta_monitor_calculate_supported_scales`): 1 bis 4 in Schritten bis zu Vierteln, bei
     denen der Bildschirm eine ganze Zahl Punkte breit und hoch und mindestens 600 × 600
     Punkte groß ist; bei gleichem Abstand der kleinere. So rückt eine kleine Ungenauigkeit
     im EDID den Schirm des Besitzers nie von 1 weg (590 × 330 mm wären 110 ppi, ideal
     1,013 – bei beliebigem Einrasten 1,0127 statt bitgleich).
   - **Gewählte Faktoren** (`BEIZE_SCALE`, später die Einstellungen) rasten auf den nächsten
     Faktor ein, bei dem der Bildschirm eine ganze Zahl Punkte breit und hoch ist (Mutters
     `get_closest_scale_factor_for_resolution`, 1/120 wie das Protokoll): keine halben
     Punkte am Rand, Kanten bleiben auf Pixeln.
   - **Nie unter 1:** Unter einem Pixel je Punkt wird alles unscharf. Ein grober Schirm (24"-HD,
     92 ppi) bekommt 1 und zeigt Beize so groß, wie seine Pixel es erlauben.
   - Beispiele (Unit-Tests in `scale.rs`): 24"-HD → 1; 27"-1440p → 1 (wie heute, bitgleich);
     27"-4K (163 ppi) → 1,5, sieht aus wie 1440p; 32"-4K (138) → 1,25; 24"-4K (185) → 5/3.
   - **Kleine Schirme** liegen näher am Auge: unter 20" Diagonale (Mutters
     `UI_SCALE_LARGE_MIN_SIZE_INCHES`: „die größten Laptops ~17", HiDPI-Monitore ab ~23"“)
     gilt 109 × 135/110 ≈ 134 ppi = 1 – Mutters Verhältnis von Mobil- zu Desktop-Ziel
     (135 zu 110 dpi) auf Beizes Bezug. Mutter entscheidet nach der Größe, nicht nach dem
     Anschluss (eDP); Beize folgt ihm. 13,3"-Laptop mit 2560 × 1600 (227 ppi) → 5/3,
     14" mit 1920 × 1200 (161 ppi) → 1,25.
   - Kein EDID oder unplausible mm (0 – Beamer, manche VMs – oder das Seitenverhältnis statt
     der Größe, 160 × 90 usw., Mutters `meta_monitor_has_aspect_as_size`): 1. Weder Mutter
     noch KWin raten dann aus der Auflösung. QEMU meldet immer 100 ppi, die VM bekommt also
     bei jeder Auflösung 1; andere Faktoren dort mit `--scale`.

3. **Wählbar ohne Prozent:** In den Einstellungen je Bildschirm drei bis fünf benannte Größen
   wie macOS – „Größer“ … „Standard“ … „Mehr Platz“ –, als Bild gezeigt, nie als Zahl. Jede
   ist der physische Faktor × einem festen Schritt, eingerastet wie oben; gespeichert unter
   dem EDID des Monitors. Bis zu den Einstellungen `BEIZE_SCALE` in `~/.config/environment.d`
   (wie `BEIZE_MENU_BAR`), für den Smoke `bz debug --scale`; es geht der Vorgabe vor wie
   Mutters globaler Faktor, ein unlesbarer Wert lässt die Vorgabe gelten.

4. **Der Compositor** rechnet in logischen Koordinaten (Fensterplätze, Zeiger, Snap-Zonen,
   Panels) und zeichnet in physischen Pixeln: `Scale::from(1.0)` weicht dem Faktor des
   Ausgangs, Ränder rasten auf physische Pixel ein (Smithays `to_physical_precise_round`).
   Eigene Bilder (Glas, Schatten, Ecken, Trichter, Bilder der Animationen) werden in
   physischen Pixeln gerechnet, nicht hochskaliert. Gestaltungslängen (Radien, Fall, Einzug
   und Unschärfe der Schatten, Wackeln, Rand und Schrittweite der Glas-Unschärfe) wachsen mit
   dem Faktor; Haarlinie und Lichtkante des Glases bleiben ein Gerätepixel wie macOS'
   Hairline. Der Rahmen eines Fensters in Pixeln geht von der Lage seines Inhalts aus, die
   Titelleiste ganze Pixel darüber: Maske, Leiste und Inhalt teilen ihre Kanten bei jedem
   Faktor. Der Zeiger: 24 Punkte, aus der nächstgrößeren Größe des Themes flächengetreu
   verkleinert (wie Mutter; das Theme behält 24, 32, 40 und 48 px: höchstens ein Zehntel
   kleiner bei 1,25, 1,5 und 5/3). Ein Zeigerbild, das ein Client
   selbst schickt, ist so groß wie seine Fläche in Punkten, gleich welcher `buffer_scale`:
   aus den Pixeln seines Puffers auf die des Bildschirms umgerechnet (wie Mutter).

5. **Beize UI** (Shell, Terminal, Testclient) beschreibt Szenen weiter in logischen Punkten
   und rastert sie beim Zeichnen mit dem Faktor, den `wp_fractional_scale_v1` je Fläche
   meldet: Puffer in physischer Größe, `wp_viewporter` setzt die logische. Schrift wird in
   Größe × Faktor gesetzt (Parley/Skrifa mit Hinting in Zielgröße), Linien und Kanten rasten
   auf physische Pixel ein. Der Compositor skaliert ihre Bilder nie.
   - Wer eine Szene beschreibt, legt sie in ganzen Punkten an (Zentrieren rundet auf den
     Punkt, wie GTK 4 Widgets in ganzen logischen Pixeln anlegt) und denkt nie an Pixel: Das
     Rastern legt jede Kante auf ein Pixel. Bei Faktor 1 sind die Punkte die Pixel, bitgleich.
   - App-Symbole tragen alle Größen ihres Themes; welche Datei gezeichnet wird, entscheidet
     erst das Rastern nach Größe × Faktor (Icon Theme Specification: Suche nach Größe und
     Faktor). Ein Symbol von 56 Punkten bei 1,5 kommt aus der Datei für 84 Pixel, nicht aus
     der für 56, hochgezogen.

6. **Fremde Apps:** mit `wp_fractional_scale_v1` (GTK ab 4.14, Qt 6, Chromium/Electron,
   Firefox) wie Beize UI. Ohne: `wl_output.scale` und `buffer_scale` aufgerundet, der
   Compositor skaliert herunter (wie Mutter und KWin; anders geht es nicht). Xwayland gibt es
   nur je App und nur, wenn sie nichts anderes kann (ADR 0039 §7).

7. **Mehrere Bildschirme** (ADR 0029, später): Der Faktor gehört von Anfang an zum Ausgang,
   nicht zum Compositor; ein Fenster bekommt den Faktor des Bildschirms, auf dem es
   überwiegend liegt.

8. **Was bleibt:** `measures::SCALE` bleibt der Gestaltungsfaktor gegenüber macOS und wird
   umbenannt, damit niemand ihn für den Bildschirmfaktor hält (`MACOS_TO_BEIZE`); was das
   Facelift daraus macht, entscheidet es.

## Reihenfolge (je Schritt `bz gate` grün)

1. Compositor rechnet mit dem Faktor des Ausgangs; bei Faktor 1 bitgleich (Galerie,
   Vergleichsbilder). `bz debug --scale 1.5` als Werkzeug.
2. `wp_fractional_scale_v1` im Compositor; Beize UI rastert mit dem gemeldeten Faktor.
3. Shell (Leiste, Dock, Menüs, Kontrollzentrum, Alt+Tab, Dialog) in logischen Punkten –
   was heute Pixel annimmt, zieht auf.
4. Vorgabefaktor aus dem EDID, `BEIZE_SCALE`.
5. **Galerie in drei Größen:** HD (1920×1080, 1), 1440p (1), 4K (3840×2160, 1,5) – der Beleg
   für das Facelift.
6. Messbau: der Besitzer prüft auf Hardware (1440p, Faktor 1; mit `BEIZE_SCALE` 1,25 als
   Probe) zusammen mit den B4-Abläufen.

## Folgen

- Großer Umbau im Compositor (jede Stelle mit `Scale::from(1.0)` und jede Pixelannahme im
  Renderer) und in Beize UI. Bei Faktor 1 darf sich nichts ändern – das prüfen Galerie und
  Vergleichsbilder pixelgenau.
- Gebrochene Faktoren lassen Kanten zwischen Pixeln fallen: Einrasten auf physische Pixel ist
  Pflicht, sonst wird es unscharf (der häufigste Fehler anderer Desktops, ADR 0027).
- Die Messbauten lassen sich nur auf 1440p prüfen, solange der Besitzer keinen anderen
  Bildschirm hat; HD und 4K belegt die Galerie in der VM.
