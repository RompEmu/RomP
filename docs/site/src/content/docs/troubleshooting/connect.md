---
title: I can't connect to RomM
description: Check the server address, a connection timeout or a sign-in code that expired.
---

Open RomM in a browser on the computer where you're setting up RomP. If you can see your library, enter the address of the RomM home page in RomP. Include `https://` or `http://` and any port number. Leave off the part that opens a particular game.

## Could not reach the server

If the browser can't reach RomM either, check that the server is running and that you're on the right network. A home server may only be available on your home Wi-Fi or through a VPN.

If RomM runs on another machine, use that machine's name or address. On your laptop, `localhost` points to the laptop itself.

On a Mac, a name ending in `.local` can take a few seconds to look up. If an older copy of RomP times out while the browser eventually connects, [update RomP](../../getting-started/install/) and try again.

## That doesn't look like a RomM server

Check what opens at the address you entered. If it's a dashboard or a separate sign-in page, ask whoever runs the server for the address that opens RomM directly.

If you run RomM behind a reverse proxy, check that it forwards RomM's API requests too. A proxy sign-in page in place of an API response can stop RomP from recognizing the server.

## This computer doesn't trust the server's certificate

Check the spelling of the server name and ask the server owner to check the certificate for that address. If your browser shows a certificate warning, resolve it before signing in.

## The code expired

Choose **Try again**. Close the old approval page and use **Open in browser** or scan the new code. Check that the codes match before approving this computer.

If the message says the server doesn't support device sign-in, check that it's running RomM 5.0 or later. See [Connect to RomM](../../getting-started/connect/).
