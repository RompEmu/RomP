---
title: Wii U
added: 0.25.0
description: Set up a game for Cemu, use the GamePad screen and save your progress.
---

## Add the game to RomM

Use the `wiiu` platform. A single `.wua` file is the easiest format to manage. Cemu also opens `.wud`, `.wux`, `.iso`, `.rpx`, `.elf` and `title.tmd`.

If your game comes in a folder, put the whole folder in a ZIP or 7z archive. Keep the files in their original folders so the game can find its content.

If you play a disc from a ZIP or 7z archive often, turn on **Keep unpacked discs** in Settings. The next time you play, RomP can skip unpacking it. You'll need space for both copies.

## If Cemu asks for a disc key

Encrypted discs need your own keys. Pick the option that fits your library.

**One list for several discs.** Put `keys.txt` in `bios/wiiu/` in RomM. Use one key per line, with 32 hexadecimal digits each. To keep the list on just this computer, put it in `system/Cemu/` in RomP's data folder instead.

**One file per game.** Put the key beside the disc in the same folder or archive. For `Racer.wux` or `Racer.wud`, RomP looks for `Racer.key` first, then `game.key`. Each file holds 16 binary bytes or 32 hexadecimal digits.

After adding keys to RomM, scan the library again. If you changed an archive, download the updated copy. When Cemu reports a missing key, RomP checks RomM for the key and any new firmware while online. It keeps your existing keys. Choose **Retry** to start the game again.

If the game needs shared fonts, put them in `system/Cemu/resources/sharedFonts/` in RomP's data folder.

## Switch between the TV and GamePad

Press **Minus** and the **right stick** together. Each press switches to the next view. You can show either screen alone, both side by side, one above the other or picture in picture. Click or drag on the GamePad screen to use touch controls.

To change the GamePad position or resolution, open **Settings**, choose **Consoles** and find **Wii U**. On macOS, Cemu uses Vulkan through MoltenVK. On Linux and Windows you can also choose OpenGL.

For more players, open the game menu and choose controllers for ports 2 to 4.

## Save your game

Save in the game before you quit. Cemu doesn't support save states or automatic resume. RomP sends user and shared saves to RomM in one ZIP. System files, updates and downloadable content stay on this computer.
