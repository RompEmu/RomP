---
title: A save state won't load
description: Check an empty slot, an emulator change or a system without save states.
---

Open **Save states** in the game menu. Find the slot by its picture and number, then choose **Load**. Choosing **Save** would overwrite that slot.

## Slot is empty or unreadable

Check the game version and emulator you used when you saved. If you switched PlayStation emulators, open **Settings**, choose **Consoles**, switch back and try again. [Beetle PSX HW and SwanStation](../../systems/playstation/) share a memory card but keep separate save states.

If the state opens, save inside the game before switching emulators again. If it doesn't, look for [an earlier in-game save](../progress/).

## A state loads in RomP but fails in Argosy

Older versions of RomP shortened some state files. Emulators such as Genesis Plus GX need the full file.

Open the state in RomP 0.26.0 or later and save it in an empty slot. Quit the game and wait for the upload to finish. In Argosy, use the same game and emulator core and load the new state. [Check which slot to use](../../understanding/saves/#sharing-save-states-with-romm-and-argosy).

## This emulator can't save states

Wii U, ScummVM, PS Vita and FAKE-08 use the game's own save options. Open the game's load menu to continue.

If RomP says the automatic save was set aside, start the game again. You can still try a manual save slot or an in-game save.
