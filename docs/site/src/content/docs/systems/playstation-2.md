---
title: PlayStation 2
description: Set up the PS2 BIOS and choose a resolution for PCSX2 or ARMSX2.
---

## Before you play

Add your PS2 BIOS to the [PS2 firmware in RomM](../../guides/firmware/). A file such as `SCPH-70012.bin` should be 4 to 8 MiB. If the BIOS came in a ZIP, extract the BIOS file first.

Use an `.iso` or `.chd` disc image. RomP runs it with [PCSX2](https://pcsx2.net/) on Windows and Linux or [RomP's build of ARMSX2](https://github.com/RompEmu/ARMSX2) on Apple silicon.

## If the game slows down

In **Settings**, choose **Consoles** and find **PlayStation 2**. Set **Resolution** to **Native** and try the same part of the game again. If it runs well, raise the resolution one step at a time.

On Windows and Linux you can also try **OpenGL** under **Graphics** if the picture is missing. ARMSX2 on macOS uses Vulkan.

## Saving

Choose the memory card in the game's save menu. If a game asks you to format a card, check that it's a new, empty card first. Formatting erases anything on it.
