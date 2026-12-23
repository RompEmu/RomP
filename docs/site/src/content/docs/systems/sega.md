---
title: Sega consoles and Game Gear
description: Choose a cartridge or disc format and match the BIOS to your region.
---

## Mega Drive and Genesis

[Genesis Plus GX](https://docs.libretro.com/library/genesis_plus_gx/) plays both under `genesis` in RomM. Common cartridge files end in `.md`, `.gen` or `.bin`. RomP shows the six-button controller when you [change the buttons](../../guides/controller/). For a three-button game, start with A, B and C.

## Master System, Game Gear and SG-1000

These use Genesis Plus GX too. The file names help if you're sorting a mixed collection. Put `.sms` games under Master System, `.gg` under Game Gear and `.sg` under SG-1000.

## Sega CD and Mega CD

Keep discs under `segacd`. Use a single `.chd` or keep a `.cue` with all the track files it names. Missing audio tracks can leave you with a game that plays without music.

Add the [BIOS](../../guides/firmware/) for the disc region. Use `bios_CD_U.bin` for North America, `bios_CD_E.bin` for Europe or `bios_CD_J.bin` for Japan.

## Sega 32X

Put `.32x` cartridges under `sega32` in RomM. This tells RomP to start [PicoDrive](https://docs.libretro.com/library/picodrive/). The button layout is the same as the six-button Mega Drive pad.

## Saturn

[Beetle Saturn](https://docs.libretro.com/library/beetle_saturn/) opens `.chd` and `.cue` discs. Add `sega_101.bin` for Japanese games or `mpr-17933.bin` for North American and European games. If your collection covers both regions, add both files.

RomP shows the Saturn 3D Control Pad. If a game ignores the stick, try the **Mode switch** or the D-pad.

## Dreamcast

[Flycast](https://docs.libretro.com/library/flycast/) opens `.chd`, `.cdi` and `.gdi` games. A GDI file is a list of tracks. Keep the files it names beside it. Most Dreamcast games can start without a separate BIOS. If you have a Dreamcast BIOS, use `dc_boot.bin`.

For a cabinet game that uses the same emulator, check [NAOMI and Atomiswave](../arcade/#naomi-and-atomiswave).
