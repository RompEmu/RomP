# Changelog

All notable changes to Romp are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Romp uses [semantic versioning](https://semver.org/).

## [Unreleased]

### Fixed

- ScummVM games no longer try to save in the previous game's folder when you switch games or versions.
- Game Boy Advance playthroughs stay available in RomP when Argosy's built-in mGBA emulator saves your progress in a single file. Thanks to @wjyoumans for the fix in [#104](https://github.com/RompEmu/RomP/pull/104).
- RomP no longer offers to restore an earlier save from RomM when it belongs to an incompatible emulator.
- When another device updates your in-game save but leaves the same automatic save state on RomM, RomP skips that older state when you press Play. You can still load it from the game's page.

## [0.26.1] - 2026-12-30

### Fixed

- Fixed a black screen when playing ScummVM games on Linux.

### Security

- Updated the D-Bus libraries on Linux to fix issues that could make RomP stop responding or run out of memory.

## [0.26.0] - 2026-12-28

### Added

- Open the new [RomP user guide](https://rompemu.github.io/RomP/) from Help or About RomP.
- Play ScummVM adventure games from folders, ZIP files or 7z archives with a mouse, keyboard or controller. RomP installs ScummVM and its system files and syncs in-game saves with RomM. If ScummVM can't identify a game, you can use a .scummvm launcher.
- Open a game's page in RomP from a romm:// link. If your RomM server offers **Open in app**, choose it in your browser, then press **Play** in RomP. On Windows you can choose which app opens these links in General settings. On Linux, install the .deb or .rpm or add the AppImage to your applications menu.
- Adjust captured mouse speed from 10% to 300% in General settings or the in-game menu. The setting applies across systems in both windowed and full-screen play.

### Changed

- On RomM 5.5 or later, RomP now shares save state slots with RomM and Argosy. RomP renames older slots automatically. If two different states use the same slot, choose which one stays. RomP moves the other to a free slot.
- Starting RomP while it's already open brings its window forward instead of opening a second RomP.

### Fixed

- RomP now keeps save states at their full size. If an older state loads in RomP but fails in Argosy, open it in RomP and save it again in a free slot.
- Game Boy Advance, Genesis, Master System, Game Gear and SG-1000 games now load smaller in-game saves correctly. RomP could replace them with a blank or shortened save and upload it to RomM.
- When you erase a save in a Sega 32X game, the old progress no longer comes back the next time you play.
- If RomP can't read an in-game save or its size is incompatible with the emulator, it stops the game from starting and keeps the original file.

## [0.25.0] - 2026-12-20

### Added

- Play Wii U games with Cemu, switch between the TV and GamePad, remap the GamePad and sync in-game saves with RomM. RomP can fetch your disc keys from RomM's Wii U firmware folder or alongside a game. If a key is missing, you can retry after RomP checks for updates or you add the key locally.
- Choose **Show details** in the game window to see the emulator's error and recent log messages when a game fails to load or stops unexpectedly.
- Game logs now flag individual slow frames and show time spent in the emulator, waiting for the previous image and preparing the frame for display.

### Changed

- Vulkan games use asynchronous frame readback so the emulator can keep running while RomP prepares the previous frame for display.

### Fixed

- RomP adjusts frame pacing when a libretro core changes its frame rate during play.
- Pausing a game no longer skews the frame rate in the log.
- The **Sharpened 3D** look (SMAA + FSR) now works on macOS.

## [0.24.0] - 2026-12-13

### Added

- Remap controls on a picture of the controller for each supported system. Choose a button on the picture, then press the key or gamepad button to bind to it. Extra controls appear beside the picture, and the list view is still available.
- On RomM 5.5, browse server save history on a fresh install and choose or create a named playthrough with its own saves.
- Play a library translation patch or hack on a supported cartridge game through RomM 5.5. The original game and its saves stay available.
- Filter the library for games listed for two or more players, or four or more.
- Steam achievements, hidden descriptions and worldwide unlock rates appear on a game’s page when RomM 5.5.2 supplies them.

- If you own PICO-8, RomP can start your PICO-8 games in it instead of FAKE-08, for carts FAKE-08 doesn't run well. Set **Emulator** to PICO-8 under **PICO-8** in the Consoles part of Settings. RomP looks for PICO-8 where it is usually installed, and you can say where it is if it's somewhere else. It opens in a window of its own: RomP's looks, menu and save sync don't reach it, and what its games save is kept apart from FAKE-08's. Leave it with Ctrl+Q, or Alt+F4 on Windows.
- PS Vita games play, on Vita3K, straight from their zip or .vpk. RomP fetches the Vita's system software from RomM and installs it on the first play; in-game saves sync with RomM. On Apple Silicon Macs the core comes from RomP's own build, as for PS2. .pkg games aren't supported.
- RPCS3 and xemu keep themselves up to date: when you play, RomP installs a newer version first if there is one, checking once a day, and removes the old one. If the update fails, the game plays with the version you have.
- Saves that fail to reach RomM are tried again until they do, every few minutes and the next time RomP starts, also after quitting in the middle of a sync. Quitting while a save is uploading waits for it, showing which game is syncing, with a button to quit at once.
- When RomM answers but your save can't be fetched before a game, RomP asks before playing with the save on this computer instead of starting quietly. Offline, games still start straight away.
- Nintendo 3DS games play, on Azahar, CIAs included. Like the DS, the two screens open in two windows, and the mouse touches the bottom one. In-game saves sync with RomM: each game's saves go up as one zip and come back down on your other computers. Games still encrypted don't play: Azahar says they must be decrypted first.
- RomP can update itself when you downloaded it from GitHub, as the Mac zip, the Windows zip or the AppImage. When a new version is out, it asks first: Update downloads it, checks it against GitHub's checksum, puts it in place and restarts RomP. On a Mac, an update that isn't signed by me and notarized by Apple isn't installed. RomP installed with Homebrew, a .deb, an .rpm or the .tar.gz, or in a folder it can't change, still just says a new version is out.
- The AppImage can also be updated by AppImageUpdate, Gear Lever and other AppImage tools, which download only what changed. The nightly AppImage updates to the next nightly.
- Games on RomM's Videopac+ G7400 platform play, on O2EM, the emulator that already plays the Odyssey 2 and Videopac G7000. RomP starts them with the best BIOS in that platform's firmware on RomM: g7400.bin, then jopac.bin, c52.bin and o2rom.bin. ([#74](https://github.com/RompEmu/RomP/issues/74))
- Brazilian Portuguese joins the languages RomP is being translated into on [Crowdin](https://crowdin.com/project/romp), and can be chosen under Language in the General part of Settings. Strings not translated yet show in English.
- On RomM 5.5, a save from another emulator arrives converted for RomP's own, for Nintendo DS, Game Boy Advance, Mega Drive, 32X, Master System and Game Gear.
- A 32X game's save made in another emulator can be brought into RomP, as a Mega Drive one already could.
- NAOMI and Atomiswave arcade games play, on Flycast, from folders RomM 5.5 files as `naomi`, `naomi2`, `naomigd` or `atomiswave`.
- On RomM 5.5, a game's in-game save and its save states sync together. When two devices changed a save, RomP still asks which to keep, and the one not chosen stays in the game's history on RomM.
- On RomM 5.5, a game's page shows its save history, where an earlier save can be restored or pinned. Older RomM versions keep working as before, without it.
- Update RomP on every device that syncs with a RomM 5.5 server: save states no longer reach older versions of RomP there.
- Disc games kept in a zip or .7z can stay unpacked between launches, so they start at once after the first time. Turn on Keep unpacked discs in Settings; it is off by default because an unpacked disc takes as much room as the disc itself. Removing a game or turning the setting off frees the space.
- The consoles in the sidebar can be ordered by name, oldest first or newest first, under Console order in Settings. Release years come from RomM 5.5 or newer; consoles without one come last.
- New looks: Smoothed pixel art for consoles drawn in pixels, Sharpened 3D for PlayStation, N64, PS2, GameCube, Wii, Dreamcast, NAOMI, Atomiswave, Saturn, PSP, DS, 3DS and Vita games, VHS tape wherever CRT is offered, and Vector glow for the Vectrex, which now starts with it.
- The CRT look has a Signal setting, Clean or Composite; handheld screens can turn on Ghosting, which leaves a fading trace as their LCDs did; and PSP games can show the colours of the PSP's screen under Colours, Vivid as before by default.

### Changed

- Save states use the same names as RomM's own clients, so states made in RomP, Argosy and RomM's web player follow you between them. A state from a different version of the same core now loads.
- A disc game kept in a zip or .7z says "Unpacking the disc…" and how far along it is while it starts, in place of a bare "Starting…". A large disc can take a minute or more to unpack.

### Fixed

- In Settings → Players → Customize, each supported system now shows its own controller buttons, including six-button Sega pads and the Nintendo 64 C buttons. ([#83](https://github.com/RompEmu/RomP/issues/83))

- A game added to RomM as a physical copy, or one whose file has gone missing on the server, no longer offers a Download that could only fail. Its page says why there is nothing to download, and a game sent to RomP from RomM with no file is turned down with that reason. A game downloaded before its file went missing still plays.
- A save from another emulator that was uploaded to RomM as a zip is no longer copied in still zipped, where the game couldn't read it. RomP says it can't read that save and leaves yours alone. RomM 5.5 unpacks such a save itself.
- PS2 games keep the shaders they have compiled between launches, instead of compiling them again every time and stuttering in each new area. The sandbox refused the emulator's cache folder; it can now write there, and still not to the BIOS beside it. Nintendo 64 games get the same for Mupen64Plus-Next's own files. ([#72](https://github.com/RompEmu/RomP/issues/72))
- On a Mac, emulators can find the cache folder macOS keeps for each user, where graphics drivers store the shaders they have compiled. The sandbox refused the two system services that say where that folder is, so a driver could ask many times a second and never get an answer. ([#75](https://github.com/RompEmu/RomP/issues/75))
- On Linux, a graphics driver can write its shader cache when `XDG_CACHE_HOME` puts the cache folder somewhere other than `~/.cache`. The sandbox allowed only `~/.cache`.
- PS2 games on a Mac that start where you left off are given a few seconds to start first, without picture or sound, before RomP puts them back there. ARMSX2 took the saved state while the PS2 was still starting, which left some games, such as Jak and Daxter, on a black screen until they were reset. ([#73](https://github.com/RompEmu/RomP/issues/73))
- Arcade games in folders named `fbneo`, `fba` or `mame`, and Super Game Boy games in `sgb`, play again on RomM 5.5, which files them as platforms of their own.
- Save states sync beside RomM 5.5's web player: saving over or deleting a state the web player made no longer stops the sync, and its states are ordered by when they were made whatever the server's time zone. A state the web player made that RomM won't delete stays deleted on this computer.

## [0.23.1] - 2026-12-01

### Fixed

- A system installed for DOSBox Pure, such as Windows 98, starts from the disk RomM has in its DOS firmware, instead of still failing with "Unable to open OS image file" and "file is read-only!". RomP gave DOSBox Pure its settings before DOSBox Pure had listed them, so the one that keeps the disk as it is was dropped. An emulator that lists its settings late, or more than once, now keeps what RomP and you chose. ([#52](https://github.com/RompEmu/RomP/issues/52))

## [0.23.0] - 2026-11-30

### Added

- PlayStation games can run on SwanStation instead of Beetle PSX HW, chosen under **Emulator core** in the Consoles part of Settings. The memory card follows the game between the two, on RomM too, while each keeps its own save states. Achievements work best with Beetle. Thanks to @Meesayen for bringing in SwanStation.
- When this computer can open RomM's own library folder, because RomM runs on it or its library is mounted on it, RomP can play games straight from that folder instead of downloading a second copy. Choose the folder under **RomM's library on this computer** in the Storage part of Settings. A game found there shows Play at once, and its page says where it plays from; anything not found there downloads as before, and so does everything while the folder can't be opened. RomP only reads that folder; how firmly emulators are kept from writing to it depends on the system's sandbox, which is strictest on macOS. PlayStation 3 and Xbox games, and multi-disc games without a playlist of their own, are still downloaded. ([#49](https://github.com/RompEmu/RomP/issues/49))
- A system can be installed in DOSBox Pure from RomP. On a DOS game's page, the arrow beside Play offers **Play and install a system**: start a bootable install CD that way and choose Install OS in DOSBox Pure's menu. The system is then there for every DOS game on this computer; it isn't sent to RomM. ([#52](https://github.com/RompEmu/RomP/issues/52))
- Each emulator that draws through Vulkan has a **Graphics** setting in the Consoles part of Settings, to draw through OpenGL instead on a computer where Vulkan gives trouble. Vulkan stays the default, and ARMSX2 only draws through Vulkan.

### Fixed

- A system installed for DOSBox Pure, such as Windows 98, starts when its disk comes from RomM's DOS firmware, instead of failing with "Unable to open OS image file". RomP told DOSBox Pure where its files are only on one of its threads, and kept the disk from being opened. Each game now keeps what it changes in the system beside its own saves, on this computer, and the disk itself stays as RomM has it. ([#52](https://github.com/RompEmu/RomP/issues/52))
- GameCube and Wii games that lost their Vulkan graphics on some NVIDIA cards on Windows no longer keep running with a black picture and sound. When an emulator's Vulkan graphics fail, RomP switches that emulator to OpenGL, starts the game again and tells you where to change it back. The log now names the graphics driver and what failed. RomP also turns on a Vulkan feature that Dolphin uses without asking for it, a possible reason for those cards losing the device, and logs the driver's own report when a device is lost. ([#57](https://github.com/RompEmu/RomP/issues/57))
- The parts of Settings and a game's page scroll all the way to their end when descriptions wrap onto several lines.
- Mega Drive and Genesis games whose file ends in .md, as No-Intro names them, download and start, instead of failing with "nothing to launch". RomP took them for Markdown readmes. ([#64](https://github.com/RompEmu/RomP/issues/64))
- Arcade, Neo Geo and CPS games play with FinalBurn Neo, and Commodore 64 tapes open in VICE, instead of FinalBurn Neo reporting missing romsets and VICE failing to open the file. RomP told these emulators a successful seek in files had failed. ([#55](https://github.com/RompEmu/RomP/issues/55), [#56](https://github.com/RompEmu/RomP/issues/56))
- A download that drops partway carries on by itself from where it stopped, instead of ending with "Could not reach the server" until you choose to download again. RomP tries again a few times, waiting a little longer each time, and for as long as a busy server asks it to.
- A download picked up from where it stopped starts over when the game's file has changed on RomM since, instead of joining the first part of the old file to the rest of the new one.
- Signing in to a server whose certificate this computer doesn't trust says so, instead of "Could not reach the server".

## [0.22.0] - 2026-11-15

### Added

- A game with several versions in RomM (regions, revisions, demos, translations) shows once in the library, grouped the way RomM's own gallery groups it and as the version RomM picks, with the number of versions on its tile. Its page lists the versions RomM lists for it in a dropdown, and choosing one makes it your main version in RomM too, so the website and your other devices show it. Saves, states and play history stay with each version. ([#39](https://github.com/RompEmu/RomP/issues/39))
- A multi-file game that isn't a single set of discs, such as a folder of hacks of one game or of translations each with its own playlist (.m3u), has a menu on its page to choose which file or playlist it starts with, marking those already downloaded. RomP downloads only that one, with the discs a playlist names, and each keeps its own saves and save states, synced to their own slot in RomM. Discs of one playlist still play together, from one save. ([#39](https://github.com/RompEmu/RomP/issues/39)) Thanks to @Altalus for testing both of these and for the ideas.
- Controller and keyboard buttons can be set separately for each console from Settings, and a console shows only the buttons its controller has.
- The controller button that opens the game menu can be changed in the Shortcuts part of Settings to two or three buttons held together, such as L3 + R3, which keeps Guide free for Steam. Until one is chosen, Guide or Select + Start opens it. ([#46](https://github.com/RompEmu/RomP/issues/46))

### Fixed

- On a Mac, RomP connects to a RomM server by its .local name (such as romm.local) when macOS takes a few seconds to look the name up, instead of reporting that it could not reach the server. ([#51](https://github.com/RompEmu/RomP/issues/51))
- On a computer with no keychain, such as a Steam Deck in game mode, RomP keeps the RomM and RetroAchievements sign-ins in a file in its data folder that only your user account can read, instead of failing to save them. The sign-in screen says so before you sign in. ([#45](https://github.com/RompEmu/RomP/issues/45)) Thanks to @Altalus for reporting it.
- PS2 games on a Mac have a memory card to save to from the first time they're played. The emulator wouldn't make the card's folder itself, so a new game found no card inserted. Thanks to @Altalus for finding it and the fix.
- On Windows with an NVIDIA graphics card, GameCube and Wii games show their picture, instead of a black screen with sound. Where Vulkan can't give them a surface to draw to, they run with OpenGL instead. ([#42](https://github.com/RompEmu/RomP/issues/42))

## [0.21.0] - 2026-11-04

### Added

- The first time a new version of RomP opens, it shows what's new in it, with a link to the full changelog. It can be turned off there, and opened again from the About window.
- The sidebar can be resized by dragging its edge, and dragged most of the way in, it collapses to its icons. RomP remembers both.

### Fixed

- On Intel integrated graphics, games drawn through Vulkan copy each frame back from memory the CPU reads quickly, instead of memory it reads slowly, which could make them crawl ([#34](https://github.com/RompEmu/RomP/issues/34)). RomP also no longer picks a software renderer when a real GPU is there. By @aaronflorey in [#28](https://github.com/RompEmu/RomP/pull/28), their first contribution.
- RomP keeps the RomM and RetroAchievements sign-ins in one keychain item and reads it once, so when macOS asks for the keychain password, it asks once instead of twice. Sign-ins move over the first time the new version opens.

### Security

- Updated the zip library for security advisory GHSA-m665-v7pm-7grj. RomP wasn't affected, since it reads zips with only one of the library's two readers, and the problem needs both.

## [0.20.0] - 2026-10-31

### Added

- RomP follows the system's light or dark mode. Settings → General → Appearance picks light or dark instead.
- Games on more than one disc can change disc from the game menu, when the game asks for the next one. RomP opens the tray, swaps the disc and closes it, as you would on the console. Discs are ordered by the number in their names, as RomM orders them, so Disc 10 comes after Disc 2. Amiga games whose disks are each zipped get the same disk list, starting from the first disk, instead of starting from the largest zip.
- Save states can be deleted from the game's page, including where you left off. Each asks first, keeps a backup in the game's save folder, and is deleted on RomM too, unless another device has saved a newer one there since.
- A game's status can be set from its page, as in RomM: now playing, backlogged, and how far you got, from incomplete to completed 100%. It's saved on RomM, so it shows there and on your other devices, and statuses set in RomM come down with each sync. The sidebar lists the games you're playing now and your backlog.
- Controllers rumble when the game rumbles them, on each player's own controller. The game menu and pause stop it.
- Surprise me, the dice next to Refresh in the library, opens a random game from the list you're looking at, never the same one twice in a row. With a controller, press X on Xbox pads, Square on PlayStation, Y on Nintendo.

### Fixed

- Connecting a controller during a game, or one reconnecting by itself, no longer crashes RomP on macOS.
- Emulators that list their settings with translations, such as PokeMini for the Pokémon Mini, now get their settings. RomP ignored that list, so their settings were missing, and PokeMini never rumbled.
- A mouse button let go over the game menu no longer stays held in the game. Held through Restart, it stopped Amiga games booting from their disk.
- Amiga games made for the Amiga 1200, with "AGA" in their name, start on an Amiga 1200 instead of an Amiga 600, which can't run them. Others with the model in their name, such as "(A500)", get that model too, and the rest still start on an Amiga 600.
- After the computer's clock was set back, the backup RomP makes of a save before replacing it could be removed straight away instead of kept with the newest ten.

## [0.19.0] - 2026-10-24

### Added

- RomP keeps a log of each of its last five launches, including what each game's emulator reported, in a `logs` folder beside your saves. Each game's part starts at a "Playing" line and ends at a "Stopped playing" line saying how it ended. About RomP → Show log opens the folder, and Copy the last game's log copies just that game's part, to paste into a bug report. The log stays on your computer. Emulators' debug messages are left out unless RomP is started with `RUST_LOG=debug`.

### Fixed

- DOS games' in-game saves sync with RomM, so they carry over to and from Argosy. DOSBox Pure keeps them in a `.pure.zip` of its own rather than in save memory, which RomP didn't pick up.

## [0.18.1] - 2026-10-20

### Fixed

- The sound no longer speeds up and slows down for the first minute of a game, or after pausing it or switching away from its window. RomP now starts the sound buffer full enough and tops it up again on resume, and keeps its corrections too small to hear.
- Games no longer sound warbly on Windows when the emulator's sound rate isn't one the sound card uses, such as mGBA's 131072 Hz: RomP converts it to the card's own rate itself.
- PlayStation and Nintendo 64 games run at full speed on graphics cards that let the processor see their memory, such as AMD cards with Smart Access Memory, instead of a couple of frames a second.

## [0.18.0] - 2026-10-18

### Added

- PICO-8 carts play, `.p8` and `.p8.png`, on the FAKE-08 core. RomP downloads it from RompEmu's own build of FAKE-08 for macOS, Windows and Linux, since libretro doesn't build it. Carts keep their own saved progress, but there are no save states yet: FAKE-08's would bring back the screen without the game.

## [0.17.0] - 2026-10-17

### Added

- RomP can be chosen under Install on device in RomM 5.4: a game sent to it starts downloading straight away, or the next time RomP is open, with a card in the library showing its progress and a Play button when it's ready, and RomM hears whether it worked. Turn it off under Settings › RomM › Accept games sent from RomM.
- RomM 5.4's notifications, such as a finished library scan, show behind a bell in the sidebar, checked every minute. Opening them marks them read, and each can be dismissed.
- The console filter also finds consoles by the short and other names RomM 5.4 gives them, such as MD or Mega Drive for the Genesis.
- Getting back to the whole library is one step: "Clear filters" beside the heading, or in an empty view, clears the search and console filter and returns to All games, as do the RomP title in the sidebar and a second Esc in either field. Both fields also have a × to clear them.
- RomM 5.4 learns which version of each in-game save RomP holds, so its web player and other devices can tell a save unchanged here from one changed in two places.

### Fixed

- Creating or renaming a collection to a name already taken, or one that's too long, says so, instead of "the server has a newer version".

### Security

- Archives RomP unpacks can no longer place links or privileged files outside their folder (zip 9: RUSTSEC-2026-0367, RUSTSEC-2026-0368, RUSTSEC-2026-0369).

## [0.16.0] - 2026-10-16

### Added

- Games for 20 more systems play: Atari 5200, 7800, 8-bit computers and ST, Amstrad CPC, Commodore VIC-20, Plus/4, 16 and 128, Amiga CD32 and CDTV, Neo Geo CD, PC-FX, Pokémon Mini, Game & Watch, Watara Supervision, Mega Duck, Fairchild Channel F and TIC-80, plus Atari Jaguar CD on the Virtual Jaguar core that already plays Jaguar cartridges. RomP downloads each one's emulator on first play, and the BIOS files the Atari ST, Neo Geo CD, PC-FX, CD32, CDTV and Channel F need from RomM's firmware.
- A filter at the top of the sidebar finds consoles by name or RomM's short name, ignoring case and accents. It works alongside Downloaded only, and the console you picked stays selected and named while the filter hides it.
- A game RomM keeps in another emulator's own format, such as BigPEmu's .bigpimg, says so before downloading, along with the formats that would play. When an emulator can't play a game's file type, RomP now says which types it plays instead of passing the emulator a file it can't read.

### Fixed

- Zipped ZX Spectrum games start instead of stopping at the Sinclair screen. Emulators that open zips but don't start what's in them now get the game unpacked, which also lets zipped Atari 8-bit and Amstrad CPC games boot.
- Games that are archives under another name, such as Game & Watch games, download instead of failing as corrupted.
- With the Platforms section collapsed, the library's heading names the selected console instead of saying "Games".
- Amiga games run with the immediate blitter RomP meant to turn on: the setting used a value PUAE doesn't accept, so it never applied.

## [0.15.0] - 2026-10-12

### Added

- RomP comes as a .deb for Debian and Ubuntu and an .rpm for Fedora and openSUSE, beside the AppImage. They install the libraries RomP needs, and when a newer RomP is out, it offers the same kind of package.
- The AppImage describes RomP to Linux software centers and AppImage catalogs, with a summary, screenshots and links.

### Fixed

- The Linux AppImage starts on systems without libxkbcommon-x11, such as minimal installs, instead of closing straight away. It now brings its own copy.

## [0.14.0] - 2026-10-12

### Added

- RomP tells you when a newer version is out, with a link to the download for your computer and to what's new. It checks GitHub at most once a day, and you can skip a version or turn the check off in Settings. When Homebrew installed RomP, it says to run `brew upgrade romp` instead.

## [0.13.1] - 2026-10-11

### Fixed

- A game whose save didn't come down from RomM before 0.13.0, and that has since started a fresh save, is no longer stuck with it: when the save here and RomM's differ and RomP can't tell which is newer, it asks which to keep, as it does for any conflict. RomP now decides each sync from the save here, its newest on RomM and the one it last synced, instead of relying on RomM's sync answer, which can miss a save or offer another emulator's.

## [0.13.0] - 2026-10-08

### Added

- A game's page shows its in-game save beside its save states, and whether it's synced with RomM, waiting to sync, or on RomM and coming down when you play.
- When RomM only has a game's in-game save from another emulator, such as another app's GBA save, the game's page offers to use it. RomP uses another emulator's save only when you choose it there. This is offered for NES, SNES, Game Boy, Game Boy Advance, Genesis, Master System, Game Gear, DS, PlayStation and PS2 games, whose saves carry over between emulators.

### Fixed

- GameCube and Wii games show their picture, instead of a black screen with sound.
- A game whose in-game save is on RomM but not on this computer gets it when it starts, including a save this computer uploaded before, instead of starting with no save or with an older one from another app.

## [0.12.0] - 2026-10-07

### Added

- RomP speaks French, Spanish, German and Arabic, translated on [Crowdin](https://crowdin.com/project/romp). It follows the system's language, or the one picked in Settings → General → Language. In Arabic the interface reads right to left.

### Changed

- Text uses the Inter font, the same on every system, and IBM Plex Sans Arabic in Arabic.

### Fixed

- Saturn games downloaded as a zip of a CD image load their disc, instead of the Saturn starting with an empty drive.

### Security

- xemu and RPCS3 downloads are checked against the checksum GitHub publishes for them, and the Xbox hard disk image against a known one; a download that doesn't match isn't installed. By @gantoine in [#12](https://github.com/RompEmu/RomP/pull/12).
- The Linux AppImage is built with fixed, checksum-checked versions of appimagetool and its runtime, instead of their latest builds. By @gantoine in [#11](https://github.com/RompEmu/RomP/pull/11).

## [0.11.1] - 2026-10-04

### Fixed

- The Linux AppImage and tarball start on Linux systems from Ubuntu 22.04 and Debian 12 on, instead of needing the newest ones. The AppImage is now named without "linux", as AppImages are.

## [0.11.0] - 2026-10-04

### Added

- Controller hints, the button list in Settings and the game menu use the controller's own names: A and B on Xbox controllers, the Cross and Circle symbols on PlayStation ones, A and B in their places on Nintendo ones.
- Each controller can be given another kind's button labels, in its button list in Settings, for controllers that say they're another kind, such as 8BitDo's in their macOS mode.

### Changed

- Menus confirm with the bottom button and go back with the right one, as Steam does, except on Nintendo controllers, which keep A on the right. Menus also stay put when a game's buttons are remapped.

### Fixed

- Save states can be saved and loaded with a controller in the game menu: the controller moves between each slot's Save and Load buttons and presses the chosen one.
- Matching button labels on Nintendo systems no longer swaps A and B on Nintendo controllers, which already have them in place.

- Controllers that macOS looks after itself, such as the Switch Pro Controller over Bluetooth, now work in games and menus instead of showing as connected but doing nothing. RomP reads controllers through SDL now, which also knows more controllers on every system. Button layouts and player choices carry over, except for Xbox controllers on Windows, which need their player chosen again once.

## [0.10.0] - 2026-10-02

### Added

- Command-W on a Mac, or Control-W on Windows and Linux, closes the game, the same as its window's close button.

### Changed

- Hardcore mode is off, and its setting hidden, until RetroAchievements adds RomP to its approved emulators. RetroAchievements doesn't accept hardcore unlocks from emulators it hasn't approved, and only considers ones that have been public for six months.
- Nintendo DS games play in melonDS DS instead of DeSmuME. Their saves now sync with RomM as .sav files, the same as standalone melonDS. Existing DeSmuME saves become melonDS saves the first time RomP looks at them; DeSmuME's save and save states, which melonDS can't load, are kept in the game's backup folder.
- PSP games no longer offer the handheld screen look or its colours. The PSP draws at several times its screen's resolution, where the screen's pixel grid turned into a pattern.
- Consoles without a chosen look start with sharp pixels, even if the Sharp pixels switch removed in 0.9.0 was off.

### Fixed

- Play from here starts from the chosen save state even if Play is pressed while the game is getting ready.
- Play from here is off in hardcore mode, with a note saying so, instead of quietly starting from the beginning.
- The CRT's TV screen looks the same after switching to Monitor and back during a game.
- Games show their picture plainly instead of a black window on computers where shaders can't run.
- Games play without sound instead of failing to start on computers with no sound output, such as over Remote Desktop.
- On Windows, games in a zip or 7z now load on cores that need the file itself, such as VICE and DOSBox Pure.
- Game Boy Color games show their colours on the handheld screen instead of a Game Boy Pocket's olive tint.
- Atari 2600 games load again with the current Stella, which only finds games through the file access RetroArch gives cores. RomP now gives cores that too.
- A Mac no longer dozes off or slows the game window down while you play with a controller, which macOS doesn't count as using the computer.

## [0.9.0] - 2026-10-02

### Added

- Save states with pictures. Save states in the game menu shows your four slots with a picture of the moment you saved and when that was, and the game's page lists your save states with a Play from here button. Pictures sync with RomM along with the states.
- Play time on each game's page: how long you've played across every device, how many sessions, and when you last played. Romp asks you once to pair again with RomM for the permission this needs.
- Looks for every console: a CRT, the screen of each handheld, sharp pixels that stay evenly sized at any window size, or smooth pixels, drawn with the best shaders from RetroArch's collection. Each console starts with the screen it was played on, and Look in the game menu changes it live. The CRT can be a TV or a monitor, with settings for curvature, scanlines and mask.
- Genesis, Sega CD, 32X and Saturn games blend their checkerboard dithering into the transparency it stood for on a TV.
- Game Boy Color, Game Boy Advance, DS and PSP games show the colours their screens did, and Game Boy games can show a Game Boy Pocket screen, the original green one, or a modern backlit one.
- A Looks tab in Settings to choose each console's look outside a game.
- Achievement popups can be quiet or off, in Settings or from the Achievements panel in the game menu. Quiet keeps unlock popups and shows progress only at 25%, 50% and 75%, at most once a minute; everything else, or everything when off, is a brief note in the corner. Popups and notes can sit in any corner of the screen.
- The Achievements panel in the game menu lists what you unlocked and how far along you got while playing first.

### Changed

- Achievement popups are quiet by default and appear in the top-right corner instead of the top centre.
- The Sharp pixels switch in Settings is replaced by each console's look in the Looks tab, where the Xbox's sharp or smooth scaling is set too.

## [0.8.0] - 2026-10-01

### Added

- RetroAchievements. Sign in under Settings → Account to earn achievements as you play, with a popup and badge for each unlock. Romp keeps RetroAchievements' sign-in token in the keychain, never your password, and only the app talks to RetroAchievements, never the sandboxed emulator.
- An Achievements list in the game menu, and an Achievements section on each game's page with every badge and what you've earned.
- Leaderboards, with a counter in the corner of the game window during an attempt, along with challenge icons and progress toward an achievement.
- Hardcore mode, under Settings → Account. While it's on, games start fresh and save states can't be loaded, and an emulator setting RetroAchievements doesn't allow turns it off for that game with a note saying why. RetroAchievements counts hardcore unlocks from Romp once it has reviewed Romp; until then they count as casual.
- Save states remember achievement progress, and achievements earned while RetroAchievements can't be reached are sent later, even after Romp restarts.

### Changed

- After you play, RomM refreshes your RetroAchievements progress. If you're signed in to RetroAchievements, Romp asks you once to pair again with RomM for the permission this needs.

## [0.7.0] - 2026-09-30

### Added

- PS3 games play through RPCS3, which Romp downloads the first time along with the PS3 system software from RomM's firmware. Games can be folders or ISOs, or a zip or 7z of one, which Romp unpacks after downloading. RPCS3 follows Romp's fullscreen, volume and controller settings, and keeps its own settings and saves apart from any RPCS3 you installed yourself.
- RomM learns how long you play each game, and shows the game you're playing right now. Play time recorded offline uploads the next time Romp reaches the server.
- A "For you" list in the sidebar with games RomM recommends from what you've played. A recommended game's page says why it was picked.
- Screenshots. Press F12 or choose Take screenshot in the game menu. Romp keeps them with the game's saves, uploads them to your RomM gallery, and shows them first on the game's page.
- The keyboard shortcuts for pause, save and load state, save slots, full screen and screenshots can be changed under Settings → Players → Shortcuts, including to combinations such as Ctrl+S. Esc always opens the game menu.

### Changed

- On Windows and Linux, GameCube, Wii, PSP, Dreamcast, PlayStation, N64 and PS2 games draw through Vulkan when the computer has a working Vulkan driver, and through OpenGL otherwise. N64 gets the accurate paraLLEl-RDP renderer, and the resolution settings in the Consoles tab.
- Dependencies are up to date.

### Fixed

- PlayStation games drawn through Vulkan show the right colors again instead of a doubled, green picture. Newer builds of the PlayStation emulator hand over 16-bit and other image formats, which Romp now converts.
- Games RomM hasn't hashed, such as large PS3 ISOs, no longer fail to download with "the downloaded file is corrupted". Romp checks their size instead.

## [0.6.0] - 2026-09-29

### Added

- A Licenses tab in the About window, with the license of Romp and of every emulator it downloads.
- Resolution settings on Macs for N64, GameCube and Wii, PlayStation, PSP and Dreamcast, and a 4x choice for PS2. They default to 2x, or 3x for PSP.
- PS2 memory cards sync with RomM like other in-game saves, and follow a game between ARMSX2 on a Mac and PCSX2 on Windows or Linux.

### Changed

- The About window is roomier and easier to read, and says who makes Romp.
- The audio library and other dependencies are up to date.

### Fixed

- PS2 games on Windows and Linux can save to their memory card. Each game now gets its own card in its save folder.
- The last options on long Settings tabs are no longer cut off.

## [0.5.0] - 2026-09-29

### Changed

- PS2 games play with ARMSX2 on Macs, in place of Play!. It needs a PS2 BIOS in the platform's firmware on your RomM server.
- Romp updates ARMSX2 when a newer build is published.
- PS2 games on Macs render at three times their native resolution, with 16x anisotropic filtering.
- Save states are stored at their real size. ARMSX2's shrink from 68 MB to a few MB.
- On Macs, GameCube, Wii, PSP, Dreamcast and PlayStation games draw through Vulkan instead of Apple's outdated OpenGL.
- N64 games on Macs use the accurate paraLLEl-RDP renderer through Vulkan, in place of the slow software renderer.

### Added

- A Consoles tab in Settings, starting with PS2 resolution, anisotropic filtering and widescreen patches.

### Fixed

- PS2 games on Macs can save to their memory card, and pick up where you left off.

## [0.4.0] - 2026-09-28

### Added

- Linux releases include an AppImage alongside the tarball.
- Games are sandboxed on Windows: the emulator can't start other programs or use the clipboard, and can only write to the game's save folder.
- Game windows open where you last left them, with their size, for each console. The Nintendo DS touch screen window is remembered separately.

### Changed

- Esc closes the About and remap windows. While a key is being remapped, Esc cancels just that key.

## [0.3.0] - 2026-09-28

Tagged but not published as a download. Its changes ship in 0.4.0.

### Added

- Windows builds, published with every release and nightly.
- PS2 games play with PCSX2 on Windows and Linux. It needs a PS2 BIOS in the platform's firmware on your RomM server. Macs keep using Play!.

### Changed

- On Windows, games and saves are stored in `%LOCALAPPDATA%\Romp`.

### Fixed

- Games no longer close as soon as they start on Windows.

## [0.2.0] - 2026-09-28

### Added

- A short welcome guide on first launch that helps you connect to your RomM server.

## [0.1.0] - 2026-09-28

First release, for macOS and Linux.

### Added

- Connect to a RomM 5.0 or newer server and approve Romp by scanning a code or opening a link.
- Browse your library by platform, favorites, collections and recently played, with search, sorting and covers in each console's box shape.
- Game pages with details, screenshots and similar games, and editing of favorites and collections.
- Download games to play them, including offline, with resumable, verified downloads and multi-disc sets.
- Emulator cores and BIOS files installed automatically, with each game running in its own sandboxed process.
- Original Xbox games through xemu.
- In-game saves and save states synced with RomM before and after play, with a choice when both sides changed.
- An in-game menu with pause, restart, save slots, volume and full screen.
- Multiple players with gamepads, remappable keys and buttons, and controller navigation of the whole app.
- Keyboard and mouse for computer systems, and light guns and other accessories per port.
- Two windows for Nintendo DS screens, and rotated screens for vertical arcade games.
- Interface sizes of 1x, 1.5x and 2x, and the window, last view and scroll position remembered between runs.

[Unreleased]: https://github.com/RompEmu/RomP/compare/v0.26.1...HEAD
[0.26.1]: https://github.com/RompEmu/RomP/compare/v0.26.0...v0.26.1
[0.26.0]: https://github.com/RompEmu/RomP/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/RompEmu/RomP/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/RompEmu/RomP/compare/v0.23.1...v0.24.0
[0.23.1]: https://github.com/RompEmu/RomP/compare/v0.23.0...v0.23.1
[0.23.0]: https://github.com/RompEmu/RomP/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/RompEmu/RomP/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/RompEmu/RomP/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/RompEmu/RomP/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/RompEmu/RomP/compare/v0.18.1...v0.19.0
[0.18.1]: https://github.com/RompEmu/RomP/compare/v0.18.0...v0.18.1
[0.18.0]: https://github.com/RompEmu/RomP/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/RompEmu/RomP/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/RompEmu/RomP/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/RompEmu/RomP/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/RompEmu/RomP/compare/v0.13.1...v0.14.0
[0.13.1]: https://github.com/RompEmu/RomP/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/RompEmu/RomP/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/RompEmu/RomP/compare/v0.11.1...v0.12.0
[0.11.1]: https://github.com/RompEmu/RomP/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/RompEmu/RomP/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/RompEmu/RomP/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/RompEmu/RomP/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/RompEmu/RomP/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/RompEmu/RomP/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/RompEmu/RomP/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/RompEmu/RomP/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/RompEmu/RomP/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/RompEmu/RomP/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/RompEmu/RomP/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/RompEmu/RomP/releases/tag/v0.1.0
