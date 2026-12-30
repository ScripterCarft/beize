# 0040 – Mitteilungen: Apps liefern Text und Knöpfe, die Shell zeigt sie

Status: Angenommen · 2026-12-28 (Besitzer, auf Bildern)

## Kontext

Apps und Beize selbst sagen heute nichts, wenn etwas geschieht: Brave und 1Password erreichen keinen Dienst dafür, und eine App, die der
volle Speicher beendet (ADR 0038), verschwindet wortlos.

| System | Kommt eine | Verpasstes | Gesperrt |
|---|---|---|---|
| macOS 26 | oben rechts, ~5 s, Knöpfe unter dem Zeiger | Klick auf die Uhr, nach App gestapelt | Inhalt erst entsperrt |
| Windows 11 | unten rechts, ~5 s | Klick auf die Uhr | wählbar |
| GNOME | oben in der Mitte | Klick auf die Uhr | nur die App |

## Entscheidung

### 1. Aussehen

- **Kommt eine**, liegt sie oben rechts unter der Uhr: dichtes Glas (ADR 0033), 360 breit, Ecken 28, Symbol der App 38, Titel halbfett, bis
  zwei Zeilen Text, die Zeit; bei Webseiten klein die Adresse. Nach 5 s geht sie. Unter dem Zeiger bleibt sie, und ein Kreuz an der Ecke
  oben links und die Knöpfe der App erscheinen. Ein Klick öffnet, was sie meint.
- **Klick auf die Uhr:** das Verpasste, dieselben Karten frei auf dem Schreibtisch (`sheet.rs`). Mehrere derselben App oder Seite liegen hinter einem
  **Deckblatt** mit ihrem Namen und „8 Notifications“, wie gesperrt. Ein Klick darauf nimmt es weg, sie gleiten dahinter hervor und liegen
  einzeln; der zweite Klick eines Doppelklicks öffnet nicht gleich eine. Mehrere dürfen offen sein. Schließt und öffnet man die Liste, ist das
  Deckblatt wieder da. Über den offenen steht ihr Kopf (macOS 26): der Name, rechts „Show Less“ und ein Kreuz; unter dem Zeiger wird daraus
  „Clear All“, und von „Show Less“ bleibt der Pfeil. „Show Less“ schiebt sie wieder hinter das Deckblatt. Das Kreuz daran heißt „Clear All“ und nimmt alle dahinter. Die Zeit steht nur an einzelnen: „now“, „4 min“, „2 h“, dann
  „Yesterday, 21:10“, „Sun 17:30“, nach einer Woche mit Datum. Verworfen (Besitzer 29.12.): Überschriften zwischen den Karten, „Earlier“,
  „2 more“ auf der obersten Karte.
- **Die Knöpfe der App** erscheinen auch in der Liste unter dem Zeiger. Sie schieben die Karten darunter nach unten, ihr Platz ist unten
  freigehalten; beim Scrollen geht nichts auf, und unter einem ruhenden Zeiger auch nicht.
- **Scrollen:** Die Liste ist so hoch, wie der Bildschirm Platz hat (`Popup::ROOM`: der Compositor kürzt das Popup). Was nicht passt, wartet
  schmaler unter der letzten ganzen Karte und gleitet hoch, wie gesperrt (eine Rechnung für beide, `card::Column`). Gerechnet wird in Punkten,
  so läuft es gleichmäßig, wie hoch die Karten auch sind. Eine Raste ist eine Karte, mehrere Rasten eine Bewegung. Am Touchpad folgt die Liste
  den Fingern, läuft danach aus, ruht mit einer ganzen Karte oben und gibt am Ende etwas nach. Mit 200 langen Mitteilungen kostet ein Bild im
  Mittel 0,35 ms CPU; der Text wird gekürzt, wenn eine kommt, nicht wenn die Liste aufgeht (sonst 58 ms).
- **Über der Liste** steht „Notifications“, weiß, 18 und halbfett, bündig mit dem Rand der Karten, rechts ein kleines rundes Kreuz, das alle entfernt (Besitzer, nach macOS 26).
  Damit Weiß auch vor einem weißen Fenster hält, hat sie einen eigenen weichen Schatten, der erst 2 px neben den Buchstaben beginnt (näher wirkten sie unscharf, 0.5.168); dahinter ist es kaum dunkler (ADR 0033 §6). Die Karten
  kommen beim Öffnen nacheinander von der Uhr herunter. Verworfen (Besitzer): eine
  Glasfläche um alles, eine große Überschrift, ein heller Schein, eine Kapsel aus Glas um das Wort, eine Überschrift als Karte (sah aus wie eine Mitteilung), keine Überschrift.
- **Nicht stören** ist ein Schalter im Kontrollzentrum; Alt und ein Klick auf die Uhr schalten es auch (macOS). Alles geht still in die Liste, hinter ein
  Deckblatt mit Mond, „While in Do Not Disturb“, den Namen der Apps und der Zahl, auch wenn es nur eine ist (iOS). Ausgeschaltet ist es sofort weg, und
  die Mitteilungen liegen bei ihrer App (Besitzer 29.12.). Solange es an ist, steht ein Mond in der Menüleiste. Bei Vollbild geht ebenfalls alles
  still in die Liste. Kein Ton. Die Leiste hat keine Tastatur, darum sagt der Compositor, dass Alt gehalten ist (`beize_shell_v1.alt_press`).
- **Antworten:** Bietet die App oder Seite es an, macht „Reply“ aus den Knöpfen ein Textfeld, oben rechts wie in der Liste. Enter schickt, Escape
  bricht ab (in der Liste schließt erst das zweite sie). Solange geschrieben wird, geht die Mitteilung nicht weg, und keine andere derselben App
  nimmt ihren Platz. Die Karten oben rechts nehmen die Tastatur nur dafür (`App::take_keyboard`), danach hat sie wieder das Fenster. Höchstens
  512 Byte, so viel fasst jedes Textfeld von Beize.
- **Gesperrt** steht unter der Uhr je App eine Karte wie in der Liste, mit Symbol und Name, statt des Textes nur „Notification“ oder „3
  Notifications“, wie macOS mit ausgeblendeter Vorschau (Besitzer 28.12.; vorher nur eine Zeile). Höchstens vier
  ganz, die nächsten warten schmaler darunter; das Rad oder zwei Finger holen sie hoch, die ersten verblassen vor der Uhr (Besitzer, nach iOS); keine läuft dabei ab, sie erscheinen nach dem Entsperren.
  Ein Klick auf eine Karte bringt das Passwortfeld, auf ihr steht „Unlock to open“, und entsperrt öffnet sich diese Mitteilung; bei mehreren die Liste mit
  dem Stapel der App (Besitzer 29.12., nach iOS). Die Liste kommt auch, wenn ein Klick der App nichts sagt oder die Mitteilung von Beize ist:
  Gelesen hat sie noch niemand. Escape, Schlaf und ein Bildschirm, der ausgeht, vergessen den Wunsch. Shell,
  Compositor und Sperre sagen es sich über `beize_shell_v1`, das keine App sieht.

### 2. Der Weg

- **`org.freedesktop.Notifications` 1.3 in der Shell**, was Chromium und Electron benutzen. Verworfen: nur das Portal
  (`org.freedesktop.portal.Notification`). Electron geht über libnotify, das es nur in Flatpak und Snap nimmt, und Chromium nimmt es nur, wenn der Dienst fehlt.
- **Beize nennt**, was es kann: `body`, `actions`, `inline-reply`, `persistence`, `x-kde-origin-name` (Chromium schickt die Adresse der Seite dann getrennt vom
  Text). Kein Markup, keine Bilder: Text ist Text, und die Shell liest keine fremden Bilder. `inline-reply` ist KDEs Weg, den
  Chromium nimmt (`notification_platform_bridge_linux.cc`): ein Knopf mit diesem Schlüssel, der Hinweis `x-kde-reply-placeholder-text` für das leere
  Feld, und als Antwort das Signal `NotificationReplied` mit Nummer und Text.
- **Eine App in der Sandbox** erreicht genau `Notify`, `CloseNotification`, `GetCapabilities` und `GetServerInformation` (`place.rs`). Die Signale
  schickt die Shell nur an die App, von der die Mitteilung kam: Der Vermittler lässt durch, was an sie allein gerichtet ist, und keine andere
  hört mit.

### 3. Was eine App damit nicht kann

- **Sich als andere ausgeben:** Name und Symbol nimmt die Shell nicht aus dem Aufruf, sondern aus der Unit des Absenders
  (`beize-app-bus-<id>@<uid>`, wie das Portal, ADR 0039 §4). Ein Programm ohne Sandbox heißt nach seiner Desktop-Datei; „Beize“ heißt keines.
- **Fremdes schließen oder ersetzen:** Eine Nummer gilt nur für den, der sie bekam.
- **Knöpfe häufen:** höchstens zwei je Mitteilung; Chromiums eigener („Settings“) fällt weg, er führt zu einer Seite in Brave.
- **Fluten:** Titel und Text sind begrenzt, Steuer- und unsichtbare Zeichen fallen weg. Je App gibt es höchstens 20 in der Liste, die älteste
  geht, aber nie eine von Beize; am Schirm stehen höchstens drei zugleich, je App eine.
- **Stehen bleiben:** `urgency` 2 und „nie ablaufen“ gelten nur für Beizes eigene Meldungen; für Apps wären sie Werbung, die nicht geht.
- **Mitlesen lassen:** Titel und Text stehen nie im Journal und nie auf der Platte. Nach dem Abmelden ist die Liste leer.

### 4. Was Beize selbst meldet

Nur, wenn etwas zu tun oder zu wissen ist: eine App, die der volle Speicher beendete; ein Link, den keine App öffnet; ein Update, das seit
Tagen wartet oder nicht startete (ADR 0020); einmal nach dem Neustart mit einer neueren Version „Beize was updated“ (ein Klick öffnet „About
Beize“; die Shell merkt sich je Benutzer die letzte Version, beim ersten Anmelden sagt sie nichts); die Firewall lädt nicht; später ein Dienst, der sich nicht heilt.
Sicherheit bleibt stehen, bis man sie schließt; öffnet sich an ihrer Stelle die Liste oder das Kontrollzentrum, kommt sie danach wieder. Dass ein Link ins Leere führt, sagt `beize-app` für die App, die ihn öffnen wollte, ohne die Adresse zu nennen.

## Folgen

- Die Uhr wird ein Knopf der Menüleiste.
- Geprüft wird im Smoke mit einer App in der Sandbox: kommt, geht, bleibt unter dem Zeiger, Knopf, Klick und Antwort kommen nur bei ihr an, sie kann
  sich nicht umbenennen, gesperrt steht kein Text da.
