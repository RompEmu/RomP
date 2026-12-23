import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  site: 'https://rompemu.github.io',
  base: '/RomP',
  trailingSlash: 'always',
  integrations: [
    starlight({
      title: 'RomP Docs',
      logo: { src: './src/assets/logo.png' },
      favicon: '/favicon.png',
      social: [
        { icon: 'external', label: 'RomP website', href: 'https://rompemu.github.io/' },
        { icon: 'github', label: 'GitHub', href: 'https://github.com/RompEmu/RomP' },
      ],
      customCss: ['./src/styles/site.css'],
      components: { Hero: './src/components/HomeHero.astro' },
    }),
  ],
});
