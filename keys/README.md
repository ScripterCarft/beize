# Signaturschlüssel

Jede Quelle in `recipes/` muss von ihren Upstream-Maintainern signiert sein.
`bz` prüft die Signatur gegen genau einen Schlüsselbund aus diesem Verzeichnis:
OpenPGP (`<name>.gpg`, mit `gpgv`) oder – für Projekte, die mit Gits SSH-Signaturen
signieren – SSH (`<name>.allowed_signers`, mit `ssh-keygen -Y verify`). Jeder Bund
enthält nur die Schlüssel, die das Projekt tatsächlich signieren
(`gpg --export --export-options export-minimal`).

Prüfen aller Quellen: `./bz verify`

| Schlüsselbund | Signiert von | Fingerprint | Bezogen über |
| --- | --- | --- | --- |
| `acl` | Andreas Grünbacher (signiert attr und acl) | `259B 3792 B3D6 D319 212C C4DC D5BF 9FEB 0313 653A` | keyserver.ubuntu.com |
| `alsa` | ALSA Release Team (Package Signing Key v1; signiert alsa-lib und alsa-ucm-conf) | `F04D F507 37AC 1A88 4C4B 3D71 8380 596D A6E5 9C91` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `at-spi2-core` | Mike Gorse (SUSE) | `276B FDAF B362 12F8 DB09 5E21 4082 3A05 6FD6 D4B3` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys`; signierter Git-Tag |
| `bash` | Chet Ramey | `7C01 35FB 088A AF6C 66C6 50B9 BB58 69F0 64EA 74AB` | GNU-Keyring |
| `binutils` | Nick Clifton | `3A24 BC1E 8FB4 09FA 9F14 3718 13FC EF89 DD9E 3C4F` | GNU-Keyring |
| `bluez` | Marcel Holtmann (BlueZ-Maintainer; signiert das unkomprimierte Archiv von sbc, BlueZ, ell und iwd auf kernel.org) | `E932 D120 BC2A EC44 4E55 8F01 06CA 9F5D 1DCF 2659` | keyserver.ubuntu.com; deckungsgleich mit dem kernel.org-pgpkeys-Repository (`keys/06CA9F5D1DCF2659.asc`) |
| `ca-certificates` | Weder Mozillas `certdata.txt` noch curls PEM-Auszug daraus sind signiert (geprüft 2026-10-09) | Datei per SHA-256 gepinnt, über HTTPS von curl.se, Prüfsumme deckungsgleich mit der veröffentlichten `.sha256` |
| `cairo` | Emmanuele Bassi (GNOME) | `53EF 3DC3 B63E 2899 271B D263 22E8 091E EA11 BBB7` | keyserver.ubuntu.com; deckungsgleich mit dem Konto auf gitlab.gnome.org; signierter Git-Tag |
| `coreutils` | Pádraig Brady | `6C37 DC12 121A 5006 BC1D B804 DF6F D971 3060 37D9` | GNU-Keyring |
| `cryptsetup` | Milan Broz | `2A29 1824 3FDE 4664 8D06 86F9 D9B0 577B D93E 98FC` | kernel.org pgpkeys-Repository |
| `cups` | Zdenek Dohnal (Red Hat, OpenPrinting) | `7082 A0A5 0A2E 9264 0F38 80E0 E452 2DCC 9B24 6FF7` | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org und dem GitHub-Konto; signiert die Release-Archive |
| `curl` | Daniel Stenberg | `27ED EAF2 2F3A BCEB 50DB 9A12 5CC9 08FD B71E 12C2` | keyserver.ubuntu.com; deckungsgleich mit `daniel.haxx.se/mykey.asc` |
| `dbus` | Simon McVittie | `7A07 3AD1 AE69 4FA2 5BFF 62E5 235C 099D 3EB3 3076` | keyserver.ubuntu.com |
| `dbus-broker` | David Rheinsberg | `BE5F BC8C 9C1C 9F60 A4F0 AEAE 7A4F 3A09 EBDE FF26` | keyserver.ubuntu.com |
| `diffutils` | Jim Meyering | `155D 3FC5 00C8 3448 6D1E EA67 7FD9 FCCB 000B EEEE` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `dosfstools` | Andreas Bombe | `2571 4AEC DBFD ACEE 1CE9  5FE7 7F60 2251 6E86 9F64` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `duktape` | duktape signiert weder Archive noch Tags (geprüft 2026-10-11) | Archiv per SHA-256 gepinnt; dasselbe, aus dem Arch Linux baut |
| `e2fsprogs` | Theodore Ts'o | `2B69 B954 DBFE 0879 2881 37C9 F2F9 5956 950D 81A3` | keys.openpgp.org |
| `elfutils` | Aaron Merey (Red Hat) | `6C2B 6315 63B8 D330 578D 3CB4 74FD 3FA2 779E 7073` | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org und Arch Linux' `validpgpkeys` |
| `expat` | Sebastian Pipping | `CB8D E70A 90CF BF6C 3BF5 CC56 9626 2ACF FBD3 AEC6` | keyserver.ubuntu.com |
| `fdk-aac-free` | Der Maintainer (Wim Taymans) veröffentlicht die Fassung für Fedora unsigniert (geprüft 2026-11-29) | Archiv per SHA-256 gepinnt; dasselbe, aus dem Fedora baut (`sources` nennt es per SHA-512) |
| `file` | Christos Zoulas. Der Schlüssel lief am 2026-08-15 ab, die Signatur von 5.48 ist vom 2026-06-07 (gültig). Beim nächsten Release den verlängerten Schlüssel holen | `BE04 995B A8F9 0ED0 C0C1 76C4 7111 2AB1 6CB3 3B3A` | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org und Arch Linux' `validpgpkeys` |
| `findutils` | James Youngman | `0CF4 E8D8 7159 3224 8428 32B8 88DD 9E08 C5DD ACB9` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `fontconfig` | Das Archiv ist unsigniert, der Release-Tag von Akira TAGOH signiert: Jede Datei des Tags ist im Archiv gleich, dazu kommen nur erzeugte (geprüft 2026-12-25) | Archiv per SHA-256 gepinnt |
| `freetype` | Werner Lemberg | `E306 7470 7856 409F F194 8010 BE6C 3AAC 63AD 8E3F` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `fribidi` | Dov Grobgeld | `0AD0 41B2 7CA1 66DD A1FE 3BAE A7B3 409C 0CA4 ED14` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys`; signierter Git-Tag |
| `fuse` | Bernd Schubert (libfuse-Maintainer) | `8A18 BC3D 94FE 0E1D 26F5 AFD7 32F3 69EE 978D 42FC` | keyserver.ubuntu.com; nicht bei seinem GitHub-Konto, darum gegengeprüft (2026-12-28): Das Archiv von 3.18.3 trägt eine gültige signify-Signatur mit dem Schlüssel, der schon in 3.17.1 lag, und ist gleich dem signierten Tag |
| `gawk` | Arnold Robbins | `D196 7C63 7887 1317 7D86 1ED7 DF59 7815 937E C0D2` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `gcc` | Richard Biener | `7F74 F97C 1034 68EE 5D75 0B58 3AB0 0996 FC26 A641` | GNU-Keyring |
| `glib` | Philip Withnall (GNOME) | `923B 7025 EE03 C1C5 9F42 684C F094 2E89 4B2E AFA0` | keyserver.ubuntu.com; signierter Git-Tag (mit Git-EVTag), Unterschlüssel `6DFB 50D0 F26A E9F5 09B0 12CD C5C4 2CFB 2686 37CA`, seit 2.90.2 `0E48 FD29 BACF 7A81 45D2 C51A 5864 7FAF 55AC 01EF` (vom 2026-10-21, vom Hauptschlüssel gebunden); das Submodul gvdb ist über den signierten Baum gepinnt |
| `glibc` | Andreas K. Hüttel | `35B1 7DF5 7525 77CA 0C54 1CEB 94BF DF44 84AD 142F` | keys.openpgp.org (GNU-Keyring enthält eine abgelaufene Fassung) |
| `gmp` | Niels Möller | `343C 2FF0 FBEE 5EC2 EDBE F399 F359 9FF8 28C6 7298` | GNU-Keyring |
| `grep` | Jim Meyering | `155D 3FC5 00C8 3448 6D1E EA67 7FD9 FCCB 000B EEEE` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `gtk` | GTK, Pango, gdk-pixbuf und libepoxy signieren weder Tags noch Archive (geprüft 2026-12-25) | Commit des Release-Tags gepinnt |
| `gzip` | Jim Meyering | `155D 3FC5 00C8 3448 6D1E EA67 7FD9 FCCB 000B EEEE` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `harfbuzz` | Behdad Esfahbod | `2277 650A 4E8B DFE4 B7F6 BE41 9FEE 04E5 D353 1115` (DSA) | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org und Arch Linux' `validpgpkeys`; signierter Git-Tag |
| `hostapd` | Jouni Malinen (hostapd-Maintainer) | `EC4A A0A9 91A5 F246 4582 D52D 2B6E F432 EFC8 95FA` (DSA) | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `intel-microcode` | Intel signiert weder Archive noch Tags oder Commits (geprüft 2026-10-10) | Archiv per SHA-256 gepinnt; jedes Microcode-Update trägt Intels Signatur, die die CPU vor dem Einspielen prüft |
| `inter` | Inter signiert weder Releases noch Tags (geprüft 2026-10-22) | Schriftdatei per SHA-256 gepinnt; vom Release-Tag, byte-gleich mit der im Release-Archiv |
| `iproute2` | Stephen Hemminger | `9F6F C345 B05B E7E7 66B8 3C8F 80A7 7F60 95CD E47E` | keyserver.ubuntu.com; deckungsgleich mit dem pgpkeys-Repository von kernel.org und Arch Linux' `validpgpkeys`; signiert das unkomprimierte Archiv, seit 7.3.0 mit dem Unterschlüssel `110B 8614 708F 62B8 3DD1 9F23 F028 172E C6AE B2B3` (2026-10-14, bis 2028-10-13) |
| `iputils` | Petr Vorel (SUSE) | `2016 FEA4 858B 1C36 B32E 833A C0DE C2EE 72F3 3A5F` | keyserver.ubuntu.com; signiert die Release-Archive und die Tags auf GitHub |
| `jetbrains-mono` | JetBrains signiert weder Releases noch Tags von JetBrains Mono (geprüft 2026-10-22) | Schriftdateien per SHA-256 gepinnt; vom Release-Tag, byte-gleich mit denen im Release-Archiv |
| `json-c` | Upstream signiert weder Release-Archive noch Tags (geprüft 2026-10-07) | Commit des Release-Tags gepinnt; derselbe Tag, aus dem Arch Linux baut |
| `kbd` | Alexey Gladkov | `7F2A 3D07 2981 49A0 793C 9A4E A45A BA54 4CFF D434` | keyserver.ubuntu.com; deckungsgleich mit WKD kernel.org |
| `kmod` | Lucas De Marchi | `EAB3 3C96 9001 3C73 3916 AC83 9BA2 A5A6 30CB EA53` | keyserver.ubuntu.com |
| `less` | Mark Nudelman | `AE27 252B D684 6E7D 6EAE 1DD6 F153 A7C8 3323 5259` (DSA) | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `libarchive` | Martin Matuška (FreeBSD) | `659C 84C0 E23E A1FA 97E0 B58C C040 B508 D63D 2B36` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `libcap` | Andrew G. Morgan | `38A6 4469 8C69 7873 44E9 54CE 29EE 848A E2CC F3F4` | WKD kernel.org |
| `liberation-fonts` | Das Projekt signiert weder Archive noch Tags (geprüft 2026-12-25) | Archiv per SHA-256 gepinnt |
| `libffi` | libffi signiert weder Archive noch Tags (geprüft 2026-10-11) | Archiv per SHA-256 gepinnt; dasselbe, aus dem Arch Linux baut |
| `libinput` | Peter Hutterer (Red Hat; signiert libinput und libevdev). Alter DSA-1024-Schlüssel von 2003 – schwächer als heute üblich, aber der einzige, mit dem Upstream signiert; Arch Linux prüft gegen denselben | `3C2C 43D9 447D 5938 EF45 51EB E23B 7E70 B467 F0BF` (DSA) | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys`; signiert die Archive von libevdev und die Tags von libinput |
| `liblc3` | liblc3 signiert weder Tags (leichtgewichtig) noch Commits und veröffentlicht keine eigenen Archive (geprüft 2026-11-29) | Commit des Release-Tags gepinnt; derselbe Tag, aus dem Arch Linux baut |
| `libnl` | Thomas Haller. Der Schlüssel lief am 2026-06-11 ab, die Signatur von 3.12.0 ist vom 2025-12-04 (gültig). Beim nächsten Release den verlängerten Schlüssel holen | `67DA 3FAE BAE2 76BA 58FC 6CE3 14F1 8A98 993A ECD5` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `libpng` | Cosmin Truta | `1FED 507E 3236 B4A6 E53E 922B B292 C648 43FF 5BCF` | Arch Linux' Paketrepository (Schlüsselserver haben ihn nicht); deckungsgleich mit Arch Linux' `validpgpkeys`; signierter Git-Tag |
| `libseccomp` | Tom Hromatka (Oracle) | `47A6 8FCE 37C7 D702 4FD6 5E11 356C E62C 2B52 4099` | keyserver.ubuntu.com; Maintainer laut `SECURITY.md` des Projekts |
| `libsndfile` | David Seifert (Gentoo), signiert mit dem Unterschlüssel `B8D5 315D A000 72C0 A860 889F CE36 E117 202E 3842` | `31D9 5CAB 6D80 D262 244A 1750 A476 20E8 01E4 7E95` | keys.gentoo.org (keyserver.ubuntu.com hat eine 2022 abgelaufene Fassung; diese gilt bis 2029-01-01); deckungsgleich mit Arch Linux' `validpgpkeys` |
| `libxcb` | Matt Turner (X.Org; signiert xcb-proto, libxcb und pixman) | `3BB6 39E5 6F86 1FA2 E865 0569 0FDD 682D 974C A72A` | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org und Arch Linux' `validpgpkeys` |
| `libxcrypt` | Björn Esser | `678C E3FE E430 3115 96DB 8C16 F52E 9800 7594 C21D` | keyserver.ubuntu.com; deckungsgleich mit `libxcrypt-gpgkey.asc` im Release |
| `libx11` | Alan Coopersmith (X.Org; signiert libX11, xorgproto und die übrigen libX-Bibliotheken) | `3AB2 8523 2C46 AE43 D8E1 92F4 DAB0 F78E A6E7 E2D2` | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `libxkbcommon` | Upstream signiert weder Tags noch Commits und veröffentlicht keine signierten Archive (geprüft 2026-10-11) | Commit des Release-Tags gepinnt; derselbe Tag, aus dem Arch Linux baut |
| `libxml2` | Daniel Garcia Moreno (SUSE) | `BB3F D16B 22C3 4193 BCFC 66EA 60B3 3F85 ECD8 D532` | keyserver.ubuntu.com; deckungsgleich mit dem GitHub-Konto; signierter Git-Tag |
| `linux` | Greg Kroah-Hartman | `647F 2865 4894 E3BD 4571 99BE 38DB BDC8 6092 693E` | WKD kernel.org |
| `linux-firmware` | Josh Boyer | `4CDE 8575 E547 BF83 5FE1 5807 A31B 6BD7 2486 CFD6` | keyserver.ubuntu.com |
| `linux-pam` | Dmitry V. Levin | `7BEC FE3A F7B2 80BB 52FF 77F1 04BA 4521 C996 DDE1` | keyserver.ubuntu.com; signiert mit Unterschlüssel `FB3D CD19 FF87 4735 E4F6 1CE6 4E9F E852 2F16 0EC2` |
| `llvm` | Die gültigen Release-Manager aus `releases.llvm.org/release-keys.asc`; 23.1.3 signiert Tobias Hieta | `D574 BD5D 1D0E 9889 5E3B F900 44F2 485E 45D5 9042` (Hieta); dazu Hans Wennborg, Omair Javaid, Cullen Rhodes, Douglas Yung | releases.llvm.org über HTTPS; Hieta deckungsgleich mit keyserver.ubuntu.com |
| `lua` | lua.org signiert keine Releases (geprüft 2026-11-29) | Archiv per SHA-256 gepinnt, die Prüfsumme, die lua.org über HTTPS daneben veröffentlicht; dasselbe, aus dem Arch Linux baut |
| `lvm2` | Marian Csontos | `D501 A478 440A E2FD 130A 1BE8 B911 2431 E509 039F` | keys.openpgp.org |
| `mesa` | Eric Engestrom (Release-Manager); seit 26.3 Dylan Baker (Release-Manager laut `docs/release-calendar.csv` des Projekts) | `5755 1DE1 5B96 8F63 41C2 48F6 8D8E 31AF C324 28A6`, `71C4 B756 20BC 7570 8B4B DB25 4C95 FAAB 3EB0 73EC` | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org; Dylan Bakers Ankündigung von 26.3.1 (mesa-announce) nennt dieselbe SHA-256; die Rust-Crates für NVK pinnt Mesas signiertes Archiv mit SHA-256 (`subprojects/*.wrap`) |
| `mpc` | Andreas Enge | `AD17 A21E F8AE D8F1 CC02 DBD9 F7D5 C9BF 765C 61E3` | GNU-Keyring |
| `mpfr` | Vincent Lefèvre | `A534 BE3F 83E2 41D9 1828 0AEB 5831 D11A 0D4D B02A` | GNU-Keyring |
| `mtdev` | mtdev signiert weder Archive noch Tags (geprüft 2026-10-21) | Archiv per SHA-256 gepinnt; dasselbe, aus dem Arch Linux baut |
| `nano` | Benno Schulenberg | `168E 6F42 97BF D7A7 9AFD 4496 514B BE2E B8E1 961F` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `ncurses` | Thomas E. Dickey | `1988 2D92 DDA4 C400 C22C 0D56 CC2A F447 2167 BE03` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `noto` | Noto (noto-fonts, noto-sans-cjk, noto-color-emoji) signiert weder Releases noch Tags (geprüft 2026-12-25) | Schriftdateien per SHA-256 gepinnt, vom Release-Tag |
| `nss` | Mozilla veröffentlicht für NSS und NSPR Prüfsummen, keine Signatur (geprüft 2026-12-25) | Archiv per SHA-256 gepinnt, über HTTPS von ftp.mozilla.org |
| `ntpd-rs` | David Venhoek (Tweede golf), SSH | `SHA256:xQQw30dT1YTuj8KC9IC7tJ9pGtcKOReK54ClMRIEABc` (RSA) | GitHub-Signaturschlüssel des Maintainers (seit 2023, Hardware-Token); signiert die Release-Commits, die Tags sind leichtgewichtig |
| `netfilter` | Netfilter Core Team (signiert libmnl, libnftnl und nftables). Der ältere Schlüssel lief am 2024-10-13 ab, die Signatur von libmnl 1.0.5 ist vom 2022-04-05 (gültig) | `8C5F 7146 A175 7A65 E242 2A94 D70D 1A66 6ACF 2B21` (seit 2024), `37D9 64AC C049 81C7 5500 FB9B D55D 978A 8A14 20E4` (libmnl) | keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` |
| `openssl` | OpenSSL | `C46E D3F2 CBEF DA1F DAAD A442 64ED 7B1D CCE7 1CB2` | openssl-library.org/source/pubkeys.asc |
| `pcre2` | Nicholas Wilson | `A955 3620 4A3B B489 7152 3128 2A98 E77E B6F2 4CA8` | keyserver.ubuntu.com; deckungsgleich mit `SECURITY.md` des Projekts; signiert mit Unterschlüssel `BACF 71F1 0404 D576 1C09 D392 021D E40B FB63 B406` |
| `pipewire` | PipeWire signiert weder Tags (leichtgewichtig) noch Commits und veröffentlicht keine eigenen Archive (PipeWire, WirePlumber; geprüft 2026-11-29) | Commit des Release-Tags gepinnt; derselbe Tag, aus dem Arch Linux baut |
| `polkit` | polkit signiert weder Tags (leichtgewichtig) noch Commits und veröffentlicht keine eigenen Archive (geprüft 2026-10-11) | Commit des Release-Tags gepinnt |
| `procps-ng` | Craig Small | `5D2F B320 B825 D939 04D2 0519 3938 F96B DF50 FEA5` | keys.openpgp.org (keyserver.ubuntu.com hat eine Fassung, die 2026-10-17 abläuft; diese gilt bis 2028-09-16); deckungsgleich mit Arch Linux' `validpgpkeys`; signiert mit Unterschlüssel `5D3D F0F5 38B3 27C0 AA7A 77A2 0221 66C0 FF3C 84E3` |
| `pulseaudio` | Arun Raghavan (asymptotic.io; PulseAudio-Maintainer) | `52DF A7B8 BAC7 4687 C8A8 8EF4 8165 E3D1 987E 2132` | keyserver.ubuntu.com; signiert die Release-Tags (17.0), die Archive nicht |
| `rtkit` | Arun Raghavan (arunraghavan.net; rtkit liegt seit 0.14 bei PipeWire auf freedesktop.org) | `F18E E40C F34E EB0E 589C F23C 9CF2 A592 D0F9 DDCC` | keyserver.ubuntu.com; signiert die Release-Tags, so prüft auch Arch Linux (`?signed`) |
| `seatd` | seatd signiert weder Tags noch Archive (geprüft 2026-10-21) | Commit des Release-Tags gepinnt; derselbe Tag, aus dem Arch Linux baut |
| `sequoia-sqv` | Neal H. Walfield (Sequoia PGP) | `8F17 7771 18A3 3DDA 9BA4 8E62 AACB 3243 6300 52D9` | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org; signierter Git-Tag |
| `sed` | Jim Meyering | `155D 3FC5 00C8 3448 6D1E EA67 7FD9 FCCB 000B EEEE` | keyserver.ubuntu.com; deckungsgleich mit dem GNU-Keyring |
| `sqlite` | sqlite.org veröffentlicht Prüfsummen, keine Signatur (geprüft 2026-12-25) | Archiv per SHA-256 gepinnt, über HTTPS von sqlite.org |
| `systemd` | Luca Boccassi | `AC24 AAC7 DDC4 20F1 8ECA 6B91 286B F7EF CD77 241E` | keyserver.ubuntu.com, signierter Git-Tag |
| `tpm2-tss` | Andreas Fuchs (Infineon); seit 4.2.1 Moritz Buhl (Infineon); seit 4.2.3 Jürgen Repp | `D533 275B 0123 D0A6 79F5  1FF4 8F4F 9A45 D7FF EE74`, `DF46 9492 95D2 AA0F 3479 BF4A 965B 305B 2BFA B54E`, `7A8F 470D A9C8 B2CA CED1  DBAA F1B1 52D9 441A 2563` | keys.openpgp.org (Adresse bestätigt); deckungsgleich mit `MAINTAINERS.md` im Release und dem GitHub-Konto des Maintainers; Moritz Buhl dort seit dem 2026-10-27, übernommen von Jürgen Repp; Jürgen Repp dort seit dem 2024-03-21 (sein Commit b5248f87), Schlüssel von 2024 |
| `tzdata` | Paul Eggert | `7E37 92A9 D8AC F7D6 33BC 1588 ED97 E90E 62AA 7E34` | keys.openpgp.org; derselbe Schlüssel steht (abgelaufen) im GNU-Keyring |
| `util-linux` | Karel Zak | `B0C6 4D14 301C C6EF AEDF 60E4 E4B7 1D5E EC39 C284` | keyserver.ubuntu.com |
| `vulkan` | Khronos signiert weder Tags noch Commits und veröffentlicht keine signierten Archive (Vulkan-Headers, Vulkan-Loader; geprüft 2026-10-17) | Commit des Release-Tags gepinnt; derselbe Tag, aus dem Arch Linux baut |
| `wayland` | Simon Ser (signiert wayland, wayland-protocols und libdrm); Daniel Stone (wayland-protocols seit 1.50) | `34FF 9526 CFEF 0E97 A340 E2E4 0FDE 7BE0 E88F 5E48`, `A66D 805F 7C93 29B4 C5D8 2767 CCC4 F07F AC64 1EFF` | Simon Ser: keys.openpgp.org (keyserver.ubuntu.com hat eine 2025 abgelaufene Fassung; diese gilt bis 2027-04-12). Daniel Stone: keyserver.ubuntu.com; deckungsgleich mit Arch Linux' `validpgpkeys` für wayland-protocols, Autor des GitLab-Releases 1.50 |
| `wireless-regdb` | Chen-Yu Tsai (signiert das unkomprimierte Archiv mit dem Unterschlüssel `DA73 759B F861 9E48 4E5A 3B47 389A 5421 9C0F 2430`) | `B3F2 469D 78D7 8BD0 9D36 6F37 C940 35C2 1B4F 2AEB` | kernel.org pgpkeys-Repository; deckungsgleich mit keyserver.ubuntu.com |
| `xkeyboard-config` | Sergey Udaltsov | `FFB4 CCD2 75AA A422 F5F9 808E 0661 D98F C933 A145` | keyserver.ubuntu.com |
| `xorg` | Alan Coopersmith (Oracle, X.Org; signiert libXau und xtrans) | `4A19 3C06 D35E 7C67 0FA4 EF0B A2FB 9E08 1F2D 130E` (DSA) | keyserver.ubuntu.com; deckungsgleich mit keys.openpgp.org und Arch Linux' `validpgpkeys` |
| `xz` | Lasse Collin | `3690 C240 CE51 B467 0D30 AD1C 38EE 757D 6918 4620` | keyserver.ubuntu.com; deckungsgleich mit `tukaani.org/misc/lasse_collin_pubkey.txt` |
| `zlib` | Mark Adler | `5ED4 6A67 21D3 6558 7791 E2AA 783F CD8E 58BC AFBA` (DSA) | keyserver.ubuntu.com; signiert die Archive auf zlib.net |
| `zstd` | Zstandard Release Signing Key | `4EF4 AC63 455F C9F4 545D 9B7D EF8F E995 28B5 2FFD` (DSA) | keyserver.ubuntu.com; signiert die Release-Archive auf GitHub |

Eine solche Ausnahme muss im Rezept mit `unsigned = "<Grund>"` stehen; `bz verify`
listet sie jedes Mal auf. Sobald Upstream signiert, wird umgestellt.

## Schlüssel ändern

Ein neuer oder geänderter Schlüssel ist eine Vertrauensentscheidung und gehört
in einen eigenen Commit, mit Herkunft und Fingerprint in dieser Tabelle.
`bz` prüft alle Quellen eines Schlüsselbunds automatisch neu, sobald er sich ändert.
