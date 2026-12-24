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

## Mark a feature

For a new page about an unreleased feature, put `added: unreleased` below the title. For an existing feature, use its first release, for example `added: 0.25.0`. Use `changed` when the steps changed for an existing feature.

For part of an MDX page, put the label just below the heading.

```mdx
import Change from '../../../components/Change.astro';

## Adjust the mouse

<Change added="unreleased" feature="mouse-speed" />
```

Use the same feature name wherever you describe that change. Give later changes their own names. For a whole page, the page path serves as its name. Once a page ships, you can replace `unreleased` with its first release number. Do this before moving the page or reusing its path. Keep RomM requirements separate with `<Requires version="5.5" />`.

## Preview all versions

Use a full Git checkout with the release tags. From `docs/site`, run the following commands.

```sh
npm test
npm run pages
python3 -m http.server 4322 --bind 127.0.0.1 --directory pages
```

Open [the local guide](http://127.0.0.1:4322/RomP/). The home page opens the latest stable guide. Choose **Nightly** to see the working copy. Each version has its own search index. The development server previews just the working copy and shows the labels as written.

To try a release without creating a tag, run `npm run pages -- 0.26.0` with the version you want to test. Run `npm run pages` again to remove the preview release.

## Publish the guide

The first guide covers 0.25.0. That tag predates the guide, so the build reads the reviewed snapshot at commit `2642a4b`. Keep that commit in the history when merging. Later versions come from their release tags. The build reads the guides from oldest to newest and records where each feature first appeared. It can then show the release number in later guides without editing the tagged source.

CI checks links, images, headings, sidebar entries and version labels. The release workflow checks the guide before publishing the app. It uses the tag version and includes only published releases in the archive. Local builds use merged tags.

For the RomP repository, choose **GitHub Actions** as the source in **Settings** under **Pages**. If the `github-pages` environment restricts deployments, allow `main` and release tags matching `v*`. Once Pages is enabled, successful nightly and release workflows publish the guides at `https://rompemu.github.io/RomP/` and include the guide link in the release notes.
