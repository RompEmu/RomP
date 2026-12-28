---
title: A game won't start
description: Read the error details and check the game, emulator and firmware.
---

If you see **The emulator stopped (code 1)**, choose **Show details** in the game window. Look for a file name or an error just above the exit code. [Copy the log](../logs/) before testing a different game.

## A file is missing

If the message names a BIOS file, [check the firmware on your server](../../guides/firmware/). A [Wii U disc](../../systems/wii-u/) may need a disc key. If the error names `romp-runner` or a missing library, [check the installation](../emulator/).

If the game was on a network drive, check that you can still open the [shared library](../shared-library/).

## The emulator can't read the in-game save

If the error says the save is the wrong size, RomP leaves the file alone. Check that you opened the same game version and patch you used when you saved. If you changed emulators, try the original one.

If you see **Could not read the in-game save**, check that RomP can read your [data folder](../reset/#back-up-your-files). Make a copy before trying to [recover an earlier save](../progress/).

## Only one game fails

Try another game for the same console. If that works, check the first game's format against the [system guide](../../systems/). A CUE file needs the tracks it lists. A [ScummVM game](../../systems/scummvm/) needs the whole game folder.

For **missing romset** errors, check the [arcade guide](../../systems/arcade/). If a Genesis game ending in `.md` gives **nothing to launch**, [update RomP](../../getting-started/install/). Older versions could mistake the cartridge for a text file.

## The game worked last time

If RomP tries to pick up where you stopped, [try starting without automatic resume](../black-screen/#the-game-only-goes-black-when-it-resumes). If the error mentions Vulkan or you hear sound without a picture, [check the graphics settings](../black-screen/).
