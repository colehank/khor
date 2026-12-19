const repository = 'https://github.com/colehank/khor';
export const androidFile = 'khor-android-arm64.apk';
const certificate = '6bc3b45a13ae3c1a1b1e6bd187efab7e74e5079e48365f2669a315829f414c0c';

/** Admit only a signed APK tied to the selected immutable RC and its frontend. */
export async function androidDownload(primary, releases, identity, readAsset) {
  const candidateTag = identity.candidate_tag ?? primary.tag_name;
  function requireAsset(owner, name) {
    const asset = owner.assets.find(asset => asset.name === name);
    if (!owner.immutable || owner.draft || (owner !== primary && !owner.prerelease) || !asset || asset.state !== 'uploaded'
      || asset.size <= 0 || !/^sha256:[0-9a-f]{64}$/.test(asset.digest ?? '')
      || asset.browser_download_url !== `${repository}/releases/download/${owner.tag_name}/${name}`) {
      throw new Error('Incomplete Android download ' + name);
    }
    return asset;
  }
  const embedded = primary.assets.some(asset => asset.name === androidFile);
  const supplementTag = 'android-' + candidateTag;
  const owner = embedded ? primary : releases.find(release => release.tag_name === supplementTag && !release.draft);
  if (!owner) return null; // Previously published releases may predate Android support.
  let source, run, frontendRun, receipt;
  if (embedded) {
    const candidate = JSON.parse(await readAsset(requireAsset(owner, 'manifest.json')));
    receipt = candidate.artifacts?.['khor-android-arm64-app'];
    if (candidate.schema !== 3 || candidate.tag !== candidateTag || receipt?.kind !== 'khor-android-arm64-app'
      || receipt.source_sha !== candidate.source_sha || receipt.run_id !== candidate.run_id) {
      throw new Error('Android candidate platform differs');
    }
    source = candidate.source_sha;
    run = frontendRun = candidate.run_id;
  } else {
    const supplement = JSON.parse(await readAsset(requireAsset(owner, 'android-release.json')));
    if (supplement.schema !== 1 || supplement.tag !== supplementTag || supplement.candidate_tag !== candidateTag) {
      throw new Error('Android supplement belongs to another RC');
    }
    source = supplement.source_sha;
    run = supplement.run_id;
    frontendRun = supplement.frontend_run_id;
    receipt = supplement;
  }
  if (source !== identity.source || String(frontendRun) !== String(identity.build) || !/^[1-9][0-9]*$/.test(run)) {
    throw new Error('Android APK differs from the selected RC source or frontend');
  }
  for (const file of [androidFile, androidFile + '.sha256', 'android-build.json']) {
    const asset = requireAsset(owner, file);
    const entry = receipt.files?.[file];
    if (entry?.bytes !== asset.size || 'sha256:' + entry?.sha256 !== asset.digest) {
      throw new Error('Android receipt disagrees with GitHub about ' + file);
    }
  }
  const build = JSON.parse(await readAsset(requireAsset(owner, 'android-build.json')));
  const match = /^v(\d+)\.(\d+)\.(\d+)-rc\.([1-9]\d*)$/.exec(candidateTag);
  if (!match) throw new Error('Android download requires its RC identity');
  const [, major, minor, patch, rc] = match.map(Number);
  const code = major * 100_000_000 + minor * 1_000_000 + patch * 10_000 + rc * 2;
  if (build.schema !== 1 || build.tag !== candidateTag || build.source_sha !== source
    || build.version !== match.slice(1, 4).join('.') || build.version_code !== code
    || build.package !== 'io.github.colehank.khor' || build.abi !== 'arm64-v8a'
    || build.min_sdk !== 24 || build.debuggable !== false || build.certificate_sha256 !== certificate
    || build.run_id !== run || build.frontend_run_id !== frontendRun) {
    throw new Error('Android signing or application metadata differs');
  }
  return {file: androidFile, tag: owner.tag_name};
}
