# Privacy

RomP is a desktop app. It has no servers of its own, no accounts of its own, no analytics, no crash reporting and no ads. Nothing about you or how you use RomP is sent to its developers.

The RomP website and user guide use [GoatCounter](https://www.goatcounter.com/) to count page views in your browser.

## What RomP sends, and where

RomP only talks to these services, and only to do what you ask of it:

| Service | When | What it receives |
|---|---|---|
| Your RomM server | While you use your library | Your sign-in, the requests for your library, covers and games, your saves, save states and screenshots, play sessions and play time, and a device name made of "RomP on" and your computer's name |
| RetroAchievements (retroachievements.org) | Only after you sign in to it in Settings | Your username, a sign-in token, which game you're playing (by the game file's hash), the achievements you unlock, leaderboard scores and what you're doing in the game ("rich presence") |
| libretro buildbot (buildbot.libretro.com) | When RomP installs or updates an emulator, or system files one needs | A request for that file |
| GitHub (github.com) | Once a day, to check for a newer RomP, unless you turn this off in Settings. When RomP installs or updates the PS2 emulator on macOS, xemu or RPCS3 | A request for that release |

Every request also carries your IP address and a short description of the app, such as `Romp/0.9.0 (macOS)`, as any internet request does. Each of these services handles that under its own privacy policy: [RetroAchievements](https://retroachievements.org/privacy), [GitHub](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement), and for your RomM server, whoever runs it.

Emulators run in a sandbox. On macOS it also stops them reaching the internet. On Windows and Linux it limits which files they can change, but not their network access. Achievement requests from a game go through the app, which only sends them to RetroAchievements. xemu and RPCS3 run as their own programs, outside RomP's sandbox.

## What RomP keeps on your computer

- **Sign-in tokens** for your RomM server and RetroAchievements, in your system's keychain or credential store. RomP never stores your passwords.
- **A log of what RomP did**, for the last five launches, in the `logs` folder inside the folder below. It can include your server's address, game names and folder paths, never your sign-in tokens or passwords, and RomP never sends it anywhere. About RomP → Show log opens it, so you can attach it to a bug report if you choose to.
- **Your library list, downloaded games, saves, save states, screenshots and settings**, in `~/Library/Application Support/Romp` on macOS, `%LOCALAPPDATA%\Romp` on Windows and `~/.local/share/Romp` on Linux.
- **On Windows, registry entries for `romm://` links.** If no other app handles these links, RomP registers itself under `HKEY_CURRENT_USER\Software\Classes\romm`. If another app handles them, RomP asks before opening Default Apps. To list RomP there, it adds `Classes\RomP.romm`, `RomP\Capabilities` and a `RomP` entry in `RegisteredApplications`, all under `HKEY_CURRENT_USER\Software`. You choose which app to use in Windows.

They stay until you remove them. Signing out of RomM in Settings removes its token and the library list. Signing out of RetroAchievements removes its token. Deleting the folder above removes the rest of RomP's files. On Windows, the registry entries stay until you remove them.

## Your rights

RomP's developers hold no data about you, so there's nothing for them to show, correct or delete under the GDPR or similar laws. For data held by your RomM server, ask whoever runs it. For RetroAchievements, see its privacy policy.

## Changes

Changes to this policy are part of RomP's source history, and each release's notes mention them.

## Contact

Questions about privacy can go to [RomP's issues on GitHub](https://github.com/RompEmu/RomP/issues).
