These shaders come from RetroArch's slang shader collection,
https://github.com/libretro/slang-shaders at commit 0b3ff0b, and keep their own licenses:
crt-guest-advanced and its NTSC version, advanced-aa and the CRT sharpen, interlace,
blur and bloom passes by guest(r), the Game Boy shaders by Harlequin and Matt Akins,
and response-time after Harlequin are GPL-2.0 or later, lcd-grid-v2 by cgwg is GPL,
and xBRZ freescale by Hyllian and Zenju is MIT and GPL-3.0. sharp-shimmerless by zadpos,
the handheld and PSP colour shaders by hunterk and Pokefan531, and SMAA and FSR in
their slang ports are public domain (Unlicense); SMAA itself by Jorge Jimenez and
others, AMD's FidelityFX FSR and the blur includes by TroggleMonkey are MIT, and the
colour space tools after Asmodean are GPL-2.0 or later.
mdapt by Sp00kyFox, the colour lookup passes, the NTSC passes guest(r) based on
Themaister's NTSC shader, the vector glow trails and image adjustment by hunterk,
gristleVHS by torridgristle and the sunset gaussian blur it uses state no license of
their own and are distributed here as part of that collection.

Only the files used by RomP's presets are copied here. In fsr-pass1.slang,
RomP computes the full-precision sharpening constant directly so the shader
compiles on macOS OpenGL without packHalf2x16.

On a Mac with hardware acceleration, check all bundled presets with
`cargo test --locked -p romp-app --test macos_shaders -- --ignored`.
