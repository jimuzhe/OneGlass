const fs = require('fs');
const path = require('path');
const os = require('os');
const http = require('http');
const crypto = require('crypto');
const { URL } = require('url');
const { resolveLocale, translate } = require('../shared/i18n');

function sanitizeFileName(rawName) {
  const base = path.basename(String(rawName || 'file')).trim();
  const cleaned = base.replace(/[<>:"/\\|?*\x00-\x1f]/g, '_');
  return cleaned || 'transfer.bin';
}

function pickUniqueDestPath(dirPath, desiredName) {
  fs.mkdirSync(dirPath, { recursive: true });
  const ext = path.extname(desiredName);
  const stem = path.basename(desiredName, ext);
  let candidate = path.join(dirPath, desiredName);
  let idx = 1;
  while (fs.existsSync(candidate) || fs.existsSync(`${candidate}.part`)) {
    candidate = path.join(dirPath, `${stem} (${idx})${ext}`);
    idx++;
  }
  return candidate;
}

class FileTransferService {
  constructor({ configStore, lanHub, getDownloadsDirFn, getRootDirsFn, onProgress, onReceivedFile }) {
    this.configStore = configStore;
    this.lanHub = lanHub;
    this.getDownloadsDirFn =
      getDownloadsDirFn || (() => path.join(os.homedir(), 'Downloads'));
    this.getRootDirsFn =
      getRootDirsFn ||
      (() => ({
        downloads: path.join(os.homedir(), 'Downloads'),
        desktop: path.join(os.homedir(), 'Desktop'),
        documents: path.join(os.homedir(), 'Documents')
      }));
    this.onProgress = onProgress || (() => {});
    this.onReceivedFile = onReceivedFile || (() => {});
  }

  _t(key) {
    const loc = resolveLocale(this.configStore && this.configStore.data ? this.configStore.data.language : 'system');
    return translate(loc, key);
  }

  _buildAuthHeaders(targetPeerId) {
    const myId = this.configStore.data.deviceId;
    const ts = String(Date.now());
    const trusted = this.configStore.getTrustedPeer(targetPeerId);
    const sig =
      trusted && trusted.sharedSecret
        ? crypto.createHmac('sha256', trusted.sharedSecret).update(`${myId}:${ts}`).digest('hex')
        : '';
    return {
      'x-oneglass-peer': myId,
      'x-oneglass-ts': ts,
      'x-oneglass-sig': sig
    };
  }

  _verifyHttpAuth(req) {
    const peerId = String(req.headers['x-oneglass-peer'] || '');
    if (!this.configStore.data.requirePinPairing) {
      return { ok: true, peerId: peerId || 'lan-peer' };
    }
    const ts = Number(req.headers['x-oneglass-ts'] || 0);
    const sig = String(req.headers['x-oneglass-sig'] || '');
    if (!peerId || !sig || Math.abs(Date.now() - ts) > 600_000) {
      return { ok: false };
    }
    const trusted = this.configStore.getTrustedPeer(peerId);
    if (!trusted || !trusted.sharedSecret) {
      return { ok: false };
    }
    const expected = crypto
      .createHmac('sha256', trusted.sharedSecret)
      .update(`${peerId}:${ts}`)
      .digest('hex');
    if (expected.length !== sig.length) return { ok: false };
    const match = crypto.timingSafeEqual(Buffer.from(expected), Buffer.from(sig));
    return match ? { ok: true, peerId, peerName: trusted.deviceName } : { ok: false };
  }

  _resolveScopedPath(rootKey, subRel) {
    const roots = this.getRootDirsFn();
    const baseDir = roots[rootKey] || roots.downloads;
    if (!baseDir || !fs.existsSync(baseDir)) {
      return null;
    }
    const realRoot = fs.realpathSync(baseDir);
    const normalizedSub = String(subRel || '')
      .replace(/\\/g, '/')
      .replace(/^\/+/, '');
    const joined = path.resolve(realRoot, normalizedSub);
    if (joined !== realRoot && !joined.startsWith(realRoot + path.sep)) {
      return null;
    }
    if (!fs.existsSync(joined)) {
      return null;
    }
    const realTarget = fs.realpathSync(joined);
    if (realTarget !== realRoot && !realTarget.startsWith(realRoot + path.sep)) {
      return null;
    }
    return { realRoot, realTarget, normalizedSub };
  }

  handleHttpRequest(req, res) {
    const auth = this._verifyHttpAuth(req);
    if (!auth.ok) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: false, errorCode: 'ERR_AUTH_REQUIRED', error: this._t('ERR_AUTH_REQUIRED') }));
      return;
    }

    const parsed = new URL(req.url, 'http://127.0.0.1');

    if (req.method === 'GET' && parsed.pathname === '/file/list') {
      const rootKey = parsed.searchParams.get('root') || 'downloads';
      const sub = parsed.searchParams.get('sub') || '';
      const scoped = this._resolveScopedPath(rootKey, sub);
      if (!scoped) {
        res.writeHead(404, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, errorCode: 'ERR_DIR_NOT_FOUND', error: this._t('ERR_DIR_NOT_FOUND') }));
        return;
      }

      try {
        const dirents = fs.readdirSync(scoped.realTarget, { withFileTypes: true });
        const entries = [];
        for (const d of dirents) {
          if (!d.name || d.name.startsWith('.')) continue;
          const lower = d.name.toLowerCase();
          if (lower === 'desktop.ini' || lower === 'thumbs.db' || lower.endsWith('.part')) continue;
          const full = path.join(scoped.realTarget, d.name);
          try {
            const st = fs.statSync(full);
            const relPath = scoped.normalizedSub ? `${scoped.normalizedSub}/${d.name}` : d.name;
            entries.push({
              name: d.name,
              isDir: st.isDirectory(),
              size: st.isDirectory() ? 0 : st.size,
              mtimeMs: st.mtimeMs,
              relPath
            });
          } catch (_) {}
          if (entries.length >= 180) break;
        }

        entries.sort((a, b) => {
          if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
          return b.mtimeMs - a.mtimeMs;
        });

        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: true, root: rootKey, subPath: scoped.normalizedSub, entries }));
      } catch (err) {
        res.writeHead(500, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: err.message }));
      }
      return;
    }

    if (req.method === 'GET' && parsed.pathname === '/file/download') {
      const rootKey = parsed.searchParams.get('root') || 'downloads';
      const rel = parsed.searchParams.get('rel') || '';
      const scoped = this._resolveScopedPath(rootKey, rel);
      if (!scoped) {
        res.writeHead(404, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, errorCode: 'ERR_FILE_NOT_FOUND', error: this._t('ERR_FILE_NOT_FOUND') }));
        return;
      }

      try {
        const st = fs.statSync(scoped.realTarget);
        if (!st.isFile()) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, errorCode: 'ERR_FILE_NOT_FOUND', error: this._t('ERR_FILE_NOT_FOUND') }));
          return;
        }
        res.writeHead(200, {
          'Content-Type': 'application/octet-stream',
          'Content-Length': st.size,
          'X-OneGlass-Filename': encodeURIComponent(path.basename(scoped.realTarget))
        });
        const rs = fs.createReadStream(scoped.realTarget, { highWaterMark: 256 * 1024 });
        rs.on('error', () => res.destroy());
        rs.pipe(res);
      } catch (err) {
        res.writeHead(500, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: err.message }));
      }
      return;
    }

    if (req.method === 'POST' && parsed.pathname === '/file/upload') {
      const rawName = parsed.searchParams.get('name') || 'file.bin';
      const expectedSize = Number(parsed.searchParams.get('size') || 0);
      const transferId = parsed.searchParams.get('tid') || crypto.randomUUID();
      const safeName = sanitizeFileName(rawName);
      const downloadsDir = this.getDownloadsDirFn();
      const finalPath = pickUniqueDestPath(downloadsDir, safeName);
      const partPath = `${finalPath}.part`;

      let received = 0;
      let lastReportTs = 0;
      const startTs = Date.now();
      const ws = fs.createWriteStream(partPath, { highWaterMark: 256 * 1024 });

      const cleanupPart = () => {
        try {
          ws.destroy();
          if (fs.existsSync(partPath)) fs.unlinkSync(partPath);
        } catch (_) {}
      };

      req.on('data', (chunk) => {
        received += chunk.length;
        const now = Date.now();
        if (now - lastReportTs >= 120) {
          lastReportTs = now;
          const elapsedSec = Math.max(0.05, (now - startTs) / 1000);
          const speedMBps = Number((received / 1048576 / elapsedSec).toFixed(1));
          const pct = expectedSize > 0 ? Math.min(99, Math.round((received / expectedSize) * 100)) : 50;
          this.onProgress({
            transferId,
            direction: 'receive',
            fileName: path.basename(finalPath),
            transferred: received,
            total: expectedSize,
            percent: pct,
            speedMBps,
            status: 'transferring'
          });
        }
      });

      req.pipe(ws);

      ws.on('finish', () => {
        try {
          fs.renameSync(partPath, finalPath);
          const finalName = path.basename(finalPath);
          this.onProgress({
            transferId,
            direction: 'receive',
            fileName: finalName,
            savedPath: finalPath,
            transferred: received,
            total: expectedSize || received,
            percent: 100,
            speedMBps: 0,
            status: 'done'
          });
          this.onReceivedFile({
            transferId,
            fileName: finalName,
            savedPath: finalPath,
            size: received,
            fromPeerId: auth.peerId
          });
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: true, savedName: finalName, size: received }));
        } catch (err) {
          cleanupPart();
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: err.message }));
        }
      });

      ws.on('error', (err) => {
        cleanupPart();
        if (!res.headersSent) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: err.message }));
        }
      });

      req.on('aborted', cleanupPart);
      return;
    }

    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: false, error: 'Unknown file endpoint' }));
  }

  _getPeerEndpoint(targetPeerId) {
    const peer = this.lanHub.peers.get(targetPeerId);
    if (!peer || !peer.ip || !peer.wsPort) {
      throw new Error(this._t('ERR_PEER_OFFLINE'));
    }
    return { ip: peer.ip, port: peer.wsPort };
  }

  async sendFilesToPeer(targetPeerId, filePaths) {
    const validFiles = [];
    for (const fp of filePaths || []) {
      if (!fp || typeof fp !== 'string') continue;
      try {
        const st = fs.statSync(fp);
        if (st.isFile()) {
          validFiles.push({ filePath: fp, fileName: path.basename(fp), size: st.size });
        }
      } catch (_) {}
    }
    if (validFiles.length === 0) {
      return { ok: false, errorCode: 'ERR_SELECT_VALID_FILE', error: this._t('ERR_SELECT_VALID_FILE') };
    }

    const endpoint = this._getPeerEndpoint(targetPeerId);
    const results = [];

    for (const item of validFiles) {
      const transferId = crypto.randomUUID();
      const res = await this._uploadSingleFile(targetPeerId, endpoint, item, transferId);
      if (!res.ok) return res;
      results.push(res);
    }

    return { ok: true, count: results.length, files: results };
  }

  _uploadSingleFile(targetPeerId, endpoint, item, transferId) {
    return new Promise((resolve) => {
      const query = `name=${encodeURIComponent(item.fileName)}&size=${item.size}&tid=${encodeURIComponent(transferId)}`;
      const headers = {
        ...this._buildAuthHeaders(targetPeerId),
        'Content-Type': 'application/octet-stream',
        'Content-Length': item.size
      };

      const req = http.request(
        {
          hostname: endpoint.ip,
          port: endpoint.port,
          path: `/file/upload?${query}`,
          method: 'POST',
          headers,
          agent: false
        },
        (res) => {
          let body = '';
          res.on('data', (c) => { body += c; });
          res.on('end', () => {
            try {
              const parsed = JSON.parse(body);
              if (res.statusCode === 200 && parsed.ok) {
                this.onProgress({
                  transferId,
                  direction: 'send',
                  fileName: item.fileName,
                  transferred: item.size,
                  total: item.size,
                  percent: 100,
                  speedMBps: 0,
                  status: 'done'
                });
                resolve({ ok: true, fileName: item.fileName, savedName: parsed.savedName });
              } else {
                this.onProgress({
                  transferId,
                  direction: 'send',
                  fileName: item.fileName,
                  percent: 0,
                  status: 'error',
                  error: parsed.error || 'HTTP ' + res.statusCode
                });
                resolve({ ok: false, errorCode: parsed.errorCode, error: parsed.error || `HTTP ${res.statusCode}` });
              }
            } catch (_) {
              resolve({ ok: false, errorCode: 'ERR_CONNECT_FAILED', error: this._t('ERR_CONNECT_FAILED') });
            }
          });
        }
      );

      req.on('error', (err) => {
        this.onProgress({
          transferId,
          direction: 'send',
          fileName: item.fileName,
          percent: 0,
          status: 'error',
          error: err.message
        });
        resolve({ ok: false, error: err.message });
      });

      const rs = fs.createReadStream(item.filePath, { highWaterMark: 256 * 1024 });
      let sent = 0;
      let lastTs = 0;
      const startTs = Date.now();

      rs.on('data', (chunk) => {
        sent += chunk.length;
        const now = Date.now();
        if (now - lastTs >= 100) {
          lastTs = now;
          const elapsedSec = Math.max(0.05, (now - startTs) / 1000);
          const speedMBps = Number((sent / 1048576 / elapsedSec).toFixed(1));
          const pct = item.size > 0 ? Math.min(99, Math.round((sent / item.size) * 100)) : 50;
          this.onProgress({
            transferId,
            direction: 'send',
            fileName: item.fileName,
            transferred: sent,
            total: item.size,
            percent: pct,
            speedMBps,
            status: 'transferring'
          });
        }
      });

      rs.on('error', (err) => {
        req.destroy(err);
      });

      rs.pipe(req);
    });
  }

  listRemoteDirectory(targetPeerId, rootKey = 'downloads', subPath = '') {
    return new Promise((resolve) => {
      let endpoint;
      try {
        endpoint = this._getPeerEndpoint(targetPeerId);
      } catch (err) {
        resolve({ ok: false, error: err.message });
        return;
      }

      const query = `root=${encodeURIComponent(rootKey)}&sub=${encodeURIComponent(subPath)}`;
      const req = http.request(
        {
          hostname: endpoint.ip,
          port: endpoint.port,
          path: `/file/list?${query}`,
          method: 'GET',
          headers: this._buildAuthHeaders(targetPeerId),
          timeout: 4000,
          agent: false
        },
        (res) => {
          let body = '';
          res.on('data', (c) => { body += c; });
          res.on('end', () => {
            try {
              resolve(JSON.parse(body));
            } catch (_) {
              resolve({ ok: false, errorCode: 'ERR_DIR_NOT_FOUND', error: this._t('ERR_DIR_NOT_FOUND') });
            }
          });
        }
      );
      req.on('error', (err) => resolve({ ok: false, error: err.message }));
      req.on('timeout', () => {
        req.destroy();
        resolve({ ok: false, errorCode: 'ERR_JOIN_TIMEOUT', error: this._t('ERR_JOIN_TIMEOUT') });
      });
      req.end();
    });
  }

  pullRemoteFile(targetPeerId, rootKey, relPath) {
    return new Promise((resolve) => {
      let endpoint;
      try {
        endpoint = this._getPeerEndpoint(targetPeerId);
      } catch (err) {
        resolve({ ok: false, error: err.message });
        return;
      }

      const transferId = crypto.randomUUID();
      const query = `root=${encodeURIComponent(rootKey || 'downloads')}&rel=${encodeURIComponent(relPath || '')}`;

      const req = http.request(
        {
          hostname: endpoint.ip,
          port: endpoint.port,
          path: `/file/download?${query}`,
          method: 'GET',
          headers: this._buildAuthHeaders(targetPeerId),
          agent: false
        },
        (res) => {
          if (res.statusCode !== 200) {
            let errBody = '';
            res.on('data', (c) => { errBody += c; });
            res.on('end', () => {
              try {
                const j = JSON.parse(errBody);
                resolve({ ok: false, error: j.error || `HTTP ${res.statusCode}` });
              } catch (_) {
                resolve({ ok: false, error: `HTTP ${res.statusCode}` });
              }
            });
            return;
          }

          const total = Number(res.headers['content-length'] || 0);
          const rawHeaderName = res.headers['x-oneglass-filename']
            ? decodeURIComponent(String(res.headers['x-oneglass-filename']))
            : path.basename(relPath || 'download.bin');
          const safeName = sanitizeFileName(rawHeaderName);
          const downloadsDir = this.getDownloadsDirFn();
          const finalPath = pickUniqueDestPath(downloadsDir, safeName);
          const partPath = `${finalPath}.part`;
          const ws = fs.createWriteStream(partPath, { highWaterMark: 256 * 1024 });

          let received = 0;
          let lastTs = 0;
          const startTs = Date.now();

          res.on('data', (chunk) => {
            received += chunk.length;
            const now = Date.now();
            if (now - lastTs >= 100) {
              lastTs = now;
              const elapsedSec = Math.max(0.05, (now - startTs) / 1000);
              const speedMBps = Number((received / 1048576 / elapsedSec).toFixed(1));
              const pct = total > 0 ? Math.min(99, Math.round((received / total) * 100)) : 50;
              this.onProgress({
                transferId,
                direction: 'pull',
                fileName: path.basename(finalPath),
                transferred: received,
                total,
                percent: pct,
                speedMBps,
                status: 'transferring'
              });
            }
          });

          res.pipe(ws);

          ws.on('finish', () => {
            try {
              fs.renameSync(partPath, finalPath);
              const finalName = path.basename(finalPath);
              this.onProgress({
                transferId,
                direction: 'pull',
                fileName: finalName,
                savedPath: finalPath,
                transferred: received,
                total: total || received,
                percent: 100,
                speedMBps: 0,
                status: 'done'
              });
              resolve({ ok: true, fileName: finalName, savedPath: finalPath, size: received });
            } catch (err) {
              try { if (fs.existsSync(partPath)) fs.unlinkSync(partPath); } catch (_) {}
              resolve({ ok: false, error: err.message });
            }
          });

          ws.on('error', (err) => {
            try { if (fs.existsSync(partPath)) fs.unlinkSync(partPath); } catch (_) {}
            resolve({ ok: false, error: err.message });
          });
        }
      );

      req.on('error', (err) => resolve({ ok: false, error: err.message }));
      req.end();
    });
  }
}

module.exports = { FileTransferService };
