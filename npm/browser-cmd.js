#!/usr/bin/env node
// Runs the browser-cmd binary that npm installed for this platform.
const { spawnSync } = require('node:child_process');

const platform = `${process.platform}-${process.arch}`;
let binary;
try {
  binary = require.resolve(`@elmyx-labs/browser-cmd-${platform}/browser-cmd${process.platform === 'win32' ? '.exe' : ''}`);
} catch {
  console.error(`browser-cmd: no prebuilt binary for ${platform}; see https://github.com/elmyx-labs/browser-cmd#install`);
  process.exit(1);
}
const run = spawnSync(binary, process.argv.slice(2), { stdio: 'inherit' });
if (run.error) throw run.error;
if (run.signal) process.kill(process.pid, run.signal);
process.exit(run.status ?? 1);
