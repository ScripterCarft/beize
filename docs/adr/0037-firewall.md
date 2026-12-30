# 0037 – Firewall: von außen kommt nur herein, wonach gefragt wurde

Status: Angenommen · 2026-12-25 (Besitzer: „alles wie vorgeschlagen“)

## Kontext

Beize selbst lauscht auf keinem Port nach außen. Mit den Apps ändert sich das: Spiele, Entwicklungsserver,
Spotify Connect und Container öffnen welche, oft für alle Netze und ohne dass man es sieht. Im eigenen WLAN zu Hause
stört das wenig, im Hotel oder am Hotspot kann jeder daneben hinein. networkd meldete außerdem in jedem Start, dass
nftables fehlt (#35).

So machen es andere:

| System | Von außen | Frage an den Nutzer |
|---|---|---|
| Windows | zu; Ping im öffentlichen Netz zu | ja, je Programm beim ersten Lauschen |
| macOS | offen, einschaltbar; dann je App | ja, je App |
| Fedora Workstation | Ports ab 1025 offen | nein |
| Ubuntu | offen, `ufw` aus | nein |

## Entscheidung

1. **Eingehend zu, ausgehend offen.** Herein kommen: Antworten (`ct state established,related`), der Rechner selbst
   (`lo`), was ein Netz zum Funktionieren braucht (ICMP-Fehler, IPv6-Nachbarn und -Router, Gruppen, DHCP) und Ping.
   Alles andere wird ohne Antwort verworfen.
2. **nftables, eine eigene Tabelle** `inet beize` aus `/usr/lib/beize/firewall.nft`, geladen von
   `beize-firewall.service` vor `network-pre.target` in einem Schritt. Container (netavark, Docker) und VPNs legen eigene
   Tabellen an; Beize fasst sie nicht an. Kein Dienst läuft dafür, und kein firewalld: Es gibt wenige feste Regeln, keine Zonen.
3. **Weitergeleitet wird nur für Apps** (30.12., ADR 0039 §3): aus ihrem eigenen Netz ins Internet, mit der Adresse des Rechners. Abgelehnt werden
   private Netze, das Netz, in dem der Rechner selbst ist, auch wenn dessen Adressen öffentlich sind (IPv4 trägt networkd ein, `NFTSet=`; bei IPv6 zählt, ob
   ein Router dazwischen liegt), und andere Apps. Was unter fremder Adresse kommt, wird vor allem anderen verworfen: Eine Antwort auf Gefälschtes sähe
   sonst erlaubt aus. Auf dem Rechner selbst erreichen Apps nur `beize-app-names`. Fremde Tabellen kommen an der Kette nicht vorbei, darum braucht
   Docker hier eine eigene Regel, mit seinem ADR.
4. **Gelingt das Laden nicht**, gilt der Start nicht als gut (`beize-boot-health`), wie bei jedem Dienst.

## Folgen

- Was von sich aus gefunden werden will, geht vorerst nicht: mDNS (Drucker, AirDrop-Ersatz, #19 ff.), Dateifreigabe,
  Spotify Connect vom Handy, ein Spielserver für Freunde. Dazu kommt mit den Apps eine Frage je App wie bei Windows
  und macOS; bis dahin öffnet man selbst: `run0 nft insert rule inet beize input tcp dport 25565 accept` (bis zum
  Neustart).
- Antworten auf Multicast-Fragen (mDNS) erkennt der Kernel nicht als Antwort; das gehört in den ADR, der mDNS bringt.
- Neu im Image: `nft` (mit libmnl und libnftnl darin).
- `nf_tables` ist damit für jedes Programm erreichbar, das sich einen eigenen User-Namespace anlegt (`USER_NS`), und dort fand man
  immer wieder Kernel-Lücken. Eine Sperre nähme Containern ohne root ihr Netz; der App-ADR entscheidet, wer Namespaces anlegen darf.

## Verworfen

- **firewalld:** Python, ein Dienst, Zonen, die niemand pflegt; gebraucht werden wenige feste Regeln.
- **systemds `IPAddressDeny=` je Dienst:** gilt je Unit, nicht für den Rechner; Apps in `app.slice` träfe es auch bei
  Antworten, denn es kennt keine Verbindungen.
- **Offen lassen wie Ubuntu:** Dann hängt die Sicherheit an jeder einzelnen App.
