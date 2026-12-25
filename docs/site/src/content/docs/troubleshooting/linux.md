---
title: The AppImage won't open
description: Check Linux permissions and choose a package if the AppImage needs FUSE.
---

Use the Linux build on a 64-bit Intel or AMD PC. Save the AppImage in a folder on your computer, such as Downloads.

## Permission denied

In your file manager, open the AppImage's properties. Under permissions, [allow the file to run as a program](https://docs.appimage.org/user-guide/run-appimages.html). Then try running it again.

If nothing happens, open a terminal in that folder, type `./` followed by the exact AppImage file name and press Enter. Look for an error message.

## The error mentions FUSE

The AppImage needs FUSE to run. You can use the [AppImage FUSE guide](https://docs.appimage.org/user-guide/troubleshooting/fuse.html) for your distribution or choose another package from the [same RomP release](https://github.com/RompEmu/RomP/releases/latest).

Use the `.deb` on Debian or Ubuntu, or the `.rpm` on Fedora or openSUSE. If you use the `.tar.gz`, extract the whole folder and keep `romp` beside `romp-runner`.
