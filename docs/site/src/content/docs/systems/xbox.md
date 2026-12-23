---
title: Xbox
description: Prepare a disc for xemu and check the two files needed to start the original Xbox.
---

## Check the disc

[xemu needs an XISO disc image](https://xemu.app/docs/disc-images/). XISO files usually end in `.iso`. A full copy of an Xbox disc can have that same extension, so check the format if the console boots but the game doesn't start. Renaming a file won't change its format.

## Add both firmware files

In RomM, put the boot ROM (`mcpx_1.0.bin`) and an Xbox BIOS such as `Complex_4627.bin` in the [Xbox firmware folder](../../guides/firmware/). Run a scan and start the game while you're online.

RomP downloads xemu and prepares a virtual hard drive. You don't need to add the hard drive image to RomM.

## Save on this computer

Save from the game's own menu. Xbox saves stay on this computer. They won't appear on a second computer when you sign in to RomM.
