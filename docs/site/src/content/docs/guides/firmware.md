---
title: Add missing BIOS or firmware files
description: Put system files in RomM so RomP can find them when you start a game.
---

Some consoles need their own system software to start. RomP downloads these files from your RomM server. They don't come with the emulator.

## Find the right file

Look for a file name in the message from RomP. In the [systems directory](../../systems/), choose your console to see which files it needs. For example, the PS3 and Vita downloads differ by a single digit.

| System | File in that system's firmware folder |
| --- | --- |
| PlayStation 3 | `PS3UPDAT.PUP` |
| PlayStation Vita | `PSP2UPDAT.PUP` |
| Videopac+ G7400 | `g7400.bin` is the first file O2EM looks for |

## Add it to the server

Put your file in the firmware folder for that platform in the RomM library. For example, the PS3 file goes in `bios/ps3/PS3UPDAT.PUP`. If someone else runs your server, send them the name of the missing file.

Scan the library again in RomM. Check that the file appears under the right platform's firmware, then start the game in RomP while you're online.

## If the game still won't start

Check the game format too. For PS3, use a game folder or ISO. You can also put either one in a ZIP or 7z archive. For Vita, use `.zip` or `.vpk`. Vita3K can't open `.pkg` games in RomP.

If Cemu asks for a disc key, follow the [Wii U guide](../../systems/wii-u/).
