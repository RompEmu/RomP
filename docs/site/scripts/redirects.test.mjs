import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { writeRedirects } from './redirects.mjs';

test('latest links follow the stable guide, including nested pages', t => {
  const dir = mkdtempSync(join(tmpdir(), 'guide-links-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const read = path => readFileSync(join(dir, path, 'index.html'), 'utf8');
  for (const version of ['0.26.0', '0.27.0']) {
    mkdirSync(join(dir, version));
    writeFileSync(join(dir, version, 'routes.json'), JSON.stringify(['', 'systems/playstation-portable/']));
    writeRedirects(dir, version);
    assert.equal(read(''), read('latest'));
    assert.ok(read('').includes(`href="/RomP/${version}/"`));
    const page = read('latest/systems/playstation-portable');
    const target = `/RomP/${version}/systems/playstation-portable/`;
    assert.ok(page.includes(`location.replace("${target}" + location.search + location.hash)`));
    assert.ok(page.includes(`content="0;url=${target}"`));
  }
});
