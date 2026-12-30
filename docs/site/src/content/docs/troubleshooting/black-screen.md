---
title: Sound but no picture
description: Check a black screen when a game starts, resumes or loses its picture during play.
---

## ScummVM games start with a black screen on Linux

[Update RomP](../../getting-started/install/) to 0.26.1 or later. If you added `MESA_GL_VERSION_OVERRIDE` or `MESA_GLSL_VERSION_OVERRIDE` to the command you use to start RomP, you can remove them.

## The game only goes black when it resumes

In **Settings**, open **General** and turn off **Resume where you left off**. Start the game again. If you reach the title screen, use the game's own load menu to open your last in-game save.

On a Mac, older versions of RomP sometimes loaded PS2 save states too early. [Update RomP](../../getting-started/install/) before trying automatic resume again.

## The picture disappears while playing

If the sound continues, [copy the last game's log](../logs/) before you start another game. Look for `VK_ERROR_DEVICE_LOST`. It means the emulator lost its connection to the graphics device.

RomP can switch to OpenGL and restart a game after a Vulkan error. If you still see a black screen, open **Settings**, choose **Consoles** and find the system. If **Graphics** offers **OpenGL**, choose it and start the game again.

[GameCube and Wii](../../systems/gamecube/) share this setting. [ARMSX2 on a Mac](../../systems/playstation-2/) only uses Vulkan.

## The screen stays black in one game

Try **Native** resolution if the system offers it. If other games on the same console work, include the game version and the point where the picture disappears when you [report the problem](../report/).
