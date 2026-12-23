---
title: PC Engine, TurboGrafx and PC-FX
description: Use a six-button pad and choose the right system card for a CD game.
---

## PC Engine and TurboGrafx-16

Use the `tg16` platform for `.pce` cards. [Beetle PCE Fast](https://docs.libretro.com/library/beetle_pce_fast/) starts these without a CD system card. For games that use six buttons, press **L2** to change the controller mode. **Start** acts as **Run**.

## SuperGrafx

Choose `supergrafx` for SuperGrafx games, including those with a `.pce` extension. This selects [Beetle SuperGrafx](https://docs.libretro.com/library/beetle_sgx/). It also opens `.sgx` files.

## PC Engine CD and TurboGrafx-CD

For a `.chd` or a `.cue` with its tracks, use `turbografx-cd`. [Beetle PCE](https://docs.libretro.com/library/mednafen_pce/) needs a system card. Start with `syscard3.pce` in that platform's [firmware](../../guides/firmware/). RomP also recognizes `syscard1.pce`, `syscard2.pce` and `gexpress.pce` for games that use those cards.

## PC-FX

[Beetle PC-FX](https://docs.libretro.com/library/beetle_pc_fx/) needs its own `pcfx.rom` BIOS. Keep the disc under `pc-fx`, even if it uses the same CHD or CUE format as your PC Engine CDs.
