import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';

// Chrome Web Store v2: upload the binary ZIP, wait for processing, then submit
// for review. Do not log credentials or API response bodies.
export async function publishChrome(zip, { env = process.env, request = fetch, sleep = ms => new Promise(resolve => setTimeout(resolve, ms)) } = {}) {
  const required = ['CWS_PUBLISHER_ID', 'CWS_EXTENSION_ID', 'CWS_CLIENT_ID', 'CWS_CLIENT_SECRET', 'CWS_REFRESH_TOKEN'];
  for (const key of required) if (!env[key]) throw new Error(`Missing GitHub variable or secret: ${key}`);
  if (!/^[a-p]{32}$/.test(env.CWS_EXTENSION_ID)) throw new Error('Invalid CWS_EXTENSION_ID');
  const archive = await readFile(zip);
  if (archive.readUInt32LE(0) !== 0x04034b50) throw new Error('Expected an extension ZIP');
  async function json(url, options, label) {
    const response = await request(url, { ...options, signal: AbortSignal.timeout(60_000) });
    if (!response.ok) throw new Error(`${label} failed (HTTP ${response.status}); check the developer dashboard and CI credentials.`);
    return response.json();
  }
  const token = await json('https://oauth2.googleapis.com/token', {
    method: 'POST', body: new URLSearchParams({
      grant_type: 'refresh_token', client_id: env.CWS_CLIENT_ID,
      client_secret: env.CWS_CLIENT_SECRET, refresh_token: env.CWS_REFRESH_TOKEN,
    }),
  }, 'OAuth token refresh');
  if (!token.access_token) throw new Error('OAuth returned no access token');
  const headers = { Authorization: `Bearer ${token.access_token}` };
  const item = `publishers/${encodeURIComponent(env.CWS_PUBLISHER_ID)}/items/${env.CWS_EXTENSION_ID}`;
  const endpoint = `https://chromewebstore.googleapis.com/v2/${item}`;
  const uploaded = await json(`https://chromewebstore.googleapis.com/upload/v2/${item}:upload`, {
    method: 'POST', headers: { ...headers, 'Content-Type': 'application/zip' }, body: archive,
  }, 'Chrome upload');
  let state = uploaded.uploadState;
  for (let attempt = 0; state === 'IN_PROGRESS' && attempt < 60; attempt++) {
    await sleep(5000);
    state = (await json(`${endpoint}:fetchStatus`, { headers }, 'Upload status')).lastAsyncUploadState;
  }
  if (state !== 'SUCCEEDED') throw new Error('Chrome upload did not succeed; submission was not attempted. Check the developer dashboard.');
  const submitted = await json(`${endpoint}:publish`, {
    method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' },
    body: JSON.stringify({ publishType: 'DEFAULT_PUBLISH' }),
  }, 'Chrome submission');
  if (!submitted.state) throw new Error('Chrome submission returned no review state');
  return submitted.state;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  publishChrome(process.argv[2]).then(state => {
    console.log(`Chrome submission accepted (${state}). Publication depends on Google review.`);
  }).catch(error => { console.error(error.message); process.exitCode = 1; });
}
