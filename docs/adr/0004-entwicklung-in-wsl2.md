# 0004 – Entwicklung in WSL2

Status: angenommen · 2026-10-06

## Kontext

Der Arbeitsrechner läuft mit Windows 11. Kernel- und Systembuilds brauchen ein
Linux-Dateisystem (Groß-/Kleinschreibung, Rechte, Geschwindigkeit) und KVM für
schnelle Testläufe.

## Entscheidung

- Werkbank ist Ubuntu 26.04 LTS in WSL2. Das Repository liegt im ext4-Dateisystem
  von WSL (`~/beize`), nicht auf einem Windows-Laufwerk. Gebaut wird nicht mit den
  Paketen der Werkbank, sondern in Beizes Buildroot (ADR 0021).
- Testläufe erfolgen in QEMU mit KVM und OVMF (UEFI). Echte Hardware wird auf einer
  separaten SSD getestet.
- Bearbeitet wird mit Rider oder VS Code über deren WSL-Integration.

## Konsequenzen

- Builds laufen mit voller Geschwindigkeit, ein Kernel-Build dauert wenige Minuten.
- Später kann Beize sich selbst bauen. Das Build-Werkzeug ist dafür nicht an WSL gebunden.

## Was zum Bauen auf Beize fehlt (Stand 2026-12-19)

Gebaut wird im Buildroot (ADR 0021), der bringt seine Programme mit. Dem Rechner darunter fehlt:

- **Programme:** `git`, `bwrap` (startet den Buildroot), `ssh` (Push). Vorhanden: `bash`, `curl`, `tar`.
- **Den Buildroot anlegen:** `ci/buildroot/create.sh` braucht `mmdebstrap`, `apt` und Sub-UIDs. Auf
  Beize stattdessen das fertige Image der CI aus GHCR auspacken (Digest geprüft).
- **Kernel:** `CONFIG_KVM` mit `KVM_INTEL`/`KVM_AMD` ist aus; ohne läuft kein `bz smoke`.
  `CONFIG_OVERLAY_FS` ist aus; `ci/counter-check.sh` braucht es. `USER_NS` ist an.
- **Nur unter Windows:** `ci/measure.sh stick` hängt den Stick mit `drvfs` ein; 1Password läuft über
  `op.exe` (`$BZ_OP` nimmt auch ein `op` für Linux).
