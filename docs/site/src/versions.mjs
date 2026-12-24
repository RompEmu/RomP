export const versionPattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
export const edition = process.env.ROMP_DOCS_EDITION || 'nightly';
export const editions = JSON.parse(process.env.ROMP_DOCS_EDITIONS || '["nightly"]');
export const latest = editions.find(v => v !== 'nightly');
const released = new Map(Object.entries(JSON.parse(process.env.ROMP_DOCS_FEATURES || '{}')));

export function compareVersions(a, b) {
  const x = a.split('.').map(Number);
  const y = b.split('.').map(Number);
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

export function marker(version, feature) {
  if (version === 'unreleased') {
    if (!feature || !/^[a-z0-9][a-z0-9/-]*$/.test(feature)) {
      throw new Error('Unreleased changes need a stable feature name');
    }
    return released.get(feature) ?? edition;
  }
  if (!versionPattern.test(version) || (edition !== 'nightly' && compareVersions(version, edition) > 0)) {
    throw new Error(`Invalid RomP version ${version} in ${edition}`);
  }
  return version;
}
