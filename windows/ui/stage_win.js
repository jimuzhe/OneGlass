(function () {
  'use strict';

  const canvas = document.getElementById('stageVideo');
  const spinner = document.getElementById('waitingSpinner');
  const hotspot = document.getElementById('cornerHotspot');
  const exitBtn = document.getElementById('cornerExitAction');

  let dwellTimer = null;
  let hideTimer = null;
  let pendingMove = null;
  let moveRaf = false;
  let swapCmdCtrl = true;

  function rpc(action, extra) {
    return fetch('/ui-api', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(Object.assign({ action: action }, extra || {}))
    }).catch(() => {});
  }

  function extractAvcCodecFromAnnexB(bytes) {
    const len = bytes.length;
    for (let i = 0; i + 7 < len; i++) {
      let scLen = 0;
      if (bytes[i] === 0 && bytes[i + 1] === 0 && bytes[i + 2] === 1) {
        scLen = 3;
      } else if (bytes[i] === 0 && bytes[i + 1] === 0 && bytes[i + 2] === 0 && bytes[i + 3] === 1) {
        scLen = 4;
      }
      if (scLen > 0) {
        const nalPos = i + scLen;
        if (nalPos + 3 < len && (bytes[nalPos] & 0x1f) === 7) {
          const p = bytes[nalPos + 1].toString(16).padStart(2, '0');
          const c = bytes[nalPos + 2].toString(16).padStart(2, '0');
          const l = bytes[nalPos + 3].toString(16).padStart(2, '0');
          return 'avc1.' + p + c + l;
        }
        i += scLen;
      }
    }
    return 'avc1.42e028';
  }

  function computeNormalizedCoords(ev) {
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 1 || rect.height <= 1) return { nx: 0.5, ny: 0.5 };
    const vw = canvas.width || 1920;
    const vh = canvas.height || 1080;
    const scale = Math.min(rect.width / vw, rect.height / vh);
    const drawW = Math.max(1, vw * scale);
    const drawH = Math.max(1, vh * scale);
    const offX = rect.left + (rect.width - drawW) * 0.5;
    const offY = rect.top + (rect.height - drawH) * 0.5;
    return {
      nx: Math.min(1, Math.max(0, (ev.clientX - offX) / drawW)),
      ny: Math.min(1, Math.max(0, (ev.clientY - offY) / drawH))
    };
  }

  async function syncStageI18n() {
    try {
      const [locRes, stRes] = await Promise.all([
        fetch('/locales.json', { cache: 'no-store' }),
        fetch('/ui-state', { cache: 'no-store' })
      ]);
      if (locRes.ok && stRes.ok) {
        const bundle = await locRes.json();
        const st = await stRes.json();
        swapCmdCtrl = Boolean(st.config && st.config.swapCmdCtrl);
        const loc = st.locale || 'en';
        const catalogs = bundle.locales || bundle.strings || {};
        const tbl = catalogs[loc] || catalogs.en || {};
        if (tbl.stageDisconnect) exitBtn.textContent = tbl.stageDisconnect;
        if (tbl.stageDisconnectTip) exitBtn.setAttribute('title', tbl.stageDisconnectTip);
      }
    } catch (_) {}
  }

  function startStageStream() {
    if (typeof VideoDecoder === 'undefined') return;
    const ctx = canvas.getContext('2d', { alpha: false, desynchronized: true });
    let decoder = null;
    let activeCodec = '';
    let hasKey = false;
    let ts = 0;

    function ensureDecoder(codecStr) {
      if (decoder && decoder.state !== 'closed' && activeCodec === codecStr) return true;
      try {
        if (decoder && decoder.state !== 'closed') decoder.close();
      } catch (_) {}

      decoder = new VideoDecoder({
        output: function (frame) {
          try {
            const fw = frame.displayWidth || frame.codedWidth || 1920;
            const fh = frame.displayHeight || frame.codedHeight || 1080;
            if (canvas.width !== fw || canvas.height !== fh) {
              canvas.width = fw;
              canvas.height = fh;
            }
            ctx.drawImage(frame, 0, 0, fw, fh);
            spinner.classList.add('hidden');
          } finally {
            frame.close();
          }
        },
        error: function () {
          activeCodec = '';
          hasKey = false;
        }
      });

      const candidates = [codecStr, 'avc1.4d0033', 'avc1.42e028', 'avc1.640033'];
      for (let i = 0; i < candidates.length; i++) {
        try {
          decoder.configure({ codec: candidates[i], optimizeForLatency: true });
          activeCodec = codecStr;
          hasKey = false;
          return true;
        } catch (_) {}
      }
      return false;
    }

    (async function loop() {
      for (;;) {
        try {
          const resp = await fetch('/ui-stream/stage', { cache: 'no-store' });
          if (!resp.ok || !resp.body) {
            await new Promise((r) => setTimeout(r, 300));
            continue;
          }
          const reader = resp.body.getReader();
          let acc = new Uint8Array(0);

          for (;;) {
            const step = await reader.read();
            if (step.done) break;
            const inc = step.value;
            if (!inc || inc.length === 0) continue;

            const merged = new Uint8Array(acc.length + inc.length);
            merged.set(acc, 0);
            merged.set(inc, acc.length);
            acc = merged;

            let offset = 0;
            while (acc.length - offset >= 5) {
              const fLen =
                (acc[offset] |
                  (acc[offset + 1] << 8) |
                  (acc[offset + 2] << 16) |
                  (acc[offset + 3] << 24)) >>>
                0;
              const isKey = acc[offset + 4] === 1;
              if (fLen === 0) {
                offset += 5;
                continue;
              }
              if (acc.length - offset < 5 + fLen) break;
              const nalData = acc.subarray(offset + 5, offset + 5 + fLen);
              offset += 5 + fLen;

              if (isKey) {
                if (!ensureDecoder(extractAvcCodecFromAnnexB(nalData))) continue;
                hasKey = true;
              } else if (!hasKey || !decoder || decoder.state !== 'configured') {
                continue;
              }

              if (decoder.decodeQueueSize > 4 && !isKey) continue;

              try {
                decoder.decode(
                  new EncodedVideoChunk({
                    type: isKey ? 'key' : 'delta',
                    timestamp: (ts += 16666),
                    data: nalData
                  })
                );
              } catch (_) {
                hasKey = false;
              }
            }
            if (offset > 0) acc = acc.slice(offset);
          }
        } catch (_) {
          await new Promise((r) => setTimeout(r, 250));
        }
      }
    })();
  }

  hotspot.addEventListener('mouseenter', () => {
    clearTimeout(hideTimer);
    dwellTimer = setTimeout(() => {
      exitBtn.classList.add('visible');
    }, 650);
  });
  hotspot.addEventListener('mouseleave', () => {
    clearTimeout(dwellTimer);
    hideTimer = setTimeout(() => {
      if (!exitBtn.matches(':hover')) exitBtn.classList.remove('visible');
    }, 600);
  });
  exitBtn.addEventListener('mouseleave', () => {
    hideTimer = setTimeout(() => exitBtn.classList.remove('visible'), 400);
  });
  exitBtn.addEventListener('click', () => {
    exitBtn.classList.remove('visible');
    rpc('pop_host_top', {});
  });

  canvas.addEventListener('mousemove', (e) => {
    if (e.movementX === 0 && e.movementY === 0) return;
    pendingMove = computeNormalizedCoords(e);
    if (!moveRaf) {
      moveRaf = true;
      requestAnimationFrame(() => {
        moveRaf = false;
        if (pendingMove) rpc('stage_move', pendingMove);
      });
    }
  });

  canvas.addEventListener('mousedown', (e) => {
    canvas.focus();
    e.preventDefault();
    const pos = computeNormalizedCoords(e);
    rpc('stage_input', {
      event: { kind: 'mousedown', nx: pos.nx, ny: pos.ny, button: e.button, clickCount: e.detail || 1 }
    });
  });

  canvas.addEventListener('mouseup', (e) => {
    e.preventDefault();
    const pos = computeNormalizedCoords(e);
    rpc('stage_input', {
      event: { kind: 'mouseup', nx: pos.nx, ny: pos.ny, button: e.button, clickCount: e.detail || 1 }
    });
  });

  canvas.addEventListener('contextmenu', (e) => e.preventDefault());

  canvas.addEventListener(
    'wheel',
    (e) => {
      e.preventDefault();
      rpc('stage_input', {
        event: { kind: 'wheel', dx: Math.round(e.deltaX), dy: Math.round(e.deltaY) }
      });
    },
    { passive: false }
  );

  window.addEventListener('keydown', (e) => {
    if (e.ctrlKey && e.altKey && e.shiftKey && e.code === 'KeyQ') {
      e.preventDefault();
      rpc('pop_host_top', {});
      return;
    }
    e.preventDefault();
    rpc('stage_input', {
      event: { kind: 'keydown', code: e.code, swapCtrlCmd: swapCmdCtrl }
    });
  });

  window.addEventListener('keyup', (e) => {
    e.preventDefault();
    rpc('stage_input', {
      event: { kind: 'keyup', code: e.code, swapCtrlCmd: swapCmdCtrl }
    });
  });

  window.addEventListener('blur', () => {
    rpc('stage_input', { event: { kind: 'reset_modifiers' } });
  });

  syncStageI18n();
  setInterval(syncStageI18n, 2500);
  startStageStream();
})();
