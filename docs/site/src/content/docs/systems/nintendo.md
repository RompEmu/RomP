---
title: NES, Super Nintendo and Nintendo 64
description: Use a Zapper or Super Scope, start a Famicom disk and find the N64 C buttons.
---

## NES and Famicom

[Nestopia UE](https://docs.libretro.com/library/nestopia/) opens `.nes` cartridges for both systems. You can play these without a BIOS.

For a Zapper game, open the game menu and choose **Zapper** on the second port. Aim with the mouse and left-click to fire. Right-click to fire off screen. Switch back to a controller when you're done.

## Famicom Disk System

Keep `.fds` disks under `fds` in RomM. Add `disksys.rom` to the [firmware for that platform](../../guides/firmware/). A working NES cartridge only tells you that Nestopia runs. The Disk System needs its own BIOS.

## Super Nintendo and Super Famicom

[Snes9x](https://docs.libretro.com/library/snes9x/) opens `.sfc` and `.smc` games. Standard cartridges need no BIOS. Special releases for Satellaview and the Sufami Turbo can need `BS-X.bin` or `STBIOS.bin`.

For a game like *Mario Paint*, choose **SNES Mouse** for the first port in the game menu. For **Super Scope** games, use the second port and aim with your mouse.

If A and B feel backwards on a non-Nintendo pad, open **Settings**, choose **Players** and turn on **Match button labels on Nintendo systems**.

## Nintendo 64

[Mupen64Plus-Next](https://docs.libretro.com/library/mupen64plus/) accepts `.z64`, `.n64` and `.v64` files. You can leave them in their original format.

Use the right stick for the four yellow C buttons. If a game needs quick taps, hold **R2** and press a face button instead. You can change the **Hold for C buttons** in the [controller settings](../../guides/controller/).

If the game slows down at a higher resolution, look for **Nintendo 64** under **Consoles** in **Settings**. Where available, set **Resolution** to **Native**.
