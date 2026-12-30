# Aufbau und Regeln für Rezepte und Code

## Vom Start bis zum Desktop

```
Firmware (Secure Boot; PK/KEK/db von Beize + Microsoft im Profil „mit Windows“, ADR 0010)
  └─ systemd-boot (signiert, SBAT „beize“)
       └─ UKI beize_<ver>+3.efi = Kernel + initrd + Kommandozeile + signierte PCR-11-Richtlinie;
          usrhash=<root hash> mount.usr=/dev/mapper/usr …
            └─ initrd (systemd): 1. Start systemd-repart → /usr-Slot B + Root (LUKS2, TPM an
               PCR 7+12 + PCR-11-Richtlinie „initrd“, Recovery-Key), PCR-12-Prüfung,
               dm-verity für /usr, Root entsperren, switch-root
                 └─ /usr (EROFS, dm-verity, read-only) + / (ext4 in LUKS2: /etc, /var, /home)
```

Partitionen, Größen, repart-Definitionen: **nur** `tools/bz/src/layout.rs`. Nur `/usr` wird
ausgeliefert; `/etc` entsteht beim 1. Start aus Links nach `/usr`. Boot-Counting: 3 Versuche;
gut ist ein Start, wenn `beize-boot-health` alle Units aus `running-units.txt` ohne Fehler sieht
(Desktop: auch `beize-compositor-check`, wenn kein Bildschirm da ist). Sicherheitsmodell: ADR 0005, 0008,
0009, 0010.

## Repository

| Pfad | Inhalt |
| --- | --- |
| `os/` | eigener Rust-Code; je Crate die Moduldoku in `src/main.rs`/`lib.rs` |
| `os/beize-compositor` | Smithay, eigene Bildschleife und Vulkan-Renderer (ADR 0027, 0029) |
| `os/beize-shell`, `beize-ui`, `beize-draw`, `beize-vulkan`, `beize-terminal` | Shell, Toolkit, Zeichnen, GPU, Terminal (ADR 0027 §9, 0028) |
| `os/beize-tpm`, `beize-setup`, `beize-accounts`, `beize-update`, `beize-devices`, `beize-wireless`, `beize-brightness`, `beize-varlink`, `beize-systemd`, `beize-session` | Start, Konten, Updates, Geräte-Kette (ADR 0035 §6.3), Systemanbindung |
| `os/beize-files` | der Dateidialog der Apps (ADR 0039 §4) |
| `os/beize-mark`, `beize-splash` | das Zeichen und sein Licht beim Start (ADR 0036 §1.1) |
| `os/beize-protocols`, `beize-testclient` | eigene Wayland-Protokolle; Testclient (nur Test-Medium) |
| `tools/bz/src/` | Build-Werkzeug; `vm/smoke/` der Abnahmetest, `desktop/` in Teilen |
| `recipes/*.toml` | ein Rezept pro Paket: Quelle (gepinnt, signiert), `deps`, `[build]`, `[sbom]`, `[files]`; `recipes/patches/<paket>/` eigene Upstream-Fixes bis Upstream sie hat |
| `images/<variante>/` | Pakete, Presets, `running-units.txt`, `security.toml`, `sizes.toml` (Ratschen) |
| `system/usr/`, `system/initrd/` | eigene Dateien; initrd ohne coreutils |
| `kernel/config/`, `kernel/patches/` | Fragmente mit Grund; eigene Upstream-Fixes bis Upstream sie hat |
| `ci/` | Buildroot (`buildroot/`), `system.sh` (CI), `measure.sh` (Messbau) |
| `measure/` | nur auf Messzweigen: `hw-test.sh` |

## Regeln

- **Rechte:** Die Shell ist nur Oberfläche; Kernel und Hardware fasst ein eng abgeschotteter Dienst an (ADR 0035 §6.3). Jede Funktion
  mit Rechten bekommt eine Tabelle: Aktion, wer, Nachfrage?
- **Sichtbares** ohne Flackern und auf jedem Mainboard gleich (Besitzer 15.12.), aus wenigen Grundwerten (ADR 0033), keine Apple-Icons. Jede
  sichtbare Änderung mit Zahlen aus dem Pacing-Log (CPU, GPU, Anteil der Bildzeit); nichts Teures für das letzte Prozent, alte PCs zählen.
- **Kernel:** immer der neueste stabile. Nie einen Treiber abschalten, um einen Fehler loszuwerden.
- Was nur Entwickler brauchen, kommt nicht ins Image.
- Nur `/usr` ausliefern; `bz` bricht bei Dateien außerhalb ab.
- **`[files]`** (ADR 0005): jede Datei eines Pakets in `image` oder `build` mit `why`; Neues
  ohne Einordnung lässt den Bau scheitern.
- pkg-config je Maschine; Meson-Rezepte übergeben `--native-file "$MESON_NATIVE"`;
  `meson -Dauto_features=disabled`, jedes Feature ausdrücklich.
- **Strippen ist Sache von `bz`** (MiniDebugInfo, ADR 0023); Rezepte strippen nie.
- Ein Paket baut nur gegen seine (transitiven) `deps`; Compiler nur über `$CC`/`$CXX`; Bauschritte
  mit `MAKEFLAGS="$JOBSERVER"`, nie `-j`; installieren seriell.
- Werkzeuge passend zur systemd-Version (ukify, systemd-measure) aus unserem systemd-Build.
  Host-Werkzeuge nur über `ci/buildroot/packages.txt` + `lock.sh` (alles baut neu: bündeln).
- **Units nur über `images/<variante>/system.preset`/`user.preset`** aktivieren; `running-units.txt`
  mitpflegen; was nur der Desktop braucht, nach `desktop/` (unter `graphical.target`).
- Kein Pfad der Baumaschine im Image (`$PREFIX_MAP`); `bz` prüft.
- **Neuer `beize-*`-Dienst = Eintrag in `security.toml`**, neues Programm = Eintrag in `sizes.toml`.
- **initrd:** Funktionen mit Grund in `images/initrd.toml`; dort kein `sed`/`awk`/`grep`, reines Bash.
- Notfallzugang nur über `beize-tpm emergency`, nie `sulogin`/`debug-shell`.
- Tastatur (ADR 0017): Layout immer als ganze Zeile aus `kbd-model-map` (`localectl … --no-convert`).
- Kernel-Optionen ins passende Fragment, mit Grund (Vorbild Fedora); Treiber als `=m`.
- Neue Quelle: `latest = { release-monitoring = <id> }`, `[sbom]` mit `license` (SPDX) und `cpe`.
- Lücke in einem fremden Rust-Programm: `[cargo.update]` im Rezept, nie den Code patchen.
- **Eigene Crates:** unter `os/<name>`, Rezept wie `recipes/beize-tpm.toml`; keine Build-Skripte
  (Host-cc); Krypto nie selbst; `unsafe` nur mit `// SAFETY:`, kein `unwrap`/`expect` außerhalb
  von Tests; was ein unprivilegierter Aufrufer oder die Firmware schickt, läuft durch einen
  Fuzz-Einstieg (`fuzz/`); Schichten in `deny.toml`. Cargo-Features fügen nur hinzu.
- Ausgaben in `bz` über `say!`; Smoke-Prüfungen belegen, dass ihre Bedingung hergestellt wurde.
