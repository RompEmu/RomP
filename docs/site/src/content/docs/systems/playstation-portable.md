---
title: PSP and PS Vita
description: Choose a PSP disc or a Vita game and check the Vita firmware file.
---

## PSP

Use a `.iso` or `.cso` disc image, or a `.pbp` game. RomP downloads [PPSSPP](https://docs.libretro.com/library/ppsspp/) and its system files the first time you play. You don't need a PSP BIOS.

To sharpen the picture, open **Settings**, choose **Consoles** and find **PSP**. Increase **Resolution** one step. If the game slows down, lower it again.

## PS Vita

Add `PSP2UPDAT.PUP` to the [Vita firmware](../../guides/firmware/) in RomM. Despite the PSP in the file name, this is the Vita download. RomP installs it the first time you play.

Use a Vita game in `.zip` or `.vpk` format. RomP can't open Vita `.pkg` files. On Apple silicon, RomP downloads [its own build of Vita3K](https://github.com/RompEmu/vita3k-libretro).

Save inside the game before you quit. RomP syncs those saves with RomM. Vita games don't have save states or automatic resume.
