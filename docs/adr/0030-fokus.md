# 0030 – Fokus: wer mit der Tastatur nach vorne kommt

Status: Angenommen · 2026-11-15 (mit dem Besitzer besprochen), für Apps in der Sandbox geändert · 2026-12-31

## Kontext

Bis 0.6 kam ein neues Fenster nur in Ausnahmefällen mit der Tastatur nach vorne:
- kein Fenster war aktiv,
- es kam mit einem Token,
- es gehörte zur aktiven App (cgroup),
- die letzte Eingabe ging an Beize (Zähler „erwartet“),
- oder seine Unit stand in `~/.config/beize/come-forward`.

Der Besitzer lehnte die Liste und den Zähler ab (1.11.): Es wird nichts fest eingetragen und
nichts geraten. Sein Prüfstein: `op` im Terminal, und das Entsperrfenster von 1Password steht
vorne, mit dem Cursor im Passwortfeld, wie unter Windows und macOS.

Was 1Password unter Linux macht, ist am Paket 8.12.44 belegt (statisch untersucht, nicht
ausgeführt):
- Das Entsperrfenster („AuthPrompt“) ist bei jedem Anzeigen ein **neues** Electron-Fenster
  (`alwaysOnTop`, `skipTaskbar`, rahmenlos). Es fordert den Fokus nicht an und übergibt kein
  Token.
- Chromium holt ein Fenster nur über ein Token nach vorne, das es sich selbst ausstellt, mit der
  letzten Eingabe **in die eigene App** (`WaylandToplevelWindow::Activate`). Nach einer Eingabe
  im Terminal ist dieses Token ungültig.
- `op` spricht über den Socket `1Password-BrowserSupport.sock` direkt mit der App. `op` ist
  setgid `onepassword-cli` und damit für andere Prozesse gesperrt (nicht dumpbar). Ohne
  Root-Rechte lässt sich nicht feststellen, mit wem `op` verbunden ist.

Unter Windows (`AllowSetForegroundWindow`) und macOS (`yieldActivation`) gibt die aufrufende
Seite den Vortritt ausdrücklich ab. Unter Linux gibt es dafür nichts, und 1Password tut es dort
auch nicht.

Vorbilder: **Mutter** gibt einem neuen Fenster den Fokus, außer der Benutzer hat nach dessen
Zeitstempel im aktiven Fenster gearbeitet (`intervening_user_event_occurred`,
`focus-new-windows=smart`). Ein Wayland-Fenster ohne Token hat keinen Zeitstempel, es kommt
also nach vorne. **KWin** hält ab Werk dasselbe (`FocusStealingPreventionLevel` Low). Ein schon
vorhandenes Fenster holen beide nur mit einem gültigen Token nach vorne. Darauf ist 1Password
gebaut.

## Entscheidung

1. **Ein neues Fenster kommt mit der Tastatur nach vorne**, wie bei Mutter (`forward.rs`). Das gilt für Programme ohne Sandbox: Sie haben ohnehin alle
   Rechte der Person. **Das einer App in der Sandbox nur** (31.12.), wenn
   - die App schon vorne ist oder nichts vorne ist,
   - die Person auf die App wartet: Sie hat sie gerade gestartet oder nach ihr verlangt (Dock, Mitteilung, `beize-app` im Terminal), oder die aktive App gab
     ihr ein Token, wie bei einem Link. Eine Taste (auch Alt+F4), ein Klick in ein Fenster oder Menü und der Wechsel zu einer anderen App beenden das Warten; eine
     Frist gibt es nicht. Bis dahin kommen alle ihre Fenster nach vorn, auch erst das Startbild und dann das Hauptfenster. Kommt ein Fenster eines anderen
     Programms nach vorn, ist ihre Zeit um, sobald sie schon einmal vorn war: Was man dann tippt, ist für das andere. Über ein Fenster nach `comes-forward`
     (unten) kommt auch keine, die noch lädt,
   - ihr vorderes Fenster gerade von selbst verschwand, ohne dass die Person es über Beize schloss (Alt+F4, Fensterknopf, Dock): nach dem Anmelden etwa
     kommt das Hauptfenster. Den eigenen Schließen-Knopf einer App erkennt Beize nicht; sie dürfte danach bis zur nächsten Eingabe noch einmal nach vorn,
   - oder ihr Rezept es sagt (`comes-forward`): Das Entsperrfenster von 1Password öffnet sich für ein anderes Programm, ohne Token (oben).

   Sonst geht es dahinter auf, und das Dock zeigt einen blauen Punkt, bis die Person zur App geht; ein Klick darauf führt zu diesem Fenster. Grund:
   Eine App im Hintergrund könnte sonst genau dann ein Fenster öffnen, wenn man ein Passwort tippt oder einfügt.
   Schließt sich das vordere Fenster, folgt ein wartendes erst, wenn kein anderes da ist, und ebenso ein Dialog darüber.
   Ein Fenster, das ein Programm ohne Sandbox zu dem einer App öffnet, zählt zu ihr: Beizes Dateidialog nimmt beim Öffnen deren Fenster mit nach oben, und nach
   dem Schließen hätte es die Tastatur. Das gilt auch, wenn die App ihr Fenster vorher selbst minimiert oder wegnimmt. Ein Menü nimmt die Tastatur nur in der App, die vorn
   ist, auch wenn ein Klick von vorhin es erlaubte.
2. **Ein vorhandenes Fenster braucht ein gültiges Token** (xdg-activation, `activation.rs`):
   - ausgestellt von der aktiven App,
   - mit einer Eingabe, die nicht älter ist als ihr Fokus,
   - nur einmal einlösbar,
   - für eine App in der Sandbox nur, bis die Person weiterarbeitet: Wer nach dem Klick auf einen Link weitertippt, wird nicht unterbrochen.

   **Ein Link ohne Token** zählt wie einer mit, wenn die App vorn ist, die ihn öffnet, und bis die Person weiterarbeitet (1.1.2027). `beize-app`, das ihn
   draußen annimmt, sagt dem Compositor, von welcher App er kommt; die App selbst kann das nicht behaupten. Der Grund ist 1Password (8.12.50, am Paket gelesen): „Sign in on 1Password.com“ öffnet Electron und gibt ein Token mit, eine Adresse in einem Eintrag
   öffnet der eigene Kern der App mit `xdg-open` und gibt keines mit. Auch gleich nachdem das vordere Fenster von selbst verschwand, zählt er, wie dann auch
   ein neues Fenster der App käme: So schließt sich die Schnellsuche, bevor sie öffnet, was man dort wählt.

   **Hält Beize selbst die Tastatur, holt kein Token ein Fenster nach vorn** (1.1.2027, Fund des Prüfers): Eine App könnte sonst, während der Dialog nach
   dem Passwort fragt, ihr Fenster schließen und mit einem Link oder einem aufgehobenen Token vom Start den Rest des Passworts in ein anderes lenken.

   Dasselbe gilt für den Wunsch nach Vollbild. Ohne Token bleibt das Fenster, wo es ist. Ein Token vom Start (Dock, `beize-app`) holt ein Fenster einer App
   aus der Sandbox nur, solange die Person auf sie wartet: Aufheben und später einlösen geht nicht.
3. **Vorne hat immer die Tastatur.** Hält Beize selbst die Tastatur (Menü, Alt+Tab, ein
   Overlay der Shell), öffnet ein neues Fenster hinter dem aktiven, ohne Tastatur, und der
   Compositor meldet das. Ein Fenster steht also nie vorne, während die Tasten an ein anderes
   gehen. Öffnet Beize einen Dialog mit Tastatur, schließt er das offene Menü einer App: Sie läse sonst das Passwort mit.

   **Was Beize hat, gibt nur die Person oder Beize selbst wieder her** (Ausnahme unter „Offen“; 1.1.2027, drei Lücken, beim Durchgehen und vom Prüfer gefunden):
   - Geht das vordere Fenster, während ein Dialog oder ein Menü von Beize die Tastatur hat, wird das nächste nur das aktive. Vorher bekam es die Tastatur für
     einen Augenblick und erfuhr dabei, welche Tasten gerade unten sind; ein Menü von Beize schloss sich sogar.
   - Liegen zwei Dialoge übereinander und der obere geht, hat der darunter wieder die Tastatur, nicht das Fenster (`Overlays` in `layers.rs`). Eine App
     konnte sonst während der Passworteingabe nach dem Mikrofon fragen lassen, die Frage zurückziehen und den Rest lesen.
   - Die Frage nach Mikrofon und Kamera wartet, solange ein Dialog für ein Passwort offen ist. Bis dahin hört und sieht die App nichts.
4. **Ersatzlos entfallen:** `come-forward`, der Zähler „erwartet“ und die cgroup der Clients
   (gebraucht wird sie nur noch, um die Shell zu erkennen).

## Folgen

- `op`, `git push` mit dem SSH-Agenten, die Browser-Erweiterung und die Schnellsuche von
  1Password zeigen ihr Fenster vorne mit der Tastatur. Das ist abgeleitet: Jedes davon ist ein
  neues Fenster. Der Smoke prüft den Mechanismus mit dem Testclient, die echten Fälle prüft
  der Besitzer auf Hardware (1Password ist für die Automatisierung tabu).
- Ein Programm ohne Sandbox kann wie unter GNOME und KDE aus dem Hintergrund mit einem neuen Fenster die Tastatur
  übernehmen. Der Besitzer nimmt das bewusst in Kauf (15.11.).
- **Offen:** Öffnet eine App einen Link, ohne vorn zu sein, bleibt der Browser still dahinter; läuft er schon, ohne Punkt im Dock. Warum, steht im Journal
  („a token does not count“). Ohne Elternfenster kommt der Dateidialog einer App im Hintergrund nach vorn; blind Getipptes nimmt er nicht an.
- **Offen:** Verschwindet der Dialog selbst, während man tippt, geht der Rest an das Fenster dahinter: wenn polkit die Frage zurückzieht, weil der Fragende
  weg ist, oder wenn die Shell abstürzt. Von den Apps in der Sandbox darf nur 1Password polkit fragen, Programme ohne Sandbox dürfen es alle.
- Schutz für Passwortfelder (wie Secure Event Input bei macOS): erst mit dem
  Eingabeprotokoll (text-input), das Beize noch nicht hat.
- Systemauthentifizierung (polkit) bekommt einen eigenen Dialog der Shell, eigenes ADR.
