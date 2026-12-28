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
- **Klick auf die Uhr:** das Verpasste, dieselben Karten frei auf dem Schreibtisch, mehrere derselben App oder Seite als Stapel. Darüber
  „Notifications“, 17 und halbfett, bündig mit dem Rand der Karten, rechts ein kleines rundes Kreuz, das alle entfernt. Verworfen (Besitzer): eine
  Glasfläche um alles, eine große Überschrift, eine Überschrift als Karte (sah aus wie eine Mitteilung), keine Überschrift.
- **Gesperrt** steht dort nur, von welcher App etwas kam. **Nicht stören** ist ein Schalter im Kontrollzentrum: Alles geht still in die Liste,
  auch bei Vollbild. Kein Ton.

### 2. Der Weg

- **`org.freedesktop.Notifications` 1.3 in der Shell**, was Chromium und Electron benutzen. Verworfen: nur das Portal
  (`org.freedesktop.portal.Notification`). Electron geht über libnotify, das es nur in Flatpak und Snap nimmt, und Chromium nimmt es nur, wenn der Dienst fehlt.
- **Beize nennt**, was es kann: `body`, `actions`, `persistence`, `x-kde-origin-name` (Chromium schickt die Adresse der Seite dann getrennt vom
  Text). Kein Markup, keine Bilder: Text ist Text, und die Shell liest keine fremden Bilder. `inline-reply` (Antworten in der Mitteilung;
  Chromium kann es, wenn die Seite es anbietet) kommt mit eigenem Bild.
- **Eine App in der Sandbox** erreicht genau `Notify`, `CloseNotification`, `GetCapabilities` und `GetServerInformation` (`place.rs`). Die Signale
  schickt die Shell nur an die App, von der die Mitteilung kam: Der Vermittler lässt durch, was an sie allein gerichtet ist, und keine andere
  hört mit.

### 3. Was eine App damit nicht kann

- **Sich als andere ausgeben:** Name und Symbol nimmt die Shell nicht aus dem Aufruf, sondern aus der Unit des Absenders
  (`beize-app-bus-<id>@<uid>`, wie das Portal, ADR 0039 §4). Ein Programm ohne Sandbox heißt nach seiner Desktop-Datei; „Beize“ heißt keines.
- **Fremdes schließen oder ersetzen:** Eine Nummer gilt nur für den, der sie bekam.
- **Fluten:** Titel und Text sind begrenzt, Steuer- und unsichtbare Zeichen fallen weg. Je App gibt es höchstens 20 in der Liste, die älteste
  geht; am Schirm stehen höchstens drei zugleich, je App eine.
- **Stehen bleiben:** `urgency` 2 und „nie ablaufen“ gelten nur für Beizes eigene Meldungen; für Apps wären sie Werbung, die nicht geht.
- **Mitlesen lassen:** Titel und Text stehen nie im Journal und nie auf der Platte. Nach dem Abmelden ist die Liste leer.

### 4. Was Beize selbst meldet

Nur, wenn etwas zu tun oder zu wissen ist: eine App, die der volle Speicher beendete; ein Link, den keine App öffnet; ein Update, das seit
Tagen wartet oder nicht startete (ADR 0020); die Firewall lädt nicht; ein Dienst, der sich nicht heilt. Sicherheit bleibt stehen, bis man sie schließt.

## Folgen

- Die Uhr wird ein Knopf der Menüleiste.
- Geprüft wird im Smoke mit einer App in der Sandbox: kommt, geht, bleibt unter dem Zeiger, Knopf und Klick kommen nur bei ihr an, sie kann
  sich nicht umbenennen, gesperrt steht kein Text da.
