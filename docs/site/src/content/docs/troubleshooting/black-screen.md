---
title: Sound but no picture
description: Check a black screen when a game starts, resumes or loses its picture during play.
---

## The game only goes black when it resumes

In **Settings**, open **General** and turn off **Resume where you left off**. Start the game again. If you reach the title screen, use the game's own load menu to open your last in-game save.

This is worth trying for PS2 games on a Mac. Older versions could load a save state too early during startup. [Update RomP](../../getting-started/install/) before trying automatic resume again.

## The picture disappears while playing

If the sound continues, [copy the last game's log](../logs/) before you start another game. Look for `VK_ERROR_DEVICE_LOST`. It means the emulator lost its connection to the graphics device.

RomP can switch to OpenGL and restart a game after a Vulkan error. If you still see a black screen, open **Settings**, choose **Consoles** and find the system. If **Graphics** offers **OpenGL**, choose it and start the game again.

For example, [GameCube and Wii](../../systems/gamecube/) share the same graphics setting. Changing it for one affects both. [ARMSX2 on a Mac](../../systems/playstation-2/) only uses Vulkan.

## The screen stays black in one game

Try **Native** resolution if the system offers it. If other games on the same console work, include the game version and the point where the picture disappears when you [report the problem](../report/).
