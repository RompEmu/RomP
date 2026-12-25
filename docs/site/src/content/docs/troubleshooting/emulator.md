---
title: An emulator won't install
description: Check the download server, a failed checksum or a missing runner.
---

If **Play** changes to **Installing**, RomP already has the game. It's downloading the emulator or its [system files](../../understanding/downloads/).

## Could not reach the core download server

Try opening a website outside your home network. Your RomM server may still work even when your internet connection is down.

RomP gets emulators from [libretro](https://buildbot.libretro.com/) and [GitHub](https://github.com/RompEmu). If a network filter blocks a download, check the host named in the error with whoever runs the network. Once you're online, choose **Play** again.

## The core download did not match its checksum

RomP couldn't verify the download. Try again on a reliable connection. If the message repeats, [report it](../report/) with the emulator name and RomP version. Don't install the file that failed the check.

## The error names romp-runner

On Windows or Linux, if you used a ZIP or tar archive, extract the whole archive into a new folder. Keep `romp-runner` beside `romp`. On macOS, use the complete signed RomP app. See [Install RomP](../../getting-started/install/).

If the message names a BIOS file or system software, [check the firmware in RomM](../../guides/firmware/).
