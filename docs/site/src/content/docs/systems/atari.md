---
title: Atari consoles and computers
description: Find the console switches, keypad and firmware for Atari games.
---

## Atari 2600

Stella opens `.a26` and `.bin` cartridges. If a game waits on the title screen, use **Select** to choose a game variation and the console's **Reset** button to begin. Look under Atari 2600 in the [controller settings](../../guides/controller/) for the two difficulty switches.

## Atari 5200

[a5200](https://docs.libretro.com/library/a5200/) plays `.a52` and `.bin` cartridges. Use the **Keypad 9 / on-screen keypad** control for games that ask for a number. The optional BIOS is `5200.rom`.

## Atari 7800

ProSystem plays `.a78` and `.bin` files. The controller's **Start** button pauses the game. Use **Reset** in the Atari 7800 layout to restart. If a `.bin` game fails, check whether it's actually a 2600 cartridge.

## Jaguar and Jaguar CD

[Virtual Jaguar](https://docs.libretro.com/library/virtual_jaguar/) plays cartridges such as `.j64` and `.jag`, and CD images such as `.chd` or `.cdi`. The emulator includes the boot code for both. In RomP's ProController layout, several extra buttons double as keypad numbers.

## Lynx

[Beetle Lynx](https://docs.libretro.com/library/beetle_lynx/) needs `lynxboot.img` in the [Lynx firmware](../../guides/firmware/). The game itself is usually a `.lnx` or `.lyx` file.

## Atari 8-bit and XEGS

Atari800 opens disks such as `.atr`, cartridges such as `.car` and programs such as `.xex`. Keep these separate from Atari ST disks. If a title asks for Atari BASIC, check for `ATARIBAS.ROM`. Press **F12** to open RomP's menu while the keyboard is in use.

## Atari ST

[Hatari](https://docs.libretro.com/library/hatari/) needs `tos.img` in the Atari ST firmware. Use a disk such as `.st` or `.msa`. Click in the game to use the mouse. Press **F12** to release it and open the menu.
