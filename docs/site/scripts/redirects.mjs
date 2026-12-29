import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export function writeRedirects(destination, latest) {
  const routes = JSON.parse(readFileSync(join(destination, latest, 'routes.json'), 'utf8'));
  for (const route of routes) {
    const target = '/RomP/' + latest + '/' + route.split('/').map(encodeURIComponent).join('/');
    const dir = join(destination, 'latest', route);
    mkdirSync(dir, { recursive: true });
    // Meta refresh alone loses section links such as #ps-vita.
    const html = `<!doctype html>
<html lang="en"><meta charset="utf-8"><title>RomP Docs</title>
<link rel="canonical" href="${target}">
<script>location.replace("${target}" + location.search + location.hash)</script>
<noscript><meta http-equiv="refresh" content="0;url=${target}"></noscript>
<a href="${target}">Read the RomP ${latest} guide</a></html>\n`;
    writeFileSync(join(dir, 'index.html'), html);
    if (!route) writeFileSync(join(destination, 'index.html'), html);
  }
}
