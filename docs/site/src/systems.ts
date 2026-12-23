type Firmware = 'Required' | 'Optional' | 'Some games' | 'None' | 'Automatic';

interface System {
  name: string;
  emulator: string;
  platforms: string;
  firmware: Firmware;
  guide: string;
  artwork: string;
}

function system(name: string, emulator: string, platforms: string, firmware: Firmware, guide: string, artwork: string): System {
  return { name, emulator, platforms, firmware, guide, artwork };
}

export const systems = {
  Nintendo: [
    system('NES and Famicom', 'Nestopia UE', 'nes famicom', 'None', 'nintendo/#nes-and-famicom', 'nes'),
    system('Famicom Disk System', 'Nestopia UE', 'fds', 'Required', 'nintendo/#famicom-disk-system', 'famicom'),
    system('Super Nintendo and Super Famicom', 'Snes9x', 'snes sfam', 'Some games', 'nintendo/#super-nintendo-and-super-famicom', 'snes'),
    system('Nintendo 64', 'Mupen64Plus-Next', 'n64', 'None', 'nintendo/#nintendo-64', 'n64'),
    system('Game Boy, Game Boy Color and Super Game Boy', 'mGBA', 'gb gbc sgb', 'Optional', 'game-boy/#game-boy-color-and-advance', 'gbc'),
    system('Game Boy Advance', 'mGBA', 'gba', 'Optional', 'game-boy/#game-boy-color-and-advance', 'gba'),
    system('Nintendo DS', 'melonDS DS', 'nds', 'Optional', 'nintendo-ds/#nintendo-ds', 'nds'),
    system('Nintendo 3DS and New 3DS', 'Azahar', '3ds new-nintendo-3ds', 'None', 'nintendo-ds/#nintendo-3ds', '3ds'),
    system('GameCube', 'Dolphin', 'ngc', 'Automatic', 'gamecube/#gamecube', 'ngc'),
    system('Wii', 'Dolphin', 'wii', 'Automatic', 'gamecube/#wii', 'wii'),
    system('Wii U', 'Cemu', 'wiiu', 'Some games', 'wii-u/', 'wiiu'),
    system('Game & Watch', 'Game & Watch', 'g-and-w', 'None', 'game-boy/#game-and-watch', 'gw'),
    system('Pokemon Mini', 'PokeMini', 'pokemon-mini', 'Optional', 'game-boy/#pokemon-mini', 'pmini'),
    system('Virtual Boy', 'Beetle VB', 'virtualboy', 'None', 'game-boy/#virtual-boy', 'virtualboy'),
  ],
  Sony: [
    system('PlayStation (PS1)', 'Beetle PSX HW or SwanStation', 'psx', 'Required', 'playstation/', 'psx'),
    system('PlayStation 2', 'PCSX2 or ARMSX2', 'ps2', 'Required', 'playstation-2/', 'ps2'),
    system('PlayStation 3', 'RPCS3', 'ps3', 'Required', 'playstation-3/', 'ps3'),
    system('PSP', 'PPSSPP', 'psp', 'Automatic', 'playstation-portable/#psp', 'psp'),
    system('PS Vita', 'Vita3K', 'psvita', 'Required', 'playstation-portable/#ps-vita', 'psvita'),
  ],
  Microsoft: [
    system('Xbox', 'xemu', 'xbox', 'Required', 'xbox/', 'xbox'),
  ],
  Sega: [
    system('Mega Drive and Genesis', 'Genesis Plus GX', 'genesis', 'Optional', 'sega/#mega-drive-and-genesis', 'genesis'),
    system('Master System, Game Gear and SG-1000', 'Genesis Plus GX', 'sms gamegear sg1000', 'Optional', 'sega/#master-system-game-gear-and-sg-1000', 'sms'),
    system('Sega CD and Mega CD', 'Genesis Plus GX', 'segacd', 'Required', 'sega/#sega-cd-and-mega-cd', 'genesis'),
    system('32X', 'PicoDrive', 'sega32', 'None', 'sega/#sega-32x', 'genesis'),
    system('Saturn', 'Beetle Saturn', 'saturn', 'Required', 'sega/#saturn', 'saturn'),
    system('Dreamcast', 'Flycast', 'dc', 'Optional', 'sega/#dreamcast', 'dc'),
  ],
  Arcade: [
    system('Arcade and CPS 1, 2 and 3', 'FinalBurn Neo', 'arcade cps1 cps2 cps3 fbneo fba mame mame-advmame', 'Some games', 'arcade/#arcade-and-cps', 'arcade'),
    system('Neo Geo AES and MVS', 'FinalBurn Neo', 'neogeoaes neogeomvs', 'Required', 'arcade/#neo-geo-aes-and-mvs', 'aes'),
    system('Neo Geo CD', 'NeoCD', 'neo-geo-cd', 'Required', 'arcade/#neo-geo-cd', 'neocd'),
    system('NAOMI, NAOMI 2, GD-ROM and Atomiswave', 'Flycast', 'naomi naomi2 naomigd atomiswave', 'Some games', 'arcade/#naomi-and-atomiswave', 'arcade'),
  ],
  Atari: [
    system('Atari 2600', 'Stella', 'atari2600', 'None', 'atari/#atari-2600', 'joystick'),
    system('Atari 5200', 'a5200', 'atari5200', 'Optional', 'atari/#atari-5200', 'atari5200'),
    system('Atari 7800', 'ProSystem', 'atari7800', 'Optional', 'atari/#atari-7800', 'atari7800'),
    system('Jaguar and Jaguar CD', 'Virtual Jaguar', 'jaguar atari-jaguar-cd', 'Optional', 'atari/#jaguar-and-jaguar-cd', 'jaguar'),
    system('Lynx', 'Beetle Lynx', 'lynx', 'Required', 'atari/#lynx', 'lynx'),
    system('Atari 8-bit and XEGS', 'Atari800', 'atari800 atari8bit atari-xegs', 'Some games', 'atari/#atari-8-bit-and-xegs', 'comp'),
    system('Atari ST', 'Hatari', 'atari-st', 'Required', 'atari/#atari-st', 'comp'),
  ],
  NEC: [
    system('PC Engine and TurboGrafx-16', 'Beetle PCE Fast', 'tg16', 'None', 'nec/#pc-engine-and-turbografx-16', 'avenue'),
    system('SuperGrafx', 'Beetle SuperGrafx', 'supergrafx', 'None', 'nec/#supergrafx', 'avenue'),
    system('PC Engine CD and TurboGrafx-CD', 'Beetle PCE', 'turbografx-cd', 'Required', 'nec/#pc-engine-cd-and-turbografx-cd', 'avenue'),
    system('PC-FX', 'Beetle PC-FX', 'pc-fx', 'Required', 'nec/#pc-fx', 'pcfx'),
  ],
  'Home computers': [
    system('Amiga', 'PUAE', 'amiga', 'Some games', 'amiga/#amiga', 'comp'),
    system('Amiga CD32', 'PUAE', 'amiga-cd32', 'Required', 'amiga/#cd32', 'cd32'),
    system('Commodore CDTV', 'PUAE', 'commodore-cdtv', 'Required', 'amiga/#cdtv', 'cd32'),
    system('Commodore 64', 'VICE x64sc', 'c64', 'None', 'computers/', 'comp'),
    system('Commodore 128', 'VICE x128', 'c128', 'None', 'computers/', 'comp'),
    system('VIC-20', 'VICE xvic', 'vic-20', 'None', 'computers/', 'comp'),
    system('Commodore Plus/4 and 16', 'VICE xplus4', 'c-plus-4 c16', 'None', 'computers/', 'comp'),
    system('Amstrad CPC', 'Caprice32', 'acpc', 'None', 'computers/#amstrad-cpc', 'gxpad'),
    system('DOS', 'DOSBox Pure', 'dos', 'None', 'dos/', 'gravis'),
    system('MSX, MSX2 and MSX2+', 'blueMSX', 'msx msx2 msx2plus', 'Automatic', 'computers/#msx-msx2-and-msx2', 'genesis'),
    system('ZX Spectrum', 'Fuse', 'zxs', 'None', 'computers/#zx-spectrum', 'comp'),
    system('ScummVM', 'ScummVM', 'scummvm', 'Automatic', 'scummvm/', 'psx'),
  ],
  'Other consoles and handhelds': [
    system('ColecoVision', 'Gearcoleco', 'colecovision', 'Required', 'classic/#colecovision', 'coleco'),
    system('Intellivision', 'FreeIntv', 'intellivision', 'Required', 'classic/#intellivision', 'intv'),
    system('Odyssey 2 and Philips Videopac', 'O2EM', 'odyssey-2 videopac-g7400', 'Required', 'classic/#odyssey-2-and-videopac', 'odyssey'),
    system('Fairchild Channel F', 'FreeChaF', 'fairchild-channel-f', 'Required', 'classic/#fairchild-channel-f', 'channel'),
    system('Vectrex', 'Vecx', 'vectrex', 'None', 'classic/#vectrex', 'vectrex'),
    system('3DO', 'Opera', '3do', 'Required', 'classic/#3do', '3do'),
    system('Philips CD-i', 'SAME CDi', 'philips-cd-i', 'Required', 'classic/#philips-cd-i', 'cdi'),
    system('Bandai WonderSwan and Color', 'Beetle WonderSwan', 'wonderswan wonderswan-color', 'None', 'handhelds/#wonderswan-and-wonderswan-color', 'wsc'),
    system('SNK Neo Geo Pocket and Pocket Color', 'Beetle NeoPop', 'neo-geo-pocket neo-geo-pocket-color', 'None', 'handhelds/#neo-geo-pocket-and-pocket-color', 'ngpc'),
    system('Mega Duck and Cougar Boy', 'SameDuck', 'mega-duck-slash-cougar-boy', 'None', 'handhelds/#mega-duck-and-cougar-boy', 'megaduck'),
    system('Watara Supervision', 'Potator', 'supervision', 'None', 'handhelds/#watara-supervision', 'supervision'),
    system('PICO-8', 'FAKE-08 or PICO-8', 'pico', 'None', 'fantasy/#pico-8', 'pico'),
    system('TIC-80', 'TIC-80', 'tic-80', 'None', 'fantasy/#tic-80', 'tic-80'),
  ],
};
