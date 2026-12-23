import { unified } from '@astrojs/markdown-remark';
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  site: 'https://rompemu.github.io',
  devToolbar: { enabled: false },
  vite: { server: { fs: { allow: ['.', '../screenshots', '../../crates/romp-app/ui/controllers'] } } },
  base: '/RomP',
  trailingSlash: 'always',
  markdown: { processor: unified({ smartypants: false }) },
  integrations: [
    starlight({
      title: 'RomP Docs',
      logo: { src: './src/assets/logo.png' },
      favicon: '/favicon.png',
      social: [
        { icon: 'external', label: 'RomP website', href: 'https://rompemu.github.io/' },
        { icon: 'github', label: 'GitHub', href: 'https://github.com/RompEmu/RomP' },
      ],
      sidebar: [
        { label: 'Getting started', items: [
          'getting-started/what-is-romp', 'getting-started/requirements', 'getting-started/install',
          'getting-started/connect', 'getting-started/play',
        ] },
        { label: 'Guides', items: ['guides/controller', 'guides/firmware', 'guides/local-library', 'guides/offline'] },
        {
          label: 'Systems',
          items: [
            'systems',
            { label: 'Nintendo', collapsed: true, items: [
              'systems/nintendo', 'systems/game-boy', 'systems/nintendo-ds', 'systems/gamecube', 'systems/wii-u',
            ] },
            { label: 'Sony', collapsed: true, items: [
              'systems/playstation', 'systems/playstation-2', 'systems/playstation-3', 'systems/playstation-portable',
            ] },
            'systems/xbox', 'systems/sega', 'systems/atari', 'systems/nec', 'systems/arcade',
            { label: 'Computers and adventure games', collapsed: true, items: [
              'systems/computers', 'systems/amiga', 'systems/dos', 'systems/scummvm',
            ] },
            { label: 'Other systems', collapsed: true, items: [
              'systems/classic', 'systems/handhelds', 'systems/fantasy',
            ] },
          ],
        },
        { label: 'Reference', items: ['reference/controls'] },
        { label: 'Understanding RomP', items: ['understanding/downloads', 'understanding/saves', 'understanding/privacy'] },
        { label: 'Troubleshooting', items: ['troubleshooting/launch'] },
      ],
      customCss: ['./src/styles/site.css'],
      components: { Hero: './src/components/HomeHero.astro' },
    }),
  ],
});
