# Documentation site

The site at https://pctools-docs.vercel.app, built with Astro Starlight. Its pages come from `docs/`, `CHANGELOG.md`, `RELEASING.md`, `SECURITY.md` and the README's Download section: `scripts/sync.mjs` copies them in before each build and points their links at the site's pages, so edit the Markdown in those places, not here. The version shown is the one in `packaging/scoop/pctools.json`, the latest release. Only the landing page, `src/content/docs/index.mdx`, lives here.

```sh
cd site
npm ci
npm run dev     # http://localhost:4321
npm run build   # into dist/
```

Vercel builds it from `site/` on every push that touches the docs; `main` is the live site. `vercel.json` decides that by comparing with the last deployed commit, so a push of several commits counts as a whole.
