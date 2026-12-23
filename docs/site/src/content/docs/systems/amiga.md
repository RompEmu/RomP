---
title: Amiga, CD32 and CDTV
description: Choose Kickstart files, change disks and release the mouse.
---

## Amiga

[PUAE](https://docs.libretro.com/library/puae/) opens `.adf` floppy disks and `.lha` games. If a game asks for Kickstart, add the file for its model to the [Amiga firmware](../../guides/firmware/) in RomM. Common examples are `kick34005.A500` for the A500 and `kick40068.A1200` for the A1200.

Keep the disks for one game together. Include the disk numbers in the names, even if each disk has its own ZIP. When the game asks for a disk, press **F12** and choose the next disk from the game menu.

Click in the window to use the mouse. **F12** releases it. You can change **Captured mouse speed** in the menu. The setting also applies to other games that capture the mouse.

## CD32

Put the disc under `amiga-cd32`. You need both `kick40060.CD32` and `kick40060.CD32.ext`. The two files have almost the same name, so check that your file manager shows extensions.

## CDTV

Use `commodore-cdtv` and add both `kick34005.A500` and `kick34005.CDTV` to that platform's firmware. With both CDTV and CD32, a single `.chd` keeps all the tracks together. If you have a `.cue` instead, keep its track files beside it.
