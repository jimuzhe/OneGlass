(function () {
  'use strict';

  const canvas = document.getElementById('stageVideo');
  const spinner = document.getElementById('waitingSpinner');
  const hotspot = document.getElementById('cornerHotspot');
  const actionGroup = document.getElementById('cornerActionGroup');
  const peekBtn = document.getElementById('cornerPeekAction');
  const exitBtn = document.getElementById('cornerExitAction');

  let dwellTimer = null;
  let hideTimer = null;
  let pendingMove = null;
  let moveRaf = false;
  let swapCmdCtrl = true;
  let stageFillScreen = true;

  function rpc(action, extra) {
    return fetch('/ui-api', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(Object.assign({ action: action }, extra || {}))
    }).catch(() => {});
  }

  function splitAnnexBNalus(bytes) {
    const starts = [];
    const n = bytes.length;
    let i = 0;
    while (i + 3 < n) {
      if (bytes[i] === 0 && bytes[i + 1] === 0) {
        if (bytes[i + 2] === 1) {
          starts.push([i, 3]);
          i += 3;
          continue;
        }
        if (i + 3 < n && bytes[i + 2] === 0 && bytes[i + 3] === 1) {
          starts.push([i, 4]);
          i += 4;
          continue;
        }
      }
      i += 1;
    }
    const nalus = [];
    for (let k = 0; k < starts.length; k++) {
      const pStart = starts[k][0] + starts[k][1];
      const pEnd = k + 1 < starts.length ? starts[k + 1][0] : n;
      if (pEnd > pStart) {
        nalus.push(bytes.subarray(pStart, pEnd));
      }
    }
    return nalus;
  }

  function buildAvcCDescription(sps, pps) {
    const out = new Uint8Array(11 + sps.length + pps.length);
    out[0] = 1;
    out[1] = sps[1];
    out[2] = sps[2];
    out[3] = sps[3];
    out[4] = 0xff;
    out[5] = 0xe1;
    out[6] = (sps.length >> 8) & 0xff;
    out[7] = sps.length & 0xff;
    out.set(sps, 8);
    let o = 8 + sps.length;
    out[o++] = 1;
    out[o++] = (pps.length >> 8) & 0xff;
    out[o++] = pps.length & 0xff;
    out.set(pps, o);
    return out;
  }

  function computeNormalizedCoords(ev) {
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 1 || rect.height <= 1) return { nx: 0.5, ny: 0.5 };
    if (stageFillScreen) {
      return {
        nx: Math.min(1, Math.max(0, (ev.clientX - rect.left) / rect.width)),
        ny: Math.min(1, Math.max(0, (ev.clientY - rect.top) / rect.height))
      };
    }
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
        stageFillScreen =
          st.stageFillScreen !== undefined
            ? Boolean(st.stageFillScreen)
            : Boolean(!st.config || st.config.adaptiveAspectFill !== false);
        canvas.classList.toggle('fill-screen', stageFillScreen);
        const loc = st.locale || 'en';
        const catalogs = bundle.locales || bundle.strings || {};
        const tbl = catalogs[loc] || catalogs.en || {};
        if (tbl.stagePeekDesktop && peekBtn) peekBtn.textContent = tbl.stagePeekDesktop;
        if (tbl.stagePeekTip && peekBtn) peekBtn.setAttribute('title', tbl.stagePeekTip);
        if (tbl.stageDisconnect) exitBtn.textContent = tbl.stageDisconnect;
        if (tbl.stageDisconnectTip) exitBtn.setAttribute('title', tbl.stageDisconnectTip);
      }
    } catch (_) {}
  }

  function startStageStream() {
    if (typeof VideoDecoder === 'undefined') return;
    const ctx = canvas.getContext('2d', { alpha: false, desynchronized: true });
    let decoder = null;
    let activeSig = '';
    let lastSps = null;
    let lastPps = null;
    let useSoftware = false;
    let hadHwFrame = false;
    let hasKey = false;
    let ts = 0;
    let lastIdrReqMs = 0;

    function requestIdrThrottled() {
      const now = performance.now();
      if (now - lastIdrReqMs >= 350) {
        lastIdrReqMs = now;
        rpc('request_idr');
      }
    }

    async function configureAvcCDecoder(sps, pps) {
      const p = sps[1].toString(16).padStart(2, '0');
      const c = sps[2].toString(16).padStart(2, '0');
      const l = sps[3].toString(16).padStart(2, '0');
      const codecStr = 'avc1.' + p + c + l;
      const sig = Array.from(sps).join(',') + '|' + Array.from(pps).join(',') + '|' + (useSoftware ? 'sw' : 'hw');
      if (decoder && decoder.state === 'configured' && activeSig === sig) return true;
      try {
        if (decoder && decoder.state !== 'closed') decoder.close();
      } catch (_) {}

      const avcC = buildAvcCDescription(sps, pps);
      decoder = new VideoDecoder({
        output: function (frame) {
          try {
            if (!useSoftware) hadHwFrame = true;
            const fw = frame.displayWidth || frame.codedWidth || 1920;
            const fh = frame.displayHeight || frame.codedHeight || 1080;
            if (canvas.width !== fw || canvas.height !== fh) {
              canvas.width = fw;
              canvas.height = fh;
              ctx.imageSmoothingEnabled = false;
            }
            ctx.drawImage(frame, 0, 0, fw, fh);
            spinner.classList.add('hidden');
          } finally {
            frame.close();
          }
        },
        error: function () {
          activeSig = '';
          hasKey = false;
          if (!hadHwFrame) {
            const alreadySw = useSoftware;
            useSoftware = true;
            if (alreadySw) {
              rpc('decoder_cap_fallback');
              return;
            }
          }
          requestIdrThrottled();
        }
      });

      const accelModes = useSoftware ? ['prefer-software'] : ['no-preference', 'prefer-software'];
      const codecs = [codecStr, 'avc1.640034', 'avc1.640033', 'avc1.4d0033', 'avc1.42e034', 'avc1.42e02a'];
      for (let m = 0; m < accelModes.length; m++) {
        for (let i = 0; i < codecs.length; i++) {
          const cfg = {
            codec: codecs[i],
            description: avcC,
            optimizeForLatency: true,
            hardwareAcceleration: accelModes[m]
          };
          try {
            if (typeof VideoDecoder.isConfigSupported === 'function') {
              const sup = await VideoDecoder.isConfigSupported(cfg);
              if (!sup || !sup.supported) continue;
            }
            decoder.configure(cfg);
            if (accelModes[m] === 'prefer-software') useSoftware = true;
            activeSig = Array.from(sps).join(',') + '|' + Array.from(pps).join(',') + '|' + (useSoftware ? 'sw' : 'hw');
            hasKey = false;
            return true;
          } catch (_) {}
        }
      }
      return false;
    }

    (async function loop() {
      let rxBuf = new Uint8Array(2 * 1024 * 1024);
      let rxLen = 0;
      for (;;) {
        try {
          const resp = await fetch('/ui-stream/stage', { cache: 'no-store' });
          if (!resp.ok || !resp.body) {
            await new Promise((r) => setTimeout(r, 250));
            continue;
          }
          const reader = resp.body.getReader();
          rxLen = 0;

          for (;;) {
            const step = await reader.read();
            if (step.done) {
              hasKey = false;
              activeSig = '';
              break;
            }
            const inc = step.value;
            if (!inc || inc.length === 0) continue;

            if (rxLen + inc.length > rxBuf.length) {
              let nextCap = rxBuf.length * 2;
              while (nextCap < rxLen + inc.length) nextCap *= 2;
              const grown = new Uint8Array(nextCap);
              if (rxLen > 0) grown.set(rxBuf.subarray(0, rxLen), 0);
              rxBuf = grown;
            }
            rxBuf.set(inc, rxLen);
            rxLen += inc.length;

            let offset = 0;
            while (rxLen - offset >= 5) {
              const fLen =
                (rxBuf[offset] |
                  (rxBuf[offset + 1] << 8) |
                  (rxBuf[offset + 2] << 16) |
                  (rxBuf[offset + 3] << 24)) >>>
                0;
              const isKeyFlag = rxBuf[offset + 4] === 1;
              if (fLen === 0) {
                offset += 5;
                continue;
              }
              if (rxLen - offset < 5 + fLen) break;
              const nalBytes = rxBuf.subarray(offset + 5, offset + 5 + fLen);
              offset += 5 + fLen;

              const nalus = splitAnnexBNalus(nalBytes);
              const slices = [];
              let hasIdrSlice = false;
              for (let k = 0; k < nalus.length; k++) {
                const nalu = nalus[k];
                const nt = nalu[0] & 0x1f;
                if (nt === 7 && nalu.length >= 4) {
                  lastSps = new Uint8Array(nalu);
                } else if (nt === 8 && nalu.length >= 1) {
                  lastPps = new Uint8Array(nalu);
                } else if (nt === 1 || nt === 5) {
                  if (nt === 5) hasIdrSlice = true;
                  slices.push(nalu);
                }
              }

              if (slices.length === 0) continue;
              const isKey = isKeyFlag || hasIdrSlice;

              if (isKey && lastSps && lastPps) {
                if (!(await configureAvcCDecoder(lastSps, lastPps))) {
                  rpc('decoder_cap_fallback');
                  continue;
                }
                hasKey = true;
              } else if (!hasKey || !decoder || decoder.state !== 'configured') {
                requestIdrThrottled();
                continue;
              }

              if (decoder.decodeQueueSize > 8 && !isKey) {
                hasKey = false;
                requestIdrThrottled();
                continue;
              }

              let totalAvcc = 0;
              for (let k = 0; k < slices.length; k++) totalAvcc += 4 + slices[k].length;
              const avccChunk = new Uint8Array(totalAvcc);
              let pos = 0;
              for (let k = 0; k < slices.length; k++) {
                const sl = slices[k];
                const L = sl.length;
                avccChunk[pos] = (L >>> 24) & 0xff;
                avccChunk[pos + 1] = (L >>> 16) & 0xff;
                avccChunk[pos + 2] = (L >>> 8) & 0xff;
                avccChunk[pos + 3] = L & 0xff;
                avccChunk.set(sl, pos + 4);
                pos += 4 + L;
              }

              try {
                decoder.decode(
                  new EncodedVideoChunk({
                    type: isKey ? 'key' : 'delta',
                    timestamp: (ts += 16666),
                    data: avccChunk
                  })
                );
              } catch (_) {
                hasKey = false;
                requestIdrThrottled();
              }
            }
            if (offset > 0) {
              if (offset < rxLen) rxBuf.copyWithin(0, offset, rxLen);
              rxLen -= offset;
            }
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
      if (actionGroup) actionGroup.classList.add('visible');
    }, 500);
  });
  hotspot.addEventListener('mouseleave', () => {
    clearTimeout(dwellTimer);
    hideTimer = setTimeout(() => {
      if (actionGroup && !actionGroup.matches(':hover')) actionGroup.classList.remove('visible');
    }, 600);
  });
  if (actionGroup) {
    actionGroup.addEventListener('mouseleave', () => {
      hideTimer = setTimeout(() => actionGroup.classList.remove('visible'), 400);
    });
  }
  if (peekBtn) {
    peekBtn.addEventListener('click', () => {
      if (actionGroup) actionGroup.classList.remove('visible');
      rpc('toggle_stage_peek', {});
    });
  }
  exitBtn.addEventListener('click', () => {
    if (actionGroup) actionGroup.classList.remove('visible');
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
    if (e.ctrlKey && e.altKey && e.shiftKey && e.code === 'KeyD') {
      e.preventDefault();
      rpc('toggle_stage_peek', {});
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
  setInterval(syncStageI18n, 1200);
  startStageStream();
})();
