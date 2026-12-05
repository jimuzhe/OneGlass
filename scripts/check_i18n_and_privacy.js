const fs = require('fs');
const path = require('path');
const os = require('os');
const { DICT, SUPPORTED_LOCALES } = require('../src/shared/i18n');

const projectRoot = path.resolve(__dirname, '..');

// 1. Verify 100% key parity across zh-Hans, zh-Hant, en, ja
const baseKeys = Object.keys(DICT['zh-Hans']);
if (baseKeys.length < 100) {
  console.error(`[AUDIT FAIL] Expected comprehensive i18n dictionary, got ${baseKeys.length} keys`);
  process.exit(1);
}

for (const loc of SUPPORTED_LOCALES) {
  if (!DICT[loc]) {
    console.error(`[AUDIT FAIL] Missing locale dictionary: ${loc}`);
    process.exit(1);
  }
  for (const k of baseKeys) {
    if (typeof DICT[loc][k] !== 'string' || !DICT[loc][k].trim()) {
      console.error(`[AUDIT FAIL] Missing or empty translation for key "${k}" in locale "${loc}"`);
      process.exit(1);
    }
  }
  const extra = Object.keys(DICT[loc]).filter((k) => !DICT['zh-Hans'][k]);
  if (extra.length > 0) {
    console.error(`[AUDIT FAIL] Extra keys in locale "${loc}" missing from zh-Hans: ${extra.join(', ')}`);
    process.exit(1);
  }
}
console.log(`[PASS] i18n parity verified across ${SUPPORTED_LOCALES.join(', ')} (${baseKeys.length} keys each)`);

// 2. Scan all UI & runtime source files (excluding i18n dictionaries) for 0 hardcoded CJK characters
const allowedCjkFiles = new Set([
  path.join(projectRoot, 'src', 'shared', 'i18n.js'),
  path.join(projectRoot, 'scripts', 'write_mac_lproj.js')
]);

const cjkRegex = /[\u4e00-\u9fff\u3040-\u30ff]/;
const hardcodedHits = [];

function scanSourceForHardcodedCjk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === 'node_modules' || entry.name === 'dist' || entry.name === 'bin' || entry.name.startsWith('.')) {
        continue;
      }
      scanSourceForHardcodedCjk(full);
    } else if (/\.(js|html|css|m|go)$/.test(entry.name)) {
      if (allowedCjkFiles.has(full)) continue;
      const lines = fs.readFileSync(full, 'utf8').split('\n');
      lines.forEach((line, idx) => {
        if (cjkRegex.test(line)) {
          hardcodedHits.push(`${path.relative(projectRoot, full)}:${idx + 1}: ${line.trim()}`);
        }
      });
    }
  }
}

scanSourceForHardcodedCjk(path.join(projectRoot, 'src'));
scanSourceForHardcodedCjk(path.join(projectRoot, 'native'));

if (hardcodedHits.length > 0) {
  console.error('[AUDIT FAIL] Hardcoded CJK strings found outside i18n dictionary:');
  hardcodedHits.slice(0, 20).forEach((h) => console.error('  ', h));
  process.exit(1);
}
console.log('[PASS] Zero hardcoded CJK strings across all src/ and native/ files');

// 3. Scan entire repository (excluding .git, node_modules, dist) for personal paths / usernames / AI tool names
const localUser = path.basename(os.homedir());
const forbiddenTokens = [
  localUser && localUser.length >= 3 ? localUser : null,
  '/Users/',
  'C:\\Users\\',
  'antigravity',
  'claude',
  'gemini'
].filter(Boolean);

const privacyHits = [];

function scanPrivacy(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (['node_modules', 'dist', '.git', '.icon-designer', 'bin'].includes(entry.name)) continue;
      scanPrivacy(full);
    } else if (/\.(js|html|css|m|go|md|json)$/.test(entry.name)) {
      if (full === __filename) continue;
      const content = fs.readFileSync(full, 'utf8');
      for (const tok of forbiddenTokens) {
        if (content.toLowerCase().includes(tok.toLowerCase())) {
          privacyHits.push(`${path.relative(projectRoot, full)} contains "${tok}"`);
        }
      }
    }
  }
}

scanPrivacy(projectRoot);

if (privacyHits.length > 0) {
  console.error('[AUDIT FAIL] Privacy / desensitization violation detected:');
  privacyHits.forEach((p) => console.error('  ', p));
  process.exit(1);
}
console.log('[PASS] Privacy & desensitization check passed (0 personal usernames, paths, or AI tool names)');
