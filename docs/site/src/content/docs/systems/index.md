---
title: Supported systems
description: Find the emulator RomP uses for each console, computer or arcade game.
---

RomP downloads the emulator the first time you play. Some games also need [BIOS or firmware files](../guides/firmware/).

| System | Emulator |
|---|---|
| Arcade, including Neo Geo and CPS 1 to 3 | FinalBurn Neo |
| Amstrad CPC | Caprice32 |
| Atari 2600 | Stella |
| Atari 5200 | a5200 |
| Atari 7800 | ProSystem |
| Atari 8-bit computers and XEGS | Atari800 |
| Atari Jaguar and Jaguar CD | Virtual Jaguar |
| Atari Lynx | Beetle Lynx |
| Atari ST | Hatari |
| Bandai WonderSwan and WonderSwan Color | Beetle WonderSwan |
| ColecoVision | Gearcoleco |
| Commodore 64 | VICE x64sc |
| Commodore 128 | VICE x128 |
| Commodore VIC-20 | VICE xvic |
| Commodore Plus/4 and 16 | VICE xplus4 |
| Commodore Amiga, Amiga CD32 and CDTV | PUAE |
| DOS | DOSBox Pure |
| Fairchild Channel F | FreeChaF |
| Intellivision | FreeIntv |
| Magnavox Odyssey 2 and Philips Videopac | O2EM |
| Mega Duck / Cougar Boy | SameDuck |
| MSX, MSX2 and MSX2+ | blueMSX |
| NEC PC Engine / TurboGrafx-16 | Beetle PCE Fast |
| NEC PC Engine CD / TurboGrafx-CD | Beetle PCE |
| NEC SuperGrafx | Beetle SuperGrafx |
| NEC PC-FX | Beetle PC-FX |
| Nintendo Entertainment System, Famicom and Famicom Disk System | Nestopia UE |
| Super Nintendo and Super Famicom | Snes9x |
| Nintendo 64 | Mupen64Plus-Next |
| Game Boy, Game Boy Color and Game Boy Advance | mGBA |
| Nintendo DS | melonDS DS |
| Nintendo 3DS | Azahar |
| Nintendo GameCube and Wii | Dolphin |
| [Nintendo Wii U](wii-u/) | [Cemu](https://docs.libretro.com/library/cemu/) |
| Nintendo Virtual Boy | Beetle VB |
| Nintendo Game & Watch | Game & Watch |
| Nintendo Pokemon Mini | PokeMini |
| Philips CD-i | SAME CDi |
| 3DO | Opera |
| [ScummVM adventure games](scummvm/) | [ScummVM](https://docs.libretro.com/library/scummvm/) |
| Sega Master System, Genesis / Mega Drive, Game Gear, Sega CD and SG-1000 | Genesis Plus GX |
| Sega 32X | PicoDrive |
| Sega Saturn | Beetle Saturn |
| Sega Dreamcast, NAOMI and Atomiswave | Flycast |
| SNK Neo Geo CD | NeoCD |
| SNK Neo Geo Pocket and Pocket Color | Beetle NeoPop |
| Sony PlayStation | Beetle PSX HW, or SwanStation |
| Sony PlayStation 2 | PCSX2 on Windows and Linux, [ARMSX2](https://github.com/RompEmu/ARMSX2) on macOS |
| Sony PlayStation 3 | RPCS3 |
| Sony PSP | PPSSPP |
| Sony PlayStation Vita | Vita3K, [our build](https://github.com/RompEmu/vita3k-libretro) on macOS |
| PICO-8 | [FAKE-08](https://github.com/RompEmu/fake-08), or your own copy of PICO-8 |
| TIC-80 | TIC-80 |
| Vectrex | Vecx |
| Watara Supervision | Potator |
| Microsoft Xbox | xemu |
| ZX Spectrum | Fuse |

## Emulator choices

Under **Consoles** in **Settings**, look for **Emulator core** to choose between emulators for the same system. If you own PICO-8, set **Emulator** under **PICO-8** to **PICO-8** to open games in your copy.

Most emulators run as [libretro](https://www.libretro.com) cores. xemu and RPCS3 run as separate apps. RomP provides its own builds of ARMSX2 and FAKE-08 and its own build of Vita3K for Apple silicon.

## Graphics

Dolphin, PPSSPP, Flycast, Beetle PSX HW, SwanStation, Mupen64Plus-Next and the PS2 emulators use Vulkan when available. On macOS, RomP includes MoltenVK for this.

If Vulkan fails, RomP can restart the game with OpenGL. For these emulators except ARMSX2, you can also choose OpenGL under **Graphics** in the console settings.
