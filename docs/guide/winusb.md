# WinUSB on Windows

Lian Li's wireless and FLEX fans and many cooler screens only open with WinUSB, a driver that comes with Windows.
Candela never installs or changes a device's driver itself. **Settings › This PC › Components** has a row called
**WinUSB driver** that names the devices without it and says what to do for each.

For Lian Li's wireless dongles and screens, install L-Connect 3 once and close it again. NZXT Kraken and ASUS Ryujin
screens, the ROG motherboard screen and the FLEX receivers usually get WinUSB when you unplug them and plug them in
again.

If the row still names the device after that, or if you have a screen from Thermalright, Turing, DeepCool or Valkyrie,
you need a tool such as Zadig. Be careful with it:

- Pick exactly the part the row names, for example "(interface 0)". Never put WinUSB on a keyboard, a mouse or any part
  the row doesn't name.
- The maker's own program may no longer find the device until you undo the change.
- Zadig adds a certificate of its own to Windows' trusted stores.

To undo the change, right-click the device in Device Manager, choose **Uninstall device**, tick the box that deletes the
driver, then unplug the device and plug it in again.

If a device says **Another program is using it**, WinUSB is there, but the maker's program holds the device. Quit that
program: Candela tries again every 15 seconds, or at once with **Try again**.
