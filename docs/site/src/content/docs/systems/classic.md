---
title: Classic consoles
description: Find the keypad, choose a BIOS and start games on early consoles.
---

## ColecoVision

[Gearcoleco](https://docs.libretro.com/library/gearcoleco/) opens `.col` and `.rom` cartridges. Use `colecovision.rom` for the [BIOS](../../guides/firmware/). RomP also recognizes `coleco.rom`. If you see a skill selection screen, choose a keypad number. On the default layout, **Y** and **X** on the virtual pad select 1 and 2.

## Intellivision

[FreeIntv](https://docs.libretro.com/library/freeintv/) needs both `exec.bin` and `grom.bin`. Use an `.int` or `.rom` cartridge. Press **L** or **R** to open the corresponding keypad. **R2** enters a number and **L2** clears it.

## Odyssey 2 and Videopac

[O2EM](https://docs.libretro.com/library/o2em/) plays `.bin` cartridges. Use `o2rom.bin` for Odyssey 2. For Videopac+ G7400, RomP looks for `g7400.bin` first, then `jopac.bin`, `c52.bin` and `o2rom.bin`. The older BIOS files work for older games.

Press **Select** to show the keyboard. Use **Move keyboard** if it covers the part of the screen you need.

## Fairchild Channel F

FreeChaF opens `.chf` and `.bin` cartridges. Add `sl31254.bin` and one of `sl31253.bin` or `sl90025.bin`. Press **Start** to switch between the console switches and the hand controller. Look for **Push**, **Pull** and the two rotation controls in [Players](../../guides/controller/).

## Vectrex

[Vecx](https://docs.libretro.com/library/vecx/) plays `.vec` and `.bin` cartridges. RomP starts Vectrex games with **Vector glow**. Open **Looks** in the game menu to try a sharper picture.

## 3DO

[Opera](https://docs.libretro.com/library/opera/) opens `.iso`, `.chd` and `.cue` discs. Add one of `panafz1.bin`, `panafz10.bin` or `goldstar.bin` to the 3DO firmware.

## Philips CD-i

[SAME CDi](https://docs.libretro.com/library/same_cdi/) needs the complete `cdimono1.zip` in the CD-i firmware. Leave that ZIP intact. Use a separate disc image such as `.chd` or `.cue` for the game.
