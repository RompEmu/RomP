import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { marker, compareVersions } from '../src/versions.mjs';
import { validate } from './validate.mjs';

test('version labels use three numbers and pending sections have a key', () => {
  assert.throws(() => marker('0.25'));
  assert.throws(() => marker('unreleased'));
  assert.equal(marker('0.24.0'), '0.24.0');
  assert.ok(compareVersions('0.9.9', '0.10.0') < 0);
});

test('reject invalid links, sidebar entries and pending release markers', t => {
  const dir = mkdtempSync(join(tmpdir(), 'guide-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, 'pagefind'));
  writeFileSync(join(dir, 'pagefind/pagefind.js'), '');
  mkdirSync(join(dir, 'play'));
  writeFileSync(join(dir, 'index.html'), '<a href="play/#start">Play</a>');
  const link = '<a href="/RomP/0.25.0/play/">Play</a>';
  function check(content, menu = link) {
    writeFileSync(join(dir, 'play/index.html'),
      `<nav class="sidebar">${menu}</nav><h1 id="start">Play</h1>${content}`);
    return validate(dir, '0.25.0', '0.25.0');
  }
  assert.deepEqual([...check('<span data-feature="test">Added in RomP 0.25.0</span>')], ['test']);
  assert.throws(() => check('', ''), /Missing from sidebar/);
  assert.throws(() => check('', link + link), /Duplicate sidebar/);
  assert.throws(() => check('<a href="../missing/">Missing</a>'), /broken link/);
  assert.throws(() => check('<img src="missing.png">'), /broken link/);
  assert.throws(() => check('<a href="#missing">Missing</a>'), /missing anchor/);
  assert.throws(() => check('<p>Unreleased</p>'), /unreleased content/);
});
