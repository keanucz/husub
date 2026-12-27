// Makes the two folders that the browsers load, from the one in `src`. Run with: node extension/build.mjs [folder]
import { cpSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SOURCE = fileURLToPath(new URL('src', import.meta.url));

/** Chrome works out an extension's id from this public key. Without it, the id would depend on the folder. */
const CHROME_KEY = 'MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAlSeB3uGmN0YA+LBGu7qqbEWs6XYV2z4MhwdaZvEMj2r8cS5QBEmvwyYlyOwqxoD92Wl/5ikYyOzEQbm5axxubHdC6eG9zq2+MHdBJK98V0LF0EvkTOgIRzacc9uFykq6fLGpb0Ufwj2iA0AdgR7kd3TYSSpsp+VuwFamNSn/S8Fqhxq/j3bha2OgENrOWKMouniNKAV+RuKcDTQbueIHnHay2AbdQI3HXGzp/gYoXllUttbKg+bqL3sDJQsVI7gMVVcQ8qt9e6+mhOkoyojvdJKLw6W58pEHI3felKKJn+ZmSryHJtxtzQ8fBKtsl2s4t1Hfpgjgg+gRV2M4OODVLQIDAQAB';
/** The browsers only let these two extensions talk to the helper program, see helper/src/install/browsers.rs. */
export const CHROME_ID = 'mjdkbkkkfcdpepahginaibhkadgmipob';
const FIREFOX_ID = 'husub@local';

const DIFFERENCES = {
  firefox: {
    background: { scripts: ['background.js'] },
    browser_specific_settings: {
      gecko: {
        id: FIREFOX_ID,
        strict_min_version: '142.0',
        // The id of the video you switch subtitles on for goes to the helper program, which downloads its sound.
        data_collection_permissions: { required: ['browsingActivity'] },
      },
    },
  },
  chrome: { background: { service_worker: 'background.js' }, minimum_chrome_version: '121', key: CHROME_KEY },
};

export function build(folder) {
  for (const [browser, differences] of Object.entries(DIFFERENCES)) {
    const target = join(folder, browser);
    rmSync(target, { recursive: true, force: true });
    cpSync(SOURCE, target, { recursive: true });
    const manifest = { ...JSON.parse(readFileSync(join(SOURCE, 'manifest.json'), 'utf8')), ...differences };
    writeFileSync(join(target, 'manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  }
}

// Whether it was started and not only imported. There can be a link on the way to it.
if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const folder = process.argv[2] ?? fileURLToPath(new URL('dist', import.meta.url));
  build(folder);
  console.log(`The extension for each browser is in ${folder}`);
}
