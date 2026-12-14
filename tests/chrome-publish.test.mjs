import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { publishChrome } from '../scripts/publish-chrome.mjs';

const env = { CWS_PUBLISHER_ID: 'publisher', CWS_EXTENSION_ID: 'a'.repeat(32), CWS_CLIENT_ID: 'client', CWS_CLIENT_SECRET: 'secret', CWS_REFRESH_TOKEN: 'refresh' };
async function fixture(t) {
  const directory = await mkdtemp(path.join(tmpdir(), 'chrome-publish-'));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const zip = path.join(directory, 'extension.zip');
  await writeFile(zip, Buffer.from('504b030400000000', 'hex'));
  return zip;
}
function api(responses) {
  const calls = [];
  return { calls, request: async (url, options) => {
    calls.push({ url, ...options });
    assert.ok(responses.length, 'Unexpected additional API call');
    const next = responses.shift();
    return { ok: !next.http, status: next.http || 200, json: async () => next };
  } };
}
test('refreshes OAuth, uploads the ZIP binary, waits for processing, then submits for review', async t => {
  const zip = await fixture(t);
  const mock = api([{ access_token: 'access' }, { uploadState: 'IN_PROGRESS' },
    { lastAsyncUploadState: 'IN_PROGRESS' }, { lastAsyncUploadState: 'SUCCEEDED' }, { state: 'PENDING_REVIEW' }]);
  assert.equal(await publishChrome(zip, { env, ...mock, sleep: async () => {} }), 'PENDING_REVIEW');
  assert.equal(mock.calls[0].body.get('refresh_token'), 'refresh');
  assert.match(mock.calls[1].url, /\/upload\/v2\/publishers\/publisher\/items\/a+:upload$/);
  assert.ok(Buffer.isBuffer(mock.calls[1].body));
  assert.equal(mock.calls[1].headers.Authorization, 'Bearer access');
  assert.deepEqual(JSON.parse(mock.calls.at(-1).body), { publishType: 'DEFAULT_PUBLISH' });
});
test('failed or malformed upload states never submit a version', async t => {
  const zip = await fixture(t);
  for (const uploadState of ['FAILED', 'NOT_FOUND', undefined]) {
    const mock = api([{ access_token: 'access' }, { uploadState }]);
    await assert.rejects(publishChrome(zip, { env, ...mock }), /upload did not succeed/);
    assert.equal(mock.calls.length, 2);
  }
});
test('bounded polling times out without publishing', async t => {
  const zip = await fixture(t);
  const mock = api([{ access_token: 'access' }, { uploadState: 'IN_PROGRESS' },
    ...Array.from({ length: 60 }, () => ({ lastAsyncUploadState: 'IN_PROGRESS' }))]);
  await assert.rejects(publishChrome(zip, { env, ...mock, sleep: async () => {} }), /upload did not succeed/);
  assert.ok(mock.calls.every(call => !call.url.endsWith(':publish')));
});
test('missing credentials fail before network access', async t => {
  const zip = await fixture(t);
  const mock = api([]);
  await assert.rejects(publishChrome(zip, { env: {}, ...mock }), /CWS_PUBLISHER_ID/);
  assert.equal(mock.calls.length, 0);
});
test('HTTP errors do not expose OAuth responses', async t => {
  const zip = await fixture(t);
  const mock = api([{ http: 401, error: 'secret-token-do-not-print' }]);
  await assert.rejects(publishChrome(zip, { env, ...mock }), error => {
    assert.match(error.message, /HTTP 401/);
    assert.doesNotMatch(error.message, /secret-token/);
    return true;
  });
});
