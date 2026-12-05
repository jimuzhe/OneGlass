const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { ConfigStore } = require('../src/main/configStore');
const { LanHubServer } = require('../src/main/lanHubServer');
const { FileTransferService } = require('../src/main/fileTransferService');

async function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function runTests() {
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'lanscreen-e2e-'));
  console.log('[E2E] Temp workspace:', tmpRoot);

  // Simulate exact 3-machine setup: 1 Windows Display Host + MacBook Pro + MacBook Air
  const winStore = new ConfigStore(path.join(tmpRoot, 'win'));
  winStore.updateSettings({ deviceName: 'Windows-2K-Host', isDisplayHost: true, requirePinPairing: true });

  const mbpStore = new ConfigStore(path.join(tmpRoot, 'mbp'));
  mbpStore.updateSettings({ deviceName: 'MacBook-Pro', isDisplayHost: false });

  const mbaStore = new ConfigStore(path.join(tmpRoot, 'mba'));
  mbaStore.updateSettings({ deviceName: 'MacBook-Air', isDisplayHost: false });

  const winHub = new LanHubServer({
    configStore: winStore,
    getMonitorsFn: () => [
      { id: 101, label: '2K External', width: 2560, height: 1440, scaleFactor: 1, internal: false, isPrimary: true },
      { id: 102, label: 'Built-in Screen', width: 1920, height: 1080, scaleFactor: 1.5, internal: true, isPrimary: false }
    ]
  });
  const mbpHub = new LanHubServer({ configStore: mbpStore, getMonitorsFn: () => [] });
  const mbaHub = new LanHubServer({ configStore: mbaStore, getMonitorsFn: () => [] });

  let stageActivatedCount = 0;
  let stageRestoredLocalCount = 0;
  const mbpStates = [];
  const mbaStates = [];

  winHub.on('host-stage-activate', () => { stageActivatedCount++; });
  winHub.on('host-stage-restore-local', () => { stageRestoredLocalCount++; });
  mbpHub.on('extend-state-changed', (m) => mbpStates.push(m.status));
  mbaHub.on('extend-state-changed', (m) => mbaStates.push(m.status));

  await winHub.start();
  await mbpHub.start();
  await mbaHub.start();

  try {
    // 1. Direct Discovery Verification
    const addMbp = await mbpHub.addManualPeerByIp('127.0.0.1', winHub.wsPort);
    const addMba = await mbaHub.addManualPeerByIp('127.0.0.1', winHub.wsPort);
    assert.strictEqual(addMbp.ok, true, 'MBP should discover Windows Host');
    assert.strictEqual(addMba.ok, true, 'MBA should discover Windows Host');
    console.log('[PASS] 1/5 LAN HTTP/WS peer discovery verified');

    // 2. Unpaired Security Check
    const wsMbp = await mbpHub.ensureConnectedSocket(winStore.data.deviceId);
    const authRes = await new Promise((resolve) => {
      const handler = (raw) => {
        const msg = JSON.parse(raw.toString());
        if (msg.type === 'auth_required') {
          wsMbp.off('message', handler);
          resolve(msg);
        }
      };
      wsMbp.on('message', handler);
      setTimeout(() => {
        wsMbp.send(JSON.stringify({ type: 'extend_join', deviceId: mbpStore.data.deviceId, deviceName: 'MacBook-Pro', platform: 'darwin' }));
      }, 80);
    });
    assert.strictEqual(authRes.type, 'auth_required', 'Unpaired MBP must require PIN first');
    console.log('[PASS] 2/5 Office LAN PIN gate verified');

    // 3. Pair both MBP and MBA using Windows 4-digit PIN
    for (const [label, hub, store] of [['MBP', mbpHub, mbpStore], ['MBA', mbaHub, mbaStore]]) {
      const ws = await hub.ensureConnectedSocket(winStore.data.deviceId);
      const pairMsg = await new Promise((resolve) => {
        hub.once('pair-result', resolve);
        ws.send(JSON.stringify({
          type: 'pair_request',
          requestId: `req-${label}`,
          pin: winStore.data.pinCode,
          deviceId: store.data.deviceId,
          deviceName: store.data.deviceName,
          platform: 'darwin'
        }));
      });
      assert.strictEqual(pairMsg.ok, true, `${label} PIN pairing must succeed`);
      store.addTrustedPeer(winStore.data.deviceId, {
        deviceName: 'Windows-2K-Host',
        platform: 'win32',
        sharedSecret: pairMsg.sharedSecret
      });
    }
    console.log('[PASS] 3/5 Mutual 4-digit PIN pairing & persistent trust verified');

    // 4. Stack Takeover Order: Windows -> MBP joins -> MBA joins on top!
    const wsMba = await mbaHub.ensureConnectedSocket(winStore.data.deviceId);

    wsMbp.send(JSON.stringify({ type: 'extend_join', deviceId: mbpStore.data.deviceId, deviceName: 'MacBook-Pro', platform: 'darwin' }));
    await sleep(120);
    assert.deepStrictEqual(
      winHub.getDisplayStack().map((x) => x.deviceName),
      ['Windows-2K-Host', 'MacBook-Pro'],
      'Stack should have MBP on top of Windows'
    );
    assert.strictEqual(mbpStates[mbpStates.length - 1], 'active');

    wsMba.send(JSON.stringify({ type: 'extend_join', deviceId: mbaStore.data.deviceId, deviceName: 'MacBook-Air', platform: 'darwin' }));
    await sleep(120);
    assert.deepStrictEqual(
      winHub.getDisplayStack().map((x) => x.deviceName),
      ['Windows-2K-Host', 'MacBook-Pro', 'MacBook-Air'],
      'Stack should have MBA on top, MBP preserved at #2, Windows at base'
    );
    assert.strictEqual(mbpStates[mbpStates.length - 1], 'parked', 'MBP should automatically park');
    assert.strictEqual(mbaStates[mbaStates.length - 1], 'active', 'MBA should become active');
    console.log('[PASS] 4/5 3-device Display Ownership Stack push & parking verified');

    // 5. LIFO Fallback Order: MBA exits -> auto-resumes MBP -> MBP exits -> auto-restores Windows!
    wsMba.send(JSON.stringify({ type: 'extend_leave', deviceId: mbaStore.data.deviceId }));
    await sleep(120);
    assert.deepStrictEqual(
      winHub.getDisplayStack().map((x) => x.deviceName),
      ['Windows-2K-Host', 'MacBook-Pro'],
      'After MBA exits, stack must fall back to MBP'
    );
    assert.strictEqual(mbpStates[mbpStates.length - 1], 'active', 'MBP must automatically resume active state');

    wsMbp.send(JSON.stringify({ type: 'extend_leave', deviceId: mbpStore.data.deviceId }));
    await sleep(120);
    assert.deepStrictEqual(
      winHub.getDisplayStack().map((x) => x.deviceName),
      ['Windows-2K-Host'],
      'After MBP exits, stack must restore Windows native desktop'
    );
    assert.strictEqual(stageRestoredLocalCount, 1, 'Host stage window must restore local Windows desktop');
    console.log('[PASS] 5/6 Automatic LIFO exit fallback (MBA -> MBP -> Windows) verified');

    // 6. Multi-Monitor Independent Stacks & Cross-Screen Switching:
    // MBP takes External (101) while MBA simultaneously takes Internal (102) without parking MBP!
    wsMbp.send(JSON.stringify({ type: 'extend_join', monitorId: 101, deviceId: mbpStore.data.deviceId, deviceName: 'MacBook-Pro', platform: 'darwin' }));
    wsMba.send(JSON.stringify({ type: 'extend_join', monitorId: 102, deviceId: mbaStore.data.deviceId, deviceName: 'MacBook-Air', platform: 'darwin' }));
    await sleep(140);

    assert.deepStrictEqual(
      winHub.getDisplayStack(101).map((x) => x.deviceName),
      ['Windows-2K-Host', 'MacBook-Pro'],
      'Monitor 101 should be owned by MBP'
    );
    assert.deepStrictEqual(
      winHub.getDisplayStack(102).map((x) => x.deviceName),
      ['Windows-2K-Host', 'MacBook-Air'],
      'Monitor 102 should simultaneously be owned by MBA'
    );
    assert.strictEqual(mbpStates[mbpStates.length - 1], 'active', 'MBP stays active on 101 while MBA uses 102');
    assert.strictEqual(mbaStates[mbaStates.length - 1], 'active', 'MBA stays active on 102');

    // Now MBA switches from 102 onto 101 -> 102 restores Windows desktop, 101 parks MBP under MBA!
    wsMba.send(JSON.stringify({ type: 'extend_join', monitorId: 101, deviceId: mbaStore.data.deviceId, deviceName: 'MacBook-Air', platform: 'darwin' }));
    await sleep(140);
    assert.deepStrictEqual(
      winHub.getDisplayStack(102).map((x) => x.deviceName),
      ['Windows-2K-Host'],
      'Monitor 102 must automatically release back to Windows desktop when MBA switches to 101'
    );
    assert.deepStrictEqual(
      winHub.getDisplayStack(101).map((x) => x.deviceName),
      ['Windows-2K-Host', 'MacBook-Pro', 'MacBook-Air'],
      'Monitor 101 must stack MBA on top of MBP'
    );
    assert.strictEqual(mbpStates[mbpStates.length - 1], 'parked', 'MBP parks on 101 when MBA switches onto 101');
    console.log('[PASS] 6/7 Multi-monitor independent ownership stacks & cross-screen switching verified!');

    // 7. Bidirectional LAN High-Speed File Transfer & Security Check:
    const winDirs = {
      downloads: path.join(tmpRoot, 'win-fs', 'Downloads'),
      desktop: path.join(tmpRoot, 'win-fs', 'Desktop'),
      documents: path.join(tmpRoot, 'win-fs', 'Documents')
    };
    const mbpDirs = {
      downloads: path.join(tmpRoot, 'mbp-fs', 'Downloads'),
      desktop: path.join(tmpRoot, 'mbp-fs', 'Desktop'),
      documents: path.join(tmpRoot, 'mbp-fs', 'Documents')
    };
    Object.values(winDirs).forEach((d) => fs.mkdirSync(d, { recursive: true }));
    Object.values(mbpDirs).forEach((d) => fs.mkdirSync(d, { recursive: true }));

    const receivedEvents = [];
    const winFileSvc = new FileTransferService({
      configStore: winStore,
      lanHub: winHub,
      getDownloadsDirFn: () => winDirs.downloads,
      getRootDirsFn: () => winDirs,
      onReceivedFile: (info) => receivedEvents.push(info)
    });
    winHub.fileHttpHandler = (req, res) => winFileSvc.handleHttpRequest(req, res);

    const mbpFileSvc = new FileTransferService({
      configStore: mbpStore,
      lanHub: mbpHub,
      getDownloadsDirFn: () => mbpDirs.downloads,
      getRootDirsFn: () => mbpDirs
    });

    // 7a. Unpaired peer must be rejected (401)
    const rogueStore = new ConfigStore(path.join(tmpRoot, 'rogue'));
    const rogueHub = new LanHubServer({ configStore: rogueStore, getMonitorsFn: () => [] });
    await rogueHub.start();
    await rogueHub.addManualPeerByIp('127.0.0.1', winHub.wsPort);
    const rogueFileSvc = new FileTransferService({
      configStore: rogueStore,
      lanHub: rogueHub,
      getDownloadsDirFn: () => path.join(tmpRoot, 'rogue-dl')
    });
    const rogueList = await rogueFileSvc.listRemoteDirectory(winStore.data.deviceId, 'downloads', '');
    assert.strictEqual(rogueList.ok, false, 'Unpaired rogue peer must not read remote directories');
    rogueHub.stop();

    // 7b. MBP sends 2.5MB binary file twice -> exact SHA-256 + collision-free rename
    const payloadBuf = crypto.randomBytes(2560 * 1024);
    const expectedHash = crypto.createHash('sha256').update(payloadBuf).digest('hex');
    const mbpSrcFile = path.join(mbpDirs.desktop, 'design-bundle.bin');
    fs.writeFileSync(mbpSrcFile, payloadBuf);

    const sendRes1 = await mbpFileSvc.sendFilesToPeer(winStore.data.deviceId, [mbpSrcFile]);
    assert.strictEqual(sendRes1.ok, true, 'First file upload must succeed');
    const sendRes2 = await mbpFileSvc.sendFilesToPeer(winStore.data.deviceId, [mbpSrcFile]);
    assert.strictEqual(sendRes2.ok, true, 'Second duplicate-name upload must succeed');

    const saved1 = path.join(winDirs.downloads, 'design-bundle.bin');
    const saved2 = path.join(winDirs.downloads, 'design-bundle (1).bin');
    assert.strictEqual(fs.existsSync(saved1), true, 'Original filename saved on Windows');
    assert.strictEqual(fs.existsSync(saved2), true, 'Collision-free (1) filename saved on Windows');
    assert.strictEqual(
      crypto.createHash('sha256').update(fs.readFileSync(saved1)).digest('hex'),
      expectedHash,
      'Uploaded binary SHA-256 must match exactly'
    );
    assert.strictEqual(receivedEvents.length, 2, 'Host received-file hook fired twice');

    // 7c. MBP browses Windows Desktop subfolder & pulls file back to Mac Downloads
    fs.mkdirSync(path.join(winDirs.desktop, 'reports'), { recursive: true });
    const winReportBuf = Buffer.from('OneGlass Cross-Platform LAN File Pull Verification 2026', 'utf8');
    fs.writeFileSync(path.join(winDirs.desktop, 'reports', 'q4-summary.txt'), winReportBuf);

    const listDesktop = await mbpFileSvc.listRemoteDirectory(winStore.data.deviceId, 'desktop', '');
    assert.strictEqual(listDesktop.ok, true);
    assert.strictEqual(listDesktop.entries.some((e) => e.name === 'reports' && e.isDir), true);

    const traversalTry = await mbpFileSvc.listRemoteDirectory(winStore.data.deviceId, 'desktop', '../../');
    assert.strictEqual(traversalTry.ok, false, 'Directory traversal outside scoped root must be blocked');

    const pullRes = await mbpFileSvc.pullRemoteFile(winStore.data.deviceId, 'desktop', 'reports/q4-summary.txt');
    assert.strictEqual(pullRes.ok, true, 'Pulling remote file must succeed');
    assert.strictEqual(
      fs.readFileSync(pullRes.savedPath, 'utf8'),
      winReportBuf.toString('utf8'),
      'Pulled file content in Mac Downloads must match Windows Desktop source'
    );
    console.log('[PASS] 7/8 Bidirectional LAN file transfer (upload, collision-safe, browse, pull & auth) verified!');

    // 8. Privacy Desensitization, 14-Day Trial & Release vs DEBUG Switcher Verification:
    const freshStore = new ConfigStore(path.join(tmpRoot, 'fresh-user'));
    const rawHost = os.hostname().replace(/\.local$/i, '').trim();
    if (rawHost && rawHost.length > 3 && !/^MacBook|^Windows/i.test(rawHost)) {
      assert.strictEqual(
        freshStore.data.deviceName.includes(rawHost),
        false,
        'Fresh deviceName must not leak raw os.hostname()'
      );
    }
    const releaseTrial = freshStore.getPublicProfile(false);
    assert.strictEqual(releaseTrial.isDebugBuild, false);
    assert.strictEqual(releaseTrial.licenseState.status, 'trial');
    assert.strictEqual(releaseTrial.licenseState.isProActive, true);
    assert.strictEqual(releaseTrial.licenseState.daysLeft, 14);

    // DEBUG override works in Debug build, and is strictly ignored in Release build
    freshStore.updateSettings({ license: { debugOverride: 'expired' }, _isDebugBuild: true });
    assert.strictEqual(freshStore.getPublicProfile(true).licenseState.status, 'expired');
    assert.strictEqual(freshStore.getPublicProfile(true).licenseState.isProActive, false);
    assert.strictEqual(
      freshStore.getPublicProfile(false).licenseState.status,
      'trial',
      'Release build must ignore debugOverride'
    );
    console.log('[PASS] 8/8 Hostname privacy desensitization, 14-day trial & Release/Debug isolation verified!');
  } finally {
    winHub.stop();
    mbpHub.stop();
    mbaHub.stop();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}

runTests().catch((err) => {
  console.error('[E2E FAILED]', err);
  process.exit(1);
});
