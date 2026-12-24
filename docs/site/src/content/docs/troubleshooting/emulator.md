---
title: An emulator won't install
description: Check the download server, a failed checksum or a missing runner.
---

If the game page already says **Play** but then shows **Installing**, the game is on your computer. RomP is getting the emulator or its [system files](../../understanding/downloads/).

## Could not reach the core download server

Check that this computer can reach the internet as well as your RomM server. You can have access to a server on your home network while the internet is down.

RomP gets emulators from [libretro](https://buildbot.libretro.com/) and [GitHub](https://github.com/RompEmu). If a network filter blocks a download, check the host named in the error with whoever runs the network. Once you're online, choose **Play** again.

## The core download did not match its checksum

RomP couldn't verify the download. Try again on a reliable connection. If the message repeats, [report it](../report/) with the emulator name and RomP version. Leave the failed download out of your installation.

## The error names romp-runner

On Windows or Linux, if you used a ZIP or tar archive, extract the whole archive into a new folder. Keep `romp-runner` beside `romp`. On macOS, use the complete signed RomP app. See [Install RomP](../../getting-started/install/).

If the message names a BIOS file or system software, [check the firmware in RomM](../../guides/firmware/).
