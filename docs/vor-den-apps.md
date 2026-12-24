# Auftrag: alles Offene, was vor den Apps sinnvoll ist

Übergabe an einen eigenen Chat (24.12.2026). Der Besitzer schreibt nur: „Vor den Apps. Lies CLAUDE.md, docs/STATUS.md und
docs/vor-den-apps.md.“ Die Datei geht, wenn alles erledigt oder in STATUS eingeordnet ist.

**Ziel (Besitzer, 24.12.):** Die offenen Punkte, auch Sicherheit, Passwort und CI, gesammelt abarbeiten, bevor Apps kommen
(STATUS 4). Ein paar Agenten sehen sie an, der Chat setzt um. Das ist zugleich die „Große Schlussprüfung“ (STATUS 3).

## Ablauf

1. **Agenten lesen, ohne zu ändern**, je einer für A, B, C und D. Zu jedem Punkt: Gibt es ihn noch (Quelltext, Journal)? Ursache mit
   Datei und Zeile, wie andere es lösen, kleinste richtige Lösung, Risiko, wie man sie prüft. Dazu, was in ihrem Gebiet sonst auffällt.
   „Mit Absicht so“ entlastet nicht (Besitzer 23.12.). Jeden Fund prüft der Chat am Quelltext nach.
2. **Ein Plan** für den Besitzer: was gebaut wird, in welcher Reihenfolge, was bleibt und warum, und seine Entscheidungen (unten)
   gesammelt in einer Frage.
3. **Bauen**, ein Thema je Commit, A zuerst. Neue Architektur mit ADR. Danach prüft ein Agent gegen.
4. **Tests nur, wo sie dauerhaft etwas sichern.** Was sich mit einmal Ansehen klärt, wird einmal angesehen (Besitzer 24.12.).
   Der Testlauf soll nicht wieder langsamer werden.
5. Am Ende **ein** Messbau für alles, was nur der PC zeigt. Er kommt über den neuen Updater.

Einzelheiten zu den Punkten stehen in STATUS und in den Issues; hier steht nur, was dazugehört.

## A. Sicherheit

- **Lücke bei der Anmeldung:** Startet die Sitzung, während der Rechner einschläft, ist sie nach dem Aufwachen offen. Zuerst.
- **Neues Passwort mit dem Recovery-Key** (ADR 0036 §8): Heute sperrt ein vergessenes Passwort aus.
- **`beize-login`** ruft systemd und logind synchron auf (bis 25 s); ein hängendes PAM-Modul endet erst nach 120 s.
- **Ältere signierte Version:** Jedes ältere signierte UKI öffnet das TPM (#15, Teil 3). Teil 1 ist mit den Updates erledigt, Teil 2 einordnen.
- **Stromausfall beim Ersetzen des Bootloaders** (ADR 0020, „Offen“): eigenes Szenario.
- **Verity-Fehler im Betrieb** (#18) · TPM: `TPM2_HMAC`, „NV index space is exhausted“ in jedem Start (#16).
- **nftables und die Frage der Firewall** (#35, ADR): Apps öffnen Ports.
- **libsndfile 1.2.2**, zwei Lücken: ab der ersten App erreichbar. Härtung von rtkit, pipewire, pipewire-pulse und wireplumber.

## B. CI und Testsystem

- **Zeitgrenze beim Start, Daten liegen vor** (ausgewertet am 24.12.: 252 Starts aus 45 Läufen, Systemteil, Grenze 4,0 s):

  | CPU des Runners | Starts | Mitte | längster | über 4 s |
  |---|---|---|---|---|
  | EPYC 7763 | 77 | 3,68 | 4,63 | 12 |
  | EPYC 9V74 | 58 | 3,25 | 3,97 | 0 |
  | EPYC 9V45 | 38 | 2,92 | 3,99 | 0 |
  | Xeon 6975P-C | 36 | 2,80 | 3,65 | 0 |
  | Xeon 8573C | 31 | 3,21 | 3,29 | 0 |
  | andere Xeons | 12 | – | 3,33 | 0 |

  Rot wird also nur das älteste Modell. Die Grenze stammt von Mitte Oktober, als dieser Teil dort 2,3 bis 2,6 s brauchte; seitdem kam der
  Desktop mit Greeter dazu. Also erst klären, was die Sekunde kostet und ob sie nötig ist, dann die Grenze neu begründen. Lokal
  blieb die Zeit durch die Updates gleich (2,03 bis 2,16 s davor, 2,03 bis 2,10 s danach).
- **Seltene rote Tests:** Lautstärke-Anzeige bleibt aus; `lost_key` bei Bluetooth (Beize braucht eine eigene Frist, sonst steht dort für immer
  „Pairing…“); der Greeter kam 60 s nicht; #10.
- **Testlücken und „Später am Testsystem“** aus STATUS, dazu „Greeter sichtbar → Tastatur nutzbar“ messen.
- **Issues #4, #5, #22, #39, #41** beheben, begründet schließen oder einordnen.

## C. Was Apps brauchen

- **BTF im Kernel** (#14), **zram und systemd-oomd** (#34, ADR): Ohne beides nimmt eine App mit zu viel Speicher den Desktop mit.
- **Warten auf die Shell** als Konzept statt 10 s (#40), Popups während des Trichters, Auswahl zwischen mehreren Admins im Anmeldedialog.
- **Eigener Eintrag „Beize“ im BIOS** (Besitzer 20.12.) · schlankeres Image.
- **exFAT-Sticks** prüft niemand; Einhängen von Sticks.

## D. Hänger, Ruckler, Last

- **Ganz Beize nach Code durchsuchen, der Hänger, Ruckler oder späte Geräte verursacht** (Besitzer 23.12., freigegeben).
- Die Funde am Compositor vom 23.12.: Abdeckung von Greeter und Sperre, Szene je Mausbewegung, Helligkeit schon beim Start.
- Schneller Start (STATUS 1.5) und was aus `docs/berichte/last-ganz.md` offen ist.
- Flackern beim Abmelde-Dialog: Ursache offen.

## Entscheidet der Besitzer

- Firewall: Was darf von außen herein (Vorschlag mit Vorbild macOS, Windows, Fedora)?
- Schutz gegen ältere Versionen: Er kann das Zurückgehen einschränken.
- Was sonst Verhalten ändert, das er abgenommen hat.

## Gehört nicht dazu

Apps selbst mit Schlüsselbund und Portalen (STATUS 4), Mitteilungen (5), AirDrop (6), Facelift und die Gestaltung des Greeters (7),
„(Basis)“ ohne Recovery-Key, Firmware-Updates und Recovery-Key im Onboarding (#38, #36, #19: M4), WPA-Enterprise, Upstream (`docs/upstream.md`).
