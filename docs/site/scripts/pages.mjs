import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { compareVersions, versionPattern } from '../src/versions.mjs';
import { validate } from './validate.mjs';

// The first release predates the guide. This commit contains its reviewed backport.
const first = '0.25.0';
const baseline = '9d2ddc3378fd203cbb2f26484ea6612a115c94ed';
const sources = new Map([[first, baseline]]);
const [candidate] = process.argv.slice(2);
const tags = process.env.ROMP_DOCS_TAGS ?? execFileSync('git', ['tag', '--merged', 'HEAD', '-l', 'v*'], { encoding: 'utf8' });
for (const tag of tags.split(/\s+/)) {
  const version = tag.slice(1);
  if (tag.startsWith('v') && versionPattern.test(version) && compareVersions(version, first) > 0) {
    sources.set(version, 'refs/tags/' + tag);
  }
}
if (candidate) {
  if (!versionPattern.test(candidate) || compareVersions(candidate, first) <= 0) {
    throw new Error('Expected a release version after ' + first);
  }
  sources.set(candidate, null);
}
const versions = [...sources.keys()].sort(compareVersions);
const latest = versions.at(-1);
const editions = [...versions].reverse().concat('nightly');
const features = new Map();
const destination = resolve('pages/RomP');
const dependencies = resolve('node_modules');

function extract(ref, temp) {
  // Extract only the guide and the images it imports. Use the same Astro installation for every edition.
  const archive = join(temp, 'docs.tar');
  execFileSync('git', ['archive', '-o', archive, ref, 'docs/site', 'docs/screenshots',
    'crates/romp-app/ui/controllers'], { cwd: resolve('../..') });
  execFileSync('tar', ['-xf', archive, '-C', temp]);
  const site = join(temp, 'docs/site');
  return site;
}

// Include archived guides without changing their tagged Astro layouts.
function addGoatCounter(dir) {
  const script = '<script data-goatcounter="https://romp.goatcounter.com/count" async src="//gc.zgo.at/count.js"></script>';
  for (const file of readdirSync(dir, { recursive: true })) {
    if (!file.endsWith('.html')) continue;
    const path = join(dir, file);
    const html = readFileSync(path, 'utf8');
    writeFileSync(path, html.replace('</body>', script + '</body>'));
  }
}

function build(edition, ref) {
  const temp = mkdtempSync(resolve('pages/.build-'));
  try {
    const cwd = ref ? extract(ref, temp) : process.cwd();
    const out = join(temp, 'output');
    execFileSync(process.execPath, [join(dependencies, 'astro/bin/astro.mjs'), 'build', '--silent', '--outDir', out], {
      cwd, stdio: 'inherit',
      env: {
        ...process.env,
        ROMP_DOCS_EDITION: edition,
        ROMP_DOCS_EDITIONS: JSON.stringify(editions),
        ROMP_DOCS_FEATURES: JSON.stringify(Object.fromEntries(features)),
      },
    });
    addGoatCounter(out);
    const keys = validate(out, edition, latest);
    for (const key of keys) {
      if (!features.has(key)) features.set(key, edition);
    }
    cpSync(out, join(destination, edition), { recursive: true });
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}

rmSync(destination, { recursive: true, force: true });
mkdirSync(destination, { recursive: true });
for (const version of versions) build(version, sources.get(version));
build('nightly', process.env.ROMP_DOCS_NIGHTLY === 'tag' ? 'refs/tags/nightly' : null);
writeFileSync(join(destination, 'index.html'), `<!doctype html>
<html lang="en"><meta charset="utf-8"><title>RomP Docs</title>
<meta http-equiv="refresh" content="0;url=./${latest}/">
<a href="./${latest}/">Read the RomP ${latest} guide</a></html>\n`);
