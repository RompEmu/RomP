---
title: How RomP handles your files
description: Where your data goes and what an emulator can change.
---

## On your computer

RomP stores downloaded games, saves, screenshots and settings on the computer where you play. It keeps a sign-in token so you can return to RomM without giving RomP your password.

Most games run in a separate process with limits on which files the emulator can change. This is called a sandbox. It lets the emulator write saves and temporary files. On macOS it also blocks the emulator's network access. On Windows and Linux the sandbox limits file access but allows network access.

The Xbox and PS3 emulators, xemu and RPCS3, run as separate applications outside that sandbox. The same applies if you choose your own copy of PICO-8.

## On your server

RomM receives your library requests, play time and the saves and screenshots that RomP syncs. If you sign in to RetroAchievements, that service receives details about the games you play and achievements you unlock.

RomP doesn't send usage reports or crash logs to its developers. If you share a log to get help, check it for your server address and personal folder names first. The [privacy page](https://github.com/RompEmu/RomP/blob/main/PRIVACY.md) lists the services RomP contacts.
