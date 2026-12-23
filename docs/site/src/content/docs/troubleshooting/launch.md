---
title: A game won't start
description: Find the error message and check the game files, firmware and graphics settings.
---

If RomP shows **Show details**, open it. Look for a missing file name or a message about graphics. That can tell you what to check first.

## A file is missing

If the message names a BIOS file, [check the firmware on your server](../../guides/firmware/). For a [Wii U disc](../../systems/wii-u/), check whether Cemu needs a disc key.

If just one game fails, try another game for the same system. If that works, check the first game's files in RomM. For example, a [ScummVM game](../../systems/scummvm/) needs all its data files together.

## The error mentions Vulkan

Open **Settings** and choose **Consoles**. Find the system you're playing. If **Graphics** offers **OpenGL**, choose it and try starting the game again.

## Get help

Before you open another game, open **About RomP** and choose **Copy the last game's log**. Check the log for private details before sharing it.

When you [report the problem](https://github.com/RompEmu/RomP/issues/new/choose), include the game name, the system, your RomP version and the error from the log.
