---
title: Windows blocks RomP
description: Check a Windows security warning or a missing file after extracting the ZIP.
---

## Windows protected your PC

Check where the file came from. Use the Windows ZIP from the [official RomP releases](https://github.com/RompEmu/RomP/releases/latest). An unfamiliar app can trigger a reputation warning. [Microsoft explains the different checks](https://support.microsoft.com/en-us/windows/security/windows-security/app-browser-control-in-the-windows-security-app).

If Windows reports a threat, leave the file blocked. If the computer is managed by work or school, ask the administrator about the warning. Keep Windows security checks enabled.

## Windows can't find a file

Right-click the ZIP and choose **Extract All**. Open the extracted folder and run **romp.exe** there. If you want it on your desktop, make a shortcut so the program stays with its other files.

If RomP opens but reports a missing `romp-runner.exe` when you play, check that the extracted folder contains both programs. If Windows removed a file, check **Protection history** in Windows Security for the reason.
