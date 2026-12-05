const fs = require('fs');
const path = require('path');

const appBundle = path.join(__dirname, '..', 'dist', 'OneGlass-darwin-arm64', 'OneGlass.app');
const resDir = path.join(appBundle, 'Contents', 'Resources');

if (!fs.existsSync(resDir)) {
  console.error('[write_mac_lproj] Resources dir not found:', resDir);
  process.exit(1);
}

const plistLocales = {
  'zh-Hans': {
    CFBundleDisplayName: 'OneGlass',
    NSAudioCaptureUsageDescription: '用于将本机系统声音实时投射至共享显示器或远程控制端。'
  },
  'zh-Hant': {
    CFBundleDisplayName: 'OneGlass',
    NSAudioCaptureUsageDescription: '用於將本機系統聲音即時投影至共享顯示器或遠端控制端。'
  },
  en: {
    CFBundleDisplayName: 'OneGlass',
    NSAudioCaptureUsageDescription: 'Used to stream system audio to your shared monitor or remote control session.'
  },
  ja: {
    CFBundleDisplayName: 'OneGlass',
    NSAudioCaptureUsageDescription: 'システム音声を共有モニターやリモート操作セッションへリアルタイム出力するために使用します。'
  }
};

for (const [loc, entries] of Object.entries(plistLocales)) {
  const dir = path.join(resDir, `${loc}.lproj`);
  fs.mkdirSync(dir, { recursive: true });
  const lines = Object.entries(entries)
    .map(([k, v]) => `"${k}" = "${v}";`)
    .join('\n') + '\n';
  fs.writeFileSync(path.join(dir, 'InfoPlist.strings'), lines, 'utf8');
}

console.log('[write_mac_lproj] Wrote zh-Hans, zh-Hant, en, ja InfoPlist.strings.');
