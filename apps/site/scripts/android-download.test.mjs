import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {androidDownload, androidFile} from './android-download.mjs';

function fixture(embedded = false) {
  const tag = 'v0.2.0-rc.47';
  const source = 'a'.repeat(40);
  const primary = {tag_name: tag, assets: [], immutable: true, prerelease: true, draft: false};
  const owner = embedded ? primary : {...primary, tag_name: 'android-' + tag, assets: []};
  const data = new Map();
  function asset(name, value) {
    const bytes = Buffer.from(typeof value === 'object' ? JSON.stringify(value) : value);
    const digest = createHash('sha256').update(bytes).digest('hex');
    const row = {name, size: bytes.length, state: 'uploaded', digest: 'sha256:' + digest,
      browser_download_url: `https://github.com/colehank/khor/releases/download/${owner.tag_name}/${name}`};
    owner.assets = owner.assets.filter(item => item.name !== name).concat(row);
    data.set(name, bytes);
    return {bytes: bytes.length, sha256: digest};
  }
  const build = {schema: 1, tag, source_sha: source, version: '0.2.0', version_code: 2_000_094,
    package: 'io.github.colehank.khor', abi: 'arm64-v8a', min_sdk: 24, debuggable: false,
    certificate_sha256: '6bc3b45a13ae3c1a1b1e6bd187efab7e74e5079e48365f2669a315829f414c0c',
    run_id: embedded ? '42' : '43', frontend_run_id: '42'};
  const files = {[androidFile]: asset(androidFile, 'APK'), [androidFile + '.sha256']: asset(androidFile + '.sha256', 'digest')};
  function refresh() {
    files['android-build.json'] = asset('android-build.json', build);
    if (embedded) {
      asset('manifest.json', {schema: 3, tag, source_sha: source, run_id: '42',
        artifacts: {'khor-android-arm64-app': {kind: 'khor-android-arm64-app', source_sha: source, run_id: '42', files}}});
    } else {
      asset('android-release.json', {schema: 1, tag: owner.tag_name, candidate_tag: tag,
        source_sha: source, run_id: build.run_id, frontend_run_id: '42', files});
    }
  }
  refresh();
  const check = () => androidDownload(primary, [primary, owner], {source, build: 42}, async row => data.get(row.name));
  return {check, build, refresh, primary, owner};
}

test('accept matching immutable RC supplement and integrated Android artifact', async () => {
  for (const embedded of [false, true]) {
    const f = fixture(embedded);
    assert.deepEqual(await f.check(), {file: androidFile, tag: f.owner.tag_name});
  }
});

test('reject signer, version, source, frontend or debug mismatches', async () => {
  for (const [field, value] of [['certificate_sha256', '0'.repeat(64)], ['debuggable', true],
    ['source_sha', 'b'.repeat(40)], ['frontend_run_id', '41'], ['version_code', 2000], ['version', '0.2.1']]) {
    const f = fixture();
    f.build[field] = value;
    f.refresh();
    await assert.rejects(f.check, /metadata differs/);
  }
});

test('reject incomplete, mutable and digest-mismatched downloads', async () => {
  for (const mutation of [f => {f.owner.immutable = false;},
    f => {f.owner.assets.find(row => row.name === androidFile).size++;},
    f => {f.owner.assets = f.owner.assets.filter(row => row.name !== 'android-build.json');}]) {
    const f = fixture();
    mutation(f);
    await assert.rejects(f.check);
  }
});

test('legacy release without Android keeps its existing downloads', async () => {
  const f = fixture();
  assert.equal(await androidDownload(f.primary, [f.primary], {}, async () => assert.fail()), null);
});
