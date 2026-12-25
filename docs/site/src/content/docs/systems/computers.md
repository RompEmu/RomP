---
title: 8-bit computers
description: Choose disk and tape images, enter commands and find the virtual keyboard.
---

## Commodore 64, 128, VIC-20, Plus/4 and 16

Choose the computer the game was written for in RomM. A `.d64` disk or `.prg` program can belong to more than one system.

| Computer | RomM platform | Emulator |
| --- | --- | --- |
| Commodore 64 | `c64` | VICE x64sc |
| Commodore 128 | `c128` | VICE x128 |
| VIC-20 | `vic-20` | VICE xvic |
| Plus/4 and Commodore 16 | `c-plus-4` or `c16` | VICE xplus4 |

For a C64 tape, keep the `.tap` file. Press **Select** for the virtual keyboard. On the controller, **R2** sends Return and **L2** sends Run/Stop. When typing on the physical keyboard, press **F12** for RomP's menu.

## Amstrad CPC

[Caprice32](https://docs.libretro.com/library/caprice32/) opens `.dsk` disks and `.cdt` tapes. When the game asks for Enter, press **R** on the controller. The triggers send F1 and F2. Use **F12** for the game menu.

## ZX Spectrum

[Fuse](https://docs.libretro.com/library/fuse/) plays `.tap` and `.tzx` tapes and opens snapshots such as `.z80` and `.sna`. If a game starts with a list of keyboard controls, press **Select** to bring up the virtual keyboard. Use **L** for Return and **R** for Space. Press **F12** for RomP's menu.

## MSX, MSX2 and MSX2+

[blueMSX](https://docs.libretro.com/library/bluemsx/) opens `.rom` cartridges, `.dsk` disks and `.cas` tapes. Stay online for the first game so RomP can download the machine files and game database. Amstrad also uses `.dsk`, so check which computer the game is listed under in RomM.
