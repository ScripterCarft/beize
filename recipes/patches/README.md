# Package patches

Beize's own fixes for a package other than the kernel, sent upstream (the
owner sends them, `~/upstream/`), carried until upstream has them. Nothing from
third parties. The kernel's lie in `kernel/patches`, under the same rules.

- `recipes/patches/<package>/`, one patch per fix, as sent (`git format-patch`),
  applied in name order to the unpacked source before the build.
- They are part of the package's fingerprint: a changed patch builds it anew,
  from a freshly unpacked source.
- `bz` checks each changed the source. A patch that is already in a new
  release stops the build: upstream took it, and it is removed here in the same
  commit as the update.

Where each one stands upstream: `docs/upstream.md`.

| Package | Patch | What |
| --- | --- | --- |
| systemd | 0001 | logind elects the user's display again when a session changes its type: beize-session's `SetType("wayland")` makes tty1 the display, where polkit finds the shell and its agent (ADR 0031), also after an earlier login on another console ([systemd#44842](https://github.com/systemd/systemd/pull/44842)) |
| systemd | 0002 | no timeout while polkit asks the user, as libpolkit's own calls: PID 1's question to polkitd and run0's call each had sd-bus' 25 s, after which polkitd cancelled the dialog and run0 failed (0.5.130 on hardware; for [systemd#44507](https://github.com/systemd/systemd/issues/44507)) |
| mesa | 0001 | NVK löst den GPU-Adressbereich eines freigegebenen Bildes oder Speichers asynchron (`DRM_NOUVEAU_VM_BIND_RUN_ASYNC`) statt je Bild ~1 ms im Kernel zu warten: auf Ampere hat jedes gekachelte Bild einen eigenen Bereich; beim Ziehen und Größe-Ändern eines Fensters hielt das Freigeben der alten Client-Puffer die Bildschleife bis 18 ms (0.5.133). Mesa main (28.11.) unverändert |
| pipewire | 0001 | Das HFP-Backend meldet ein fehlendes UPower nicht mehr als Fehler: Es fragt beim Start nach dem Akkustand des Rechners und hört ohnehin auf `NameOwnerChanged`, falls UPower später erscheint; Beize hat kein UPower, und jeder Start von WirePlumber schrieb „Failed to get percentage from UPower: NameHasNoOwner“ (ADR 0035, Smoke `sound`). Master (29.11.) unverändert |
