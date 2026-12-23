import { unified } from '@astrojs/markdown-remark';
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  site: 'https://rompemu.github.io',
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
        { label: 'Getting started', items: ['getting-started/install', 'getting-started/connect', 'getting-started/play'] },
        { label: 'Guides', items: ['guides/controller', 'guides/firmware', 'systems/scummvm', 'systems/wii-u'] },
        { label: 'Reference', items: ['systems', 'reference/controls'] },
        { label: 'Understanding RomP', items: ['understanding/saves'] },
        { label: 'Troubleshooting', items: ['troubleshooting/launch'] },
      ],
      customCss: ['./src/styles/site.css'],
      components: { Hero: './src/components/HomeHero.astro' },
    }),
  ],
});
