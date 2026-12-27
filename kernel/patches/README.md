# Kernel patches

Beize's own fixes for the kernel, sent upstream (the owner sends them,
`~/upstream/`), carried until upstream has them. Nothing from third parties.

- One patch per fix, as sent (`git format-patch`), applied in name order.
- `bz` applies them before configuring the kernel, and checks each changed the
  source. A patch that is already in a new kernel stops the build: upstream took
  it, and it is removed here in the same commit as the kernel update.
- `kernel/measure/` holds what only a measurement branch carries (logging).

Where each one stands upstream: `docs/upstream.md`.

| Patch | What |
| --- | --- |
| 0001 | nouveau/gsp: EDID blocks 2 and 3 were read as 0 and 1 on GSP-RM; without it no 2560x1440@240Hz on the owner's monitor |
| 0003 | Bluetooth/MGMT: Add Device while the controller is powered off succeeds (hci_cmd_sync_submit, as Add UUID); without it bluetoothd logs "Failed to add device … (0x03)" for every paired LE device when Bluetooth starts switched off (BlueZ #2879) |
| 0004 | nouveau: the I2C bus of a DisplayPort connector lies under that connector in /sys; without it nothing tells which bus is the monitor's, and its brightness cannot be set (ADR 0035 §5) |
| 0005 | Bluetooth: the BR/EDR link supervision timeout set through MGMT (bluetoothd's LinkSupervisionTimeout) reaches the controller on links Beize leads; without it every link keeps the controller's 20 s, and AirPods carried out of range stayed connected (0.5.137) |
| 0006 | Bluetooth: a BR/EDR link the controller completes while Linux aborts the connection is disconnected; without it only Linux forgets it, and pairing anew a headset that reconnects in that moment fails for some 40 s (smoke `sound`, 19.12.) |
| 0007 | Bluetooth/MGMT: Pair Device during a connection the device makes itself waits for the authentication; without it the kernel answered "paired" without a key, and headphones that come back while they are paired anew never were (smoke `bluetooth`, 22.12.) |
| 0008 | nouveau: a buffer's jobs end before its mappings move; without it a suspend while the GPU draws ended in memory faults of the running job (12 of 48 on the owner's PC, none with it, 23.12.) |
| 0009 | nouveau: buffers a suspend evicted go back to VRAM; without it the desktop drew nine times slower after the first sleep, until the next boot (23.12.) |
| 0010 | USB: looking for a device that doesn't answer ends when the PC goes to sleep, and goes on afterwards; without it the PC refused to sleep (20 s), as with the owner's keyboard receiver (23.12.) |
| 0011 | USB: a device that no longer answers on waking is given up after 12 s instead of 87; without it all others, the mouse too, waited for it. Hubs, storage and vendor specific devices are still waited for |
| 0012 | USB: looking for a device that doesn't answer ends when the PC goes down; without it a restart waited 83 s with a black screen, as with the owner's keyboard receiver (24.12.). Needs 0010 |
| 0013 | USB sound: the onboard audio of the owner's board (ALC4080) is not set up at each of its settings once as it is found: that takes 4.5 s, in which no other USB sound device can start, nor what the same hub has behind it, such as the keyboard |
| 0014 | DRM: the console gets its text colours also while a boot splash holds the screen; without it the first text of a boot whose GPU driver is not there yet, such as the question for the recovery key, was black on black (27.12.) |
