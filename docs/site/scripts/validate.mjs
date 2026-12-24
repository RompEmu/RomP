import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'parse5';

function walk(node, visit, inSidebar = false) {
  const attrs = Object.fromEntries((node.attrs ?? []).map(a => [a.name, a.value]));
  const sidebar = inSidebar || (node.tagName === 'nav' && attrs.class?.split(' ').includes('sidebar'));
  visit(node, attrs, sidebar);
  for (const child of node.childNodes ?? []) walk(child, visit, sidebar);
}

export function validate(dir, version, latest) {
  const base = '/RomP/' + version + '/';
  const files = readdirSync(dir, { recursive: true }).map(f => f.replaceAll('\\', '/'));
  const routes = files.filter(f => f.endsWith('index.html')).map(f => f.slice(0, -10)).sort();
  const anchors = new Map();
  const links = new Map();
  const features = new Set();
  const errors = new Set();
  for (const file of files.filter(f => f.endsWith('.html'))) {
    const path = base + file.replace(/index\.html$/, '');
    const ids = new Set();
    const menu = new Set();
    anchors.set(path, ids);
    const html = readFileSync(join(dir, file), 'utf8');
    walk(parse(html), (node, attrs, sidebar) => {
      if (attrs.id) ids.add(attrs.id);
      if (attrs['data-feature']) features.add(attrs['data-feature']);
      if (version !== 'nightly' && (attrs['data-kind'] === 'pending' ||
          (node.nodeName === '#text' && /\bunreleased\b/i.test(node.value)))) {
        errors.add(path + ': unreleased content');
      }
      for (const link of [attrs.href, attrs.src]) {
        if (link === undefined || /^(?:[a-z]+:|\/\/)/i.test(link)) continue;
        const url = new URL(link, 'https://rompemu.github.io' + path);
        if (sidebar && attrs.href) {
          if (menu.has(url.pathname)) errors.add('Duplicate sidebar link: ' + url.pathname);
          menu.add(url.pathname);
        }
        if ('data-latest' in attrs && url.pathname === '/RomP/' + latest + '/') continue;
        links.set(url.pathname + url.hash, path);
      }
    });
    if (path !== base && file !== '404.html') {
      for (const route of routes) {
        if (route && !menu.has(base + route)) errors.add('Missing from sidebar: ' + base + route);
      }
    }
  }
  for (const [link, from] of links) {
    const [path, hash] = link.split('#');
    if (!path.startsWith(base) || (!anchors.has(path) &&
        (!files.includes(path.slice(base.length)) || path.endsWith('/')))) {
      errors.add(from + ': broken link or image ' + link);
    } else if (hash && !anchors.get(path)?.has(decodeURIComponent(hash))) {
      errors.add(from + ': missing anchor ' + link);
    }
  }
  if (!routes.includes('') || !existsSync(join(dir, 'pagefind/pagefind.js'))) {
    errors.add('Missing home page or search index');
  }
  if (errors.size) throw new Error([...errors].join('\n'));
  writeFileSync(join(dir, 'routes.json'), JSON.stringify(routes));
  console.log(`Checked ${routes.length} pages for ${version}`);
  return features;
}
