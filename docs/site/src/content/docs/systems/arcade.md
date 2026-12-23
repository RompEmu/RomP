---
title: Arcade and Neo Geo
description: Start a cabinet game, check a missing ROM set and distinguish Neo Geo cartridges from CDs.
---

## Arcade and CPS

Keep each game's ZIP intact, including its original name. [FinalBurn Neo](https://docs.libretro.com/library/fbneo/) uses that name to identify the game. RomP also uses FinalBurn Neo for CPS games and for games listed under MAME, FBA or FBNeo in RomM.

Press **Select** to insert a coin and **Start** to play. On the default keyboard layout that's **Backspace**, then **Enter**.

If you see a missing ROM message, check that your set matches FinalBurn Neo. A version of a game called a clone may only contain the files that differ from the original. It also needs the original game's files. A complete, non-merged set keeps those together.

## Neo Geo AES and MVS

For cartridges, keep `neogeo.zip` intact in the [firmware](../../guides/firmware/) for the platform you use. Keep the game's own ZIP separate. If the game is on a CD, use Neo Geo CD instead.

## Neo Geo CD

[NeoCD](https://docs.libretro.com/library/neocd/) needs two files in RomM's Neo Geo CD firmware. One working pair is `neocd_z.rom` and `000-lo.lo`. The second file can also be named `ng-lo.rom`. The cartridge BIOS archive alone won't work.

Use a `.chd` disc or the `.cue` with its tracks.

## NAOMI and Atomiswave

On RomM 5.5 or later, use the platform that matches the arcade board. RomP starts [Flycast](https://docs.libretro.com/library/flycast/) for `naomi`, `naomi2`, `naomigd` and `atomiswave`. If the error names FinalBurn Neo, check which platform the game is under.

Keep the game ZIP intact. Depending on the board, Flycast may also ask for a BIOS archive such as `naomi.zip` or `awbios.zip`. For a GD-ROM game, keep the matching CHD with the game files too.
