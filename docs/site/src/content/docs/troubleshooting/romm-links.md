---
title: RomM links aren't working
added: unreleased
description: Find the Open in app button, change the app that opens a link or check why the wrong game appears.
---

## I can't see Open in app

RomM 5.5.2 and earlier don't have this button. If your server supports it, [turn it on in this browser](../../guides/romm-links/#turn-on-the-button-in-romm). RomM only shows the button for games with a file on the server. A physical copy can have a cover and no file.

## Nothing happens or another app opens

Check that your browser allows RomM to open an app. Follow the [setup instructions for your computer](../../guides/romm-links/#set-up-romp). On Linux, check whether RomP is in your applications menu. On Windows, check which app opens **ROMM** links in **Default Apps**.

If RomP is already open, look in its library window. Finish signing in or answer any prompt about your saves. If you clicked several links while waiting, RomP opens the last one.

## The wrong game opens

A link like `romm://play/123` tells RomP to look up game 123 on the server it's connected to. Another server may use 123 for a different game. The link doesn't switch servers or select a save.

In RomP, open **Settings** and choose **Account**. Compare **Server** with the address you use in your browser.

## Couldn't find this game in your library

RomP refreshes the library if it can't find the game. Check that you can see the game in RomM with the same account and on the same server. If it's still missing, [check the game version and library scan](../missing-games/).

## Couldn't refresh your library to open this game

[Check your connection to RomM](../connect/), then choose **Open in app** again.
