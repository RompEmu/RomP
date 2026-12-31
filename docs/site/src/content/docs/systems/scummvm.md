---
title: ScummVM
added: unreleased
description: Add an adventure game to RomM and help ScummVM identify it.
---

## Add the game to RomM

Use the `scummvm` platform. Put all the files for one game in a single folder, ZIP or 7z archive. Include the speech and music files, even if the game starts without them.

Download the game in RomP and choose **Play**. RomP installs ScummVM and its system files the first time you play.

## If ScummVM can't identify the game

Create a plain text file with the extension `.scummvm` in the game's folder. For *Indiana Jones and the Fate of Atlantis*, name it `Atlantis.scummvm` and enter this single line.

```text
scumm:atlantis
```

Make sure your text editor didn't add `.txt` to the name. Keep only one `.scummvm` file in the archive. If you changed an archive, scan it again in RomM and download the new copy.

## Move the pointer

Click inside the game to use the mouse. Press **F12** to release it and open the menu. If the pointer moves too fast, lower **Captured mouse speed** in that menu. This setting applies to all games that capture the mouse.

On a controller, move with the D-pad or left stick. Hold **R2** for small movements and click with **L** or **R**. Press **Select** to open the on-screen keyboard, **X** for the game's menu or **Start** for the ScummVM menu.

## Save your game

Use the game's save menu before you quit. RomP sends all the save slots to RomM in one ZIP. ScummVM doesn't support save states or automatic resume.

Each version of a game has its own ScummVM settings. These stay on this computer. If you choose **Delete download**, RomP keeps both your settings and your saves.
