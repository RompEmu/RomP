# Working on the RomP user guide

Use Node.js 22.23.4 or newer and npm. From the repository root, run these commands.

```sh
cd docs/site
npm ci
npm run dev
```

Open the local address Astro prints and visit `/RomP/`. To test search, build the site and preview it from `docs/site`.

```sh
npm run build
npm run preview
```

The static site is in `dist/`. Only pages under `src/content/docs/` are part of the guide. Keep project notes outside that folder.

## Add a page

Use Markdown (`.md`) for text and MDX (`.mdx`) for pages with screenshots or tabs. Give each page a title and a short description in the header. Add its path to the sidebar in `astro.config.mjs`. The home page links live in `src/components/Topics.astro`.

Getting started walks a new player through their first game. Guides cover one task at a time. Use Reference for lists and tables, Understanding RomP for how things work and Troubleshooting for problems a player might run into.

## Add a screenshot

Reuse images from `docs/screenshots/` when they fit. Put new images used only by the guide in `src/assets/`. Use sample account details and check the whole window for private information.

For example, a page in `src/content/docs/getting-started/` can use this image.

```mdx
import Screenshot from '../../../components/Screenshot.astro';
import connect from '../../../assets/connect.png';

<Screenshot src={connect} alt="The server address field above the Continue button" />
```

Check the page on a narrow screen. Open the image at full size and press Escape to return to the guide.
