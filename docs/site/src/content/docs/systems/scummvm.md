---
title: ScummVM
added: unreleased
description: Keep the game files together, tell ScummVM which game to open and use the mouse or a controller.
---

## Add the game to RomM

Use the `scummvm` platform. Put all the files for one game in a single folder, ZIP or 7z archive. Include the speech and music files, even if the game starts without them.

Download the game in RomP and choose **Play**. RomP installs ScummVM and its system files the first time you play.

## If ScummVM can't identify the game

Put a plain text file ending in `.scummvm` beside the game files. For example, for *Indiana Jones and the Fate of Atlantis*, name the file `Atlantis.scummvm` and put this line in it.

```text
scumm:atlantis
```

Make sure your text editor didn't add `.txt` to the name. If you changed an archive, scan it again in RomM and download the new copy.

## Move the pointer

Click inside the game to use the mouse. Press **F12** to release it and open the menu. If the pointer moves too fast, lower **Captured mouse speed** in that menu. This changes the speed in other games that capture the mouse too.

On a controller, move with the D-pad or left stick. Hold **R2** for small movements and click with **L** or **R**. Press **Select** to open the on-screen keyboard.

## Save your game

Use the game's save menu before you quit. RomP sends all the save slots to RomM in one ZIP. ScummVM doesn't support save states or automatic resume.
