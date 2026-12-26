import { unified } from '@astrojs/markdown-remark';
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { groups as troubleshooting } from './src/troubleshooting.mjs';

export default defineConfig({
  site: 'https://rompemu.github.io',
  devToolbar: { enabled: false },
  vite: { server: { fs: { allow: ['.', '../screenshots', '../../crates/romp-app/ui/controllers'] } } },
  base: process.env.ROMP_DOCS_EDITION ? '/RomP/' + process.env.ROMP_DOCS_EDITION : '/RomP',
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
        { label: 'Playing games', collapsed: true, items: [
          'playing/menu', 'playing/saves', 'playing/multiplayer',
          'playing/discs', 'playing/versions', 'playing/patches',
        ] },
        { label: 'Customizing RomP', collapsed: true, items: [
          'customizing/looks', 'customizing/graphics', 'guides/controller',
          'customizing/keyboard', 'customizing/accessories', 'customizing/interface',
        ] },
        { label: 'Library', collapsed: true, items: [
          'guides/library', 'guides/game', 'guides/romm-links', 'guides/downloads',
          'guides/firmware', 'guides/local-library', 'guides/offline',
        ] },
        { label: 'Saves', collapsed: true, items: [
          'guides/playthroughs', 'guides/history', 'guides/move',
        ] },
        { label: 'Achievements', collapsed: true, items: [
          'achievements/retroachievements', 'achievements/playing', 'achievements/steam',
        ] },
        {
          label: 'Systems',
          items: [
            { label: 'All systems', slug: 'systems' },
            { label: 'Nintendo', collapsed: true, items: [
              'systems/nintendo', { label: 'Game Boy', slug: 'systems/game-boy' }, 'systems/nintendo-ds', 'systems/gamecube', 'systems/wii-u',
            ] },
            { label: 'Sony', collapsed: true, items: [
              'systems/playstation', 'systems/playstation-2', 'systems/playstation-3', 'systems/playstation-portable',
            ] },
            'systems/xbox',
            'systems/sega',
            'systems/arcade',
            'systems/atari',
            'systems/nec',
            { label: 'Computers', collapsed: true, items: [
              'systems/amiga', 'systems/computers', 'systems/dos',
            ] },
            { label: 'Other systems', collapsed: true, items: [
              'systems/classic', 'systems/handhelds', 'systems/fantasy', 'systems/scummvm',
            ] },
          ],
        },
        { label: 'Reference', items: ['reference/controls'] },
        { label: 'Understanding RomP', items: ['understanding/downloads', 'understanding/saves', 'understanding/privacy'] },
        {
          label: 'Troubleshooting',
          items: [
            'troubleshooting',
            ...troubleshooting.map(([label, ids]) => ({
              label,
              collapsed: true,
              items: ids.map(id => 'troubleshooting/' + id),
            })),
          ],
        },
      ],
      customCss: ['./src/styles/site.css'],
      components: {
        Hero: './src/components/HomeHero.astro',
        PageTitle: './src/components/PageTitle.astro',
        SiteTitle: './src/components/SiteTitle.astro',
        Banner: './src/components/Banner.astro',
      },
    }),
  ],
});
