import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {rmSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';

// A document published before chunks were named in base64url names them by hex SHA-256; the
// host serves such a chunk kept beside the build, immutable only when its body has that digest.
export async function checkHexRegion(site, origin, body) {
  const named = bytes => '/regions/' + createHash('sha256').update(bytes).digest('hex') + '.js';
  const kept = named(body), wrong = named('another body');
  try {
    writeFileSync(join(site.out, kept), body);
    writeFileSync(join(site.out, wrong), body);
    const served = await fetch(origin + kept);
    assert.equal(served.status, 200, 'a hex-named chunk is served');
    assert.equal(served.headers.get('cache-control'), 'public, max-age=31536000, immutable');
    assert.deepEqual(Buffer.from(await served.arrayBuffer()), body);
    const mismatched = await fetch(origin + wrong);
    assert.equal(mismatched.status, 200);
    assert.equal(mismatched.headers.get('cache-control'), 'no-cache', 'a hex name its body does not match revalidates');
    await mismatched.arrayBuffer();
  } finally {
    rmSync(join(site.out, kept), {force: true});
    rmSync(join(site.out, wrong), {force: true});
  }
}
