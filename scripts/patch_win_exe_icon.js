const fs = require('fs');
const path = require('path');
const ResEdit = require('resedit');

const exePath = path.resolve(__dirname, '..', 'dist', 'OneGlass-win32-x64', 'OneGlass.exe');
const icoPath = path.resolve(__dirname, '..', 'assets', 'icon.ico');

if (!fs.existsSync(exePath) || !fs.existsSync(icoPath)) {
  console.warn('[patch_win_exe_icon] Missing exe or ico, skipping PE icon patch.');
  process.exit(0);
}

const exeData = fs.readFileSync(exePath);
const exe = ResEdit.NtExecutable.from(exeData, { ignoreCert: true });
const res = ResEdit.NtExecutableResource.from(exe);
const iconFile = ResEdit.Data.IconFile.from(fs.readFileSync(icoPath));

const iconGroups = ResEdit.Resource.IconGroupEntry.fromEntries(res.entries);
const groupId = iconGroups.length > 0 ? iconGroups[0].id : 101;
const lang = iconGroups.length > 0 ? iconGroups[0].lang : 1033;

ResEdit.Resource.IconGroupEntry.replaceIconsForResource(
  res.entries,
  groupId,
  lang,
  iconFile.icons.map((item) => item.data)
);

res.outputResource(exe);
const newBinary = Buffer.from(exe.generate());
fs.writeFileSync(exePath, newBinary);
console.log('[patch_win_exe_icon] Embedded OneGlass.ico into OneGlass.exe successfully!');
