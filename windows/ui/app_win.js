(function () {
  'use strict';

  let localesBundle = null;
  let lastAppliedLocale = '';
  let lastToastShown = '';
  let lastPendingPinPeerId = '';
  let remoteStreamAbort = null;
  let fsHoverTimer = null;
  let pendingMove = null;
  let moveRafPending = false;
  let dropDragDepth = 0;

  const ui = {
    activePage: 'stage',
    settingsSubTab: 'general',
    selectedHostId: null,
    selectedMonitorByHost: {},
    remoteFitActual: true,
    autoEnteredFullscreen: false,
    remoteHideLocalCursor: false,
    remoteFileRoot: 'downloads',
    remoteFileSubPath: '',
    pinSubmitting: false,
    updateCheckState: 'idle',
    latestAvailableVersion: null,
    server: null
  };

  function rpc(action, extra) {
    const payload = Object.assign({ action: action }, extra || {});
    return fetch('/ui-api', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    })
      .then((r) => r.json())
      .catch(() => ({ ok: false }));
  }

  function currentLocale() {
    return (ui.server && ui.server.locale) || 'en';
  }

  function t(key, vars) {
    const loc = currentLocale();
    const strings = (localesBundle && (localesBundle.locales || localesBundle.strings)) || {};
    const table = strings[loc] || strings.en || {};
    const fallback = strings.en || {};
    let raw = table[key] !== undefined ? table[key] : fallback[key] !== undefined ? fallback[key] : key;
    if (vars && typeof raw === 'string') {
      Object.keys(vars).forEach((k) => {
        raw = raw.split('{' + k + '}').join(String(vars[k]));
      });
    }
    return raw;
  }

  function escapeHtml(str) {
    return String(str == null ? '' : str)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function applyDomI18n(root) {
    const scope = root || document;
    scope.querySelectorAll('[data-i18n]').forEach((el) => {
      el.textContent = t(el.getAttribute('data-i18n'));
    });
    scope.querySelectorAll('[data-i18n-title]').forEach((el) => {
      el.setAttribute('title', t(el.getAttribute('data-i18n-title')));
    });
    scope.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
      el.setAttribute('placeholder', t(el.getAttribute('data-i18n-placeholder')));
    });
    scope.querySelectorAll('[data-i18n-aria]').forEach((el) => {
      el.setAttribute('aria-label', t(el.getAttribute('data-i18n-aria')));
    });
  }

  function showLocalToast(msg) {
    if (!msg) return;
    const wrap = document.getElementById('toastContainer');
    if (!wrap) return;
    const item = document.createElement('div');
    item.className = 'apple-toast';
    item.textContent = msg;
    wrap.appendChild(item);
    setTimeout(() => {
      item.remove();
    }, 2400);
  }

  function isProUnlocked() {
    return Boolean(ui.server && ui.server.license && ui.server.license.unlocked);
  }

  function openBuyoutSheet() {
    const modal = document.getElementById('proBuyoutModal');
    if (modal) modal.classList.remove('hidden');
  }

  function closeBuyoutSheet() {
    const modal = document.getElementById('proBuyoutModal');
    if (modal) modal.classList.add('hidden');
  }

  function likelyGatewayIp() {
    const ips = (ui.server && ui.server.lanIps) || [];
    if (ips.length > 0) {
      const segs = String(ips[0]).split('.');
      if (segs.length === 4) {
        return segs[0] + '.' + segs[1] + '.' + segs[2] + '.1';
      }
    }
    return '192.168.1.1';
  }

  function openWifiGuideSheet() {
    closeAllRemoteMenus();
    const gwBtn = document.getElementById('openGatewayUrlBtn');
    if (gwBtn) {
      gwBtn.textContent = t('wifiOpenGatewayBtn', { ip: likelyGatewayIp() });
    }
    const modal = document.getElementById('wifiGuideModal');
    if (modal) modal.classList.remove('hidden');
  }

  function closeWifiGuideSheet() {
    const modal = document.getElementById('wifiGuideModal');
    if (modal) modal.classList.add('hidden');
  }

  function switchSettingsSubTab(sub) {
    ui.settingsSubTab = sub || 'general';
    document.querySelectorAll('[data-settings-tab]').forEach((btn) => {
      btn.classList.toggle('active', btn.getAttribute('data-settings-tab') === ui.settingsSubTab);
    });
    document.querySelectorAll('[data-settings-pane]').forEach((pane) => {
      pane.classList.toggle('hidden', pane.getAttribute('data-settings-pane') !== ui.settingsSubTab);
    });
  }

  function switchPageView(page, subTab) {
    ui.activePage = page;
    const isSettings = page === 'settings';
    document.getElementById('stagePageView').classList.toggle('hidden', isSettings);
    document.getElementById('settingsPageView').classList.toggle('hidden', !isSettings);
    document.getElementById('onboardingPageView').classList.add('hidden');

    document.getElementById('backFromSettingsBtn').classList.toggle('hidden', !isSettings);
    document.getElementById('topbarPageTitle').classList.toggle('hidden', !isSettings);
    document.getElementById('openSettingsBtn').classList.toggle('hidden', isSettings);
    document.getElementById('selfIdentityPill').classList.toggle('hidden', isSettings);
    if (isSettings && subTab) {
      switchSettingsSubTab(subTab);
    } else if (isSettings) {
      switchSettingsSubTab(ui.settingsSubTab);
    }
    renderAll();
  }

  // =========================================================================
  // WebCodecs Hardware + Software Fallback avcC H.264 Stream Renderer
  // =========================================================================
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

  function startRemoteVideoStream() {
    stopRemoteVideoStream();
    const canvas = document.getElementById('remoteVideo');
    if (!canvas || typeof VideoDecoder === 'undefined') return;
    const ctx = canvas.getContext('2d', { alpha: false, desynchronized: true });
    if (ctx) {
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = 'high';
    }
    const ac = new AbortController();
    remoteStreamAbort = ac;

    let decoder = null;
    let activeSig = '';
    let lastSps = null;
    let lastPps = null;
    let useSoftware = false;
    let hadHwFrame = false;
    let hasKey = false;
    let tsCounter = 0;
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
      if (decoder && decoder.state === 'configured' && activeSig === sig) {
        return true;
      }
      try {
        if (decoder && decoder.state !== 'closed') {
          decoder.close();
        }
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
            }
            ctx.drawImage(frame, 0, 0, fw, fh);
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

    (async function pump() {
      let rxBuf = new Uint8Array(2 * 1024 * 1024);
      let rxLen = 0;
      while (!ac.signal.aborted) {
        try {
          const resp = await fetch('/ui-stream/remote', { signal: ac.signal, cache: 'no-store' });
          if (!resp.ok || !resp.body) {
            await new Promise((r) => setTimeout(r, 250));
            continue;
          }
          const reader = resp.body.getReader();
          rxLen = 0;

          while (!ac.signal.aborted) {
            const step = await reader.read();
            if (step.done) break;
            const incoming = step.value;
            if (!incoming || incoming.length === 0) continue;

            if (rxLen + incoming.length > rxBuf.length) {
              let nextCap = rxBuf.length * 2;
              while (nextCap < rxLen + incoming.length) nextCap *= 2;
              const grown = new Uint8Array(nextCap);
              if (rxLen > 0) grown.set(rxBuf.subarray(0, rxLen), 0);
              rxBuf = grown;
            }
            rxBuf.set(incoming, rxLen);
            rxLen += incoming.length;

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
              if (rxLen - offset < 5 + fLen) {
                break;
              }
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
                    timestamp: (tsCounter += 16666),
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
          if (ac.signal.aborted) break;
          await new Promise((r) => setTimeout(r, 250));
        }
      }
      try {
        if (decoder && decoder.state !== 'closed') decoder.close();
      } catch (_) {}
    })();
  }

  function stopRemoteVideoStream() {
    if (remoteStreamAbort) {
      remoteStreamAbort.abort();
      remoteStreamAbort = null;
    }
  }

  function computeCanvasNormalizedCoords(ev, canvas, fillScreen) {
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 1 || rect.height <= 1) return { nx: 0.5, ny: 0.5 };
    if (fillScreen) {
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
    const nx = Math.min(1, Math.max(0, (ev.clientX - offX) / drawW));
    const ny = Math.min(1, Math.max(0, (ev.clientY - offY) / drawH));
    return { nx: nx, ny: ny };
  }

  // =========================================================================
  // Stage & Settings Rendering (100% Matched to Original Apple Glass UI)
  // =========================================================================
  function getAvailableDisplayHosts() {
    const s = ui.server;
    if (!s) return [];
    const list = [];
    if (s.config.isDisplayHost) {
      list.push({ id: s.config.deviceId, kind: 'self' });
    }
    (s.peers || []).forEach((p) => {
      if (p.isDisplayHost) {
        list.push({ id: p.deviceId, kind: 'peer', peer: p });
      }
    });
    return list;
  }

  function sortMonitorsExternalFirst(monitors) {
    return (monitors || []).slice().sort((a, b) => (a.internal ? 1 : 0) - (b.internal ? 1 : 0));
  }

  function shortMonitorTitle(mon, idx, total) {
    if (mon.internal) return t('builtInScreen') + ' \u00b7 ' + mon.width + '\u00d7' + mon.height;
    if (total <= 1) return mon.width + ' \u00d7 ' + mon.height;
    return t('monitorItem', { n: idx + 1 }) + ' \u00b7 ' + mon.width + '\u00d7' + mon.height;
  }

  function getSelectedMonitorForHost(hostId, rawMonitors) {
    const ordered = sortMonitorsExternalFirst(rawMonitors);
    if (ordered.length === 0) {
      return { ordered: [], chosen: { id: '1', width: 1920, height: 1080, internal: false } };
    }
    const saved = ui.selectedMonitorByHost[hostId];
    let chosen = ordered.find((m) => String(m.id) === String(saved));
    if (!chosen) {
      chosen = ordered[0];
      ui.selectedMonitorByHost[hostId] = chosen.id;
    }
    return { ordered: ordered, chosen: chosen };
  }

  function formatQueueChain(stack) {
    if (!stack || stack.length < 2) return '';
    const top = stack[stack.length - 1];
    const rest = stack
      .slice(0, -1)
      .map((m) => m.deviceName)
      .reverse()
      .join(' \u2192 ');
    return t('queueChain', { top: top.deviceName, rest: rest });
  }

  function renderMonitorSelectorBar(hostId, orderedMonitors, chosenMonitorId, stacksMap) {
    const bar = document.getElementById('stageMonitorTabs');
    if (!bar) return;
    if (!orderedMonitors || orderedMonitors.length <= 1) {
      bar.classList.add('hidden');
      bar.innerHTML = '';
      return;
    }
    bar.classList.remove('hidden');
    bar.innerHTML = orderedMonitors
      .map((m, idx) => {
        const mStack = (stacksMap && stacksMap[String(m.id)]) || [];
        const top = mStack[mStack.length - 1];
        const isBusy = top && top.role === 'extend';
        const activeCls = String(m.id) === String(chosenMonitorId) ? 'active' : '';
        return (
          '<button class="monitor-seg-pill ' +
          activeCls +
          '" data-select-monitor="' +
          escapeHtml(m.id) +
          '" data-host-id="' +
          escapeHtml(hostId) +
          '">' +
          (isBusy ? '<span class="seg-live-dot"></span>' : '') +
          '<span>' +
          escapeHtml(shortMonitorTitle(m, idx, orderedMonitors.length)) +
          '</span></button>'
        );
      })
      .join('');
  }

  function syncModeAndProSelects() {
    const s = ui.server;
    if (!s) return;
    const proTag = isProUnlocked() ? '' : ' \u00b7 Pro';
    const hasSecondary = (s.monitors || []).length > 1;
    const winModes = hasSecondary
      ? [
          { val: 'mirror', text: t('modeMirror') },
          { val: 'extend', text: t('modeExtend') }
        ]
      : [{ val: 'mirror', text: t('modeMirror') }];

    [document.getElementById('stageModeQuickSelect'), document.getElementById('extendModeSelect')].forEach((sel) => {
      if (!sel || document.activeElement === sel) return;
      const prev = sel.value || 'mirror';
      sel.innerHTML = winModes.map((m) => '<option value="' + m.val + '">' + escapeHtml(m.text) + '</option>').join('');
      if (winModes.some((m) => m.val === prev)) sel.value = prev;
    });

    const fpsSel = document.getElementById('fpsSelect');
    if (fpsSel && document.activeElement !== fpsSel) {
      const fpsOpts = [
        { val: '120', text: t('fps120') + proTag },
        { val: '90', text: t('fps90') + proTag },
        { val: '60', text: t('fps60') },
        { val: '30', text: t('fps30') }
      ];
      fpsSel.innerHTML = fpsOpts.map((o) => '<option value="' + o.val + '">' + escapeHtml(o.text) + '</option>').join('');
      fpsSel.value = String(s.config.fps || 60);
    }

    const brSel = document.getElementById('bitrateSelect');
    if (brSel && document.activeElement !== brSel) {
      const brOpts = [
        { val: '35', text: t('br35') },
        { val: '60', text: t('br60') },
        { val: '100', text: t('br100') + proTag },
        { val: '15', text: t('br15') }
      ];
      brSel.innerHTML = brOpts.map((o) => '<option value="' + o.val + '">' + escapeHtml(o.text) + '</option>').join('');
      brSel.value = String(s.config.bitrateMbps || 35);
    }

    // Hide macOS-only virtual display arrangement & HiDPI rows on Windows
    const posRow = document.getElementById('extendPlacementRow');
    if (posRow) posRow.classList.add('hidden');
    const resRow = document.getElementById('extendResRow');
    if (resRow) resRow.classList.add('hidden');
    const posQuick = document.getElementById('stagePlacementQuickSelect');
    if (posQuick) posQuick.classList.add('hidden');
    const posDot = document.getElementById('stagePlacementDot');
    if (posDot) posDot.classList.add('hidden');
  }

  function renderCenterStage(hostItem) {
    const s = ui.server;
    const monitorScreen = document.getElementById('monitorScreen');
    const searchingRing = document.getElementById('searchingRing');
    const screenEyebrow = document.getElementById('screenEyebrow');
    const screenHeadline = document.getElementById('screenHeadline');
    const screenPinHero = document.getElementById('screenPinHero');
    const screenPinDigits = document.getElementById('screenPinDigits');
    const screenCaption = document.getElementById('screenCaption');
    const queueCapsule = document.getElementById('queueCapsule');
    const queueText = document.getElementById('queueCapsuleText');
    const primaryActions = document.getElementById('primaryActions');
    const quickParams = document.getElementById('stageQuickParams');

    if (!hostItem) {
      document.getElementById('stageMonitorTabs').classList.add('hidden');
      quickParams.classList.add('hidden');
      monitorScreen.className = 'monitor-screen is-searching';
      searchingRing.classList.remove('hidden');
      screenPinHero.classList.add('hidden');
      screenEyebrow.textContent = '';
      screenHeadline.textContent = t('searchingTitle');
      screenCaption.textContent = t('searchingCaption');
      queueCapsule.classList.add('hidden');
      primaryActions.innerHTML =
        '<button class="btn-primary" data-stage-action="refresh">' +
        escapeHtml(t('rescan')) +
        '</button>' +
        '<button class="text-quiet-link" data-stage-action="manual-ip">' +
        escapeHtml(t('connectByIpLink')) +
        '</button>';
      return;
    }

    searchingRing.classList.add('hidden');

    if (hostItem.kind === 'self') {
      quickParams.classList.add('hidden');
      const sel = getSelectedMonitorForHost(s.config.deviceId, s.monitors);
      renderMonitorSelectorBar(s.config.deviceId, sel.ordered, sel.chosen.id, s.localStacks);
      const stack = (s.localStacks && s.localStacks[String(sel.chosen.id)]) || [];
      const topOwner = stack[stack.length - 1] || {};
      const isOccupied = topOwner.role === 'extend';

      monitorScreen.removeAttribute('data-drop-peer-id');
      monitorScreen.className = 'monitor-screen' + (isOccupied ? ' is-extending' : '');
      if (isOccupied) {
        screenPinHero.classList.add('hidden');
        screenEyebrow.textContent = s.stagePeeked ? t('peekedEyebrow') : t('extendingEyebrow');
        screenHeadline.textContent = topOwner.deviceName || '';
        screenCaption.textContent = t('returnAfterExit', { w: sel.chosen.width, h: sel.chosen.height });
        queueCapsule.classList.remove('hidden');
        queueText.textContent = formatQueueChain(stack);
        const peekLabel = s.stagePeeked ? t('resumeExtendBtn') : t('stagePeekDesktop');
        const peekClass = s.stagePeeked ? 'btn-primary' : 'btn-secondary';
        primaryActions.innerHTML =
          '<button class="' +
          peekClass +
          '" data-stage-action="host-peek">' +
          escapeHtml(peekLabel) +
          '</button>' +
          '<button class="btn-destructive" data-stage-action="host-pop" data-monitor-id="' +
          escapeHtml(sel.chosen.id) +
          '">' +
          escapeHtml(t('switchBackPrev')) +
          '</button>';
      } else {
        screenEyebrow.textContent = sel.chosen.internal ? t('selfBuiltinReady') : t('selfScreenReady');
        screenHeadline.textContent = s.config.deviceName;
        if (s.config.requirePinPairing) {
          screenPinDigits.textContent = s.config.pinCode;
          screenPinHero.classList.remove('hidden');
        } else {
          screenPinHero.classList.add('hidden');
        }
        screenCaption.textContent = t('waitingConnect', { w: sel.chosen.width, h: sel.chosen.height });
        queueCapsule.classList.add('hidden');
        primaryActions.innerHTML = '';
      }
      return;
    }

    screenPinHero.classList.add('hidden');
    const host = hostItem.peer;
    monitorScreen.setAttribute('data-drop-peer-id', host.deviceId);
    const sel = getSelectedMonitorForHost(host.deviceId, host.monitors);
    renderMonitorSelectorBar(host.deviceId, sel.ordered, sel.chosen.id, host.monitorStacks);

    const stack =
      (host.monitorStacks && host.monitorStacks[String(sel.chosen.id)]) || [
        { deviceId: host.deviceId, deviceName: host.deviceName, role: 'host' }
      ];
    const topOwner = stack[stack.length - 1] || {};
    const isThisHostMon =
      s.extendHostId === host.deviceId &&
      (sel.ordered.length <= 1 || String(s.extendMonitorId) === String(sel.chosen.id));
    const isConnectingByMe = isThisHostMon && s.extendStatus === 'connecting';
    const isOccupiedByMe =
      isThisHostMon && (s.extendStatus === 'active' || s.extendStatus === 'parked');
    const isOccupiedByAnyone = topOwner.role === 'extend';

    monitorScreen.className =
      'monitor-screen' + (isOccupiedByAnyone || isConnectingByMe ? ' is-extending' : '');

    if (isConnectingByMe) {
      screenEyebrow.textContent = t('connectingEyebrow');
      screenHeadline.textContent = host.deviceName;
      screenCaption.textContent = t('connectingCaption');
    } else if (isOccupiedByMe) {
      screenEyebrow.textContent =
        s.extendStatus === 'parked'
          ? t('parkedEyebrow')
          : s.extendHostPeeked
          ? t('peekedEyebrow')
          : t('activeMirror');
      screenHeadline.textContent =
        s.extendStatus === 'parked' ? t('showingDevice', { name: topOwner.deviceName }) : host.deviceName;
      screenCaption.textContent = t('liveConnectedCaption', {
        w: sel.chosen.width,
        h: sel.chosen.height,
        fps: s.extendLiveFps > 0 ? s.extendLiveFps : s.config.fps || 60
      });
    } else if (isOccupiedByAnyone) {
      screenEyebrow.textContent = t('hostMonitorTitle', { name: host.deviceName });
      screenHeadline.textContent = t('showingDevice', { name: topOwner.deviceName });
      screenCaption.textContent = t('switchOnConnect', { w: sel.chosen.width, h: sel.chosen.height });
    } else {
      screenEyebrow.textContent = t('availableDisplay');
      screenHeadline.textContent = host.deviceName;
      screenCaption.textContent = t('showingDesktop', { w: sel.chosen.width, h: sel.chosen.height });
    }

    const chainText = formatQueueChain(stack);
    if (chainText) {
      queueCapsule.classList.remove('hidden');
      queueText.textContent = chainText;
    } else {
      queueCapsule.classList.add('hidden');
    }

    const joinBtn = isConnectingByMe
      ? '<button class="btn-secondary" data-stage-action="leave-extend">' + escapeHtml(t('connectingBtn')) + '</button>'
      : isOccupiedByMe
        ? '<button class="btn-destructive" data-stage-action="leave-extend">' + escapeHtml(t('leaveMirror')) + '</button>'
        : '<button class="btn-primary" data-stage-action="join-extend" data-peer-id="' +
          escapeHtml(host.deviceId) +
          '" data-monitor-id="' +
          escapeHtml(sel.chosen.id) +
          '">' +
          escapeHtml(t('joinMirror')) +
          '</button>';

    const peekOutBtn =
      isOccupiedByMe && s.extendStatus === 'active'
        ? '<button class="' +
          (s.extendHostPeeked ? 'btn-primary' : 'btn-secondary') +
          '" data-stage-action="outbound-peek">' +
          escapeHtml(s.extendHostPeeked ? t('resumeExtendBtn') : t('peekHostDesktopBtn')) +
          '</button>'
        : '';

    const sendFileBtn =
      '<button class="btn-secondary" data-stage-action="send-files" data-peer-id="' +
      escapeHtml(host.deviceId) +
      '">' +
      escapeHtml(t('sendFilesShortBtn')) +
      '</button>';

    primaryActions.innerHTML =
      joinBtn +
      peekOutBtn +
      sendFileBtn +
      '<button class="btn-secondary" data-stage-action="remote-control" data-peer-id="' +
      escapeHtml(host.deviceId) +
      '" data-monitor-id="' +
      escapeHtml(sel.chosen.id) +
      '">' +
      escapeHtml(t('remoteControl')) +
      '</button>';

    quickParams.classList.remove('hidden');
    const trustStr = host.trusted || !host.requirePin ? t('pairedReady') : t('pinNeeded');
    document.getElementById('stageTelemetryDot').classList.remove('hidden');
    if (isConnectingByMe) {
      document.getElementById('stageNetStatusBar').innerHTML =
        '<span class="net-dot excellent"></span><span>' + escapeHtml(t('connectingCaption')) + '</span>';
    } else if (isOccupiedByMe) {
      const efps = s.extendLiveFps > 0 ? s.extendLiveFps : s.config.fps || 60;
      const embps = s.extendLiveMbps !== undefined ? Number(s.extendLiveMbps).toFixed(1) : '0.0';
      const baseSummary = t('extendTelemetrySummary', { fps: efps, mbps: embps, rtt: 'LAN' });
      const fullSummary = s.clamshellAwakeActive
        ? baseSummary + ' \u00b7 ' + t('clamshellActiveInline')
        : baseSummary;
      document.getElementById('stageNetStatusBar').innerHTML =
        '<span class="net-dot excellent"></span><span>' +
        escapeHtml(fullSummary) +
        '</span>';
    } else {
      document.getElementById('stageNetStatusBar').innerHTML =
        '<span class="net-dot excellent"></span><span>' +
        escapeHtml(t('directReady')) +
        ' \u00b7 ' +
        escapeHtml(trustStr) +
        '</span>';
    }
  }

  function renderPeripheralFooter() {
    const s = ui.server;
    const footer = document.getElementById('peripheralFooter');
    const list = document.getElementById('peripheralList');
    const others = (s.peers || []).filter((p) => !p.isDisplayHost);
    if (others.length === 0) {
      footer.classList.add('hidden');
      return;
    }
    footer.classList.remove('hidden');
    list.innerHTML = others
      .map(
        (peer) =>
          '<button class="peer-chip" data-stage-action="remote-control" data-peer-id="' +
          escapeHtml(peer.deviceId) +
          '"><span class="status-dot"></span><span>' +
          escapeHtml(peer.deviceName) +
          '</span><span style="color: var(--text-tertiary);">\u00b7 ' +
          escapeHtml(t('remoteControl')) +
          '</span></button>'
      )
      .join('');
  }

  function renderSettingsValues() {
    const s = ui.server;
    if (!s) return;
    const devInput = document.getElementById('deviceNameInput');
    if (document.activeElement !== devInput) {
      devInput.value = s.config.deviceName || '';
    }
    const langSel = document.getElementById('languageSelect');
    if (document.activeElement !== langSel) {
      langSel.value = s.config.language || 'system';
    }
    document.getElementById('isDisplayHostToggle').checked = Boolean(s.config.isDisplayHost);
    const lalToggle = document.getElementById('launchAtLoginToggle');
    if (lalToggle) lalToggle.checked = Boolean(s.config.launchAtLogin);
    const scToggle = document.getElementById('syncClipboardToggle');
    if (scToggle) scToggle.checked = Boolean(s.config.syncClipboard !== false);
    document.getElementById('localIpSummary').textContent =
      s.lanIps && s.lanIps.length > 0 ? s.lanIps.join(', ') : t('noLan');

    document.getElementById('adaptiveFillToggle').checked = Boolean(s.config.adaptiveAspectFill !== false);
    document.getElementById('swapCtrlCmdToggle').checked = Boolean(s.config.swapCmdCtrl);
    const clamToggle = document.getElementById('clamshellNoSleepToggle');
    if (clamToggle) {
      clamToggle.checked = Boolean(s.config.preventClamshellSleep);
    }
    document.getElementById('muteTargetSpeakersToggle').checked = Boolean(s.config.muteTargetSpeakers);
    const volSlider = document.getElementById('displayVolumeSlider');
    const volLabel = document.getElementById('displayVolumeValue');
    if (volSlider && volLabel) {
      const volPct = s.config.displayVolume !== undefined ? Number(s.config.displayVolume) : 100;
      if (document.activeElement !== volSlider) {
        volSlider.value = String(volPct);
      }
      volLabel.textContent = (document.activeElement === volSlider ? volSlider.value : String(volPct)) + '%';
    }
    document.getElementById('settingsPinValue').textContent = s.config.pinCode || '0000';
    document.getElementById('requirePinToggle').checked = Boolean(s.config.requirePinPairing);
    document.getElementById('aboutVersionValue').textContent = s.version || '2.3.1';
    renderUpdateRow();

    const lic = s.license || { status: 'pro', daysLeft: 14, unlocked: true };
    const licEl = document.getElementById('aboutLicenseValue');
    if (lic.status === 'pro') {
      licEl.textContent = t('statusPro');
    } else if (lic.status === 'trial') {
      licEl.textContent = t('statusTrial', { days: lic.daysLeft || 14 });
    } else {
      licEl.textContent = t('statusExpired');
    }
    document.getElementById('openBuyoutBtn').classList.toggle('hidden', lic.status === 'pro');
    document.getElementById('reopenOnboardingRow').classList.add('hidden');

    const dbgSec = document.getElementById('debugLicenseSection');
    const showDbg = Boolean(s.isDebug);
    dbgSec.classList.toggle('hidden', !showDbg);
    if (showDbg) {
      document.querySelectorAll('[data-debug-tier]').forEach((btn) => {
        btn.classList.toggle('active', btn.getAttribute('data-debug-tier') === lic.status);
      });
    }
  }

  function compareSemVer(a, b) {
    const pa = String(a || '0').replace(/^[vV]\s*/, '').split('.').map((n) => parseInt(n, 10) || 0);
    const pb = String(b || '0').replace(/^[vV]\s*/, '').split('.').map((n) => parseInt(n, 10) || 0);
    const len = Math.max(pa.length, pb.length);
    for (let i = 0; i < len; i++) {
      const va = i < pa.length ? pa[i] : 0;
      const vb = i < pb.length ? pb[i] : 0;
      if (va !== vb) return va > vb ? 1 : -1;
    }
    return 0;
  }

  function renderUpdateRow() {
    const statusEl = document.getElementById('updateStatusText');
    const btnEl = document.getElementById('checkUpdatesBtn');
    if (!statusEl || !btnEl) return;

    const s = ui.server;
    const selfSt = (s && s.selfUpdateState) || 'idle';
    const selfPct = (s && s.selfUpdatePct) || 0;

    if (selfSt === 'downloading') {
      statusEl.textContent = t('updateDownloadingStatus', { pct: selfPct });
      statusEl.classList.remove('hidden');
      btnEl.classList.add('hidden');
    } else if (selfSt === 'installing') {
      statusEl.textContent = t('updateInstallingStatus');
      statusEl.classList.remove('hidden');
      btnEl.classList.add('hidden');
    } else if (ui.updateCheckState === 'checking') {
      statusEl.textContent = t('checkingUpdates');
      statusEl.classList.remove('hidden');
      btnEl.classList.add('hidden');
    } else if (ui.updateCheckState === 'available' && ui.latestAvailableVersion) {
      statusEl.classList.add('hidden');
      btnEl.textContent = t('updateInstallNowBtn', { ver: ui.latestAvailableVersion });
      btnEl.classList.remove('hidden');
    } else {
      if (ui.updateCheckState === 'upToDate') {
        statusEl.textContent = t('upToDateStatus');
        statusEl.classList.remove('hidden');
      } else {
        statusEl.classList.add('hidden');
      }
      btnEl.textContent = t('checkUpdatesBtn');
      btnEl.classList.remove('hidden');
    }
  }

  async function checkForUpdates(manual) {
    const selfSt = (ui.server && ui.server.selfUpdateState) || 'idle';
    if (ui.updateCheckState === 'checking' || selfSt === 'downloading' || selfSt === 'installing') return;
    if (ui.updateCheckState === 'available' && ui.latestAvailableVersion && manual) {
      rpc('start_self_update').then(pollState);
      return;
    }
    if (manual) {
      ui.updateCheckState = 'checking';
      renderUpdateRow();
    }
    const localVer = (ui.server && ui.server.version) || '2.0.0';
    const apiUrl =
      (localesBundle && localesBundle.appLinks && localesBundle.appLinks.versionApi) ||
      'https://oneglass.name666.top/downloads/version.json';
    try {
      const resp = await fetch(apiUrl, { cache: 'no-store' });
      if (!resp.ok) throw new Error('HTTP ' + resp.status);
      const data = await resp.json();
      const remoteVer = data && data.version ? String(data.version) : '';
      if (!remoteVer) throw new Error('Invalid payload');

      if (compareSemVer(remoteVer, localVer) > 0) {
        ui.latestAvailableVersion = remoteVer;
        ui.updateCheckState = 'available';
        renderUpdateRow();
        if (manual) {
          rpc('show_toast', { text: t('updateFoundToast', { ver: remoteVer }) }).then(pollState);
        }
      } else {
        ui.latestAvailableVersion = null;
        ui.updateCheckState = 'upToDate';
        renderUpdateRow();
        if (manual) {
          rpc('show_toast', { text: t('upToDateToast', { ver: localVer }) }).then(pollState);
        }
      }
    } catch (_) {
      if (manual) {
        ui.updateCheckState = 'idle';
        renderUpdateRow();
        rpc('show_toast', { text: t('updateCheckFailed') }).then(pollState);
      }
    }
  }

  function renderRemoteOverlay() {
    const s = ui.server;
    const overlay = document.getElementById('remoteViewerOverlay');
    const canvas = document.getElementById('remoteVideo');
    const rem = s && s.remoteTarget;

    if (!rem) {
      document.body.classList.remove('in-remote');
      if (!overlay.classList.contains('hidden')) {
        overlay.classList.add('hidden');
        document.getElementById('remoteTitlebar').classList.remove('fs-visible');
        stopRemoteVideoStream();
        closeAllRemoteMenus();
        if (ui.autoEnteredFullscreen && s && s.isFullscreen) {
          ui.autoEnteredFullscreen = false;
          rpc('win_fullscreen');
        }
      }
      return;
    }

    const wasHidden = overlay.classList.contains('hidden');
    document.body.classList.add('in-remote');
    overlay.classList.remove('hidden');
    ui.remoteFitActual = Boolean(s.config.adaptiveAspectFill !== false);
    if (wasHidden) {
      document.getElementById('remoteTitlebar').classList.remove('fs-visible');
      if (!s.isFullscreen) {
        ui.autoEnteredFullscreen = true;
        rpc('win_fullscreen');
      } else {
        ui.autoEnteredFullscreen = false;
      }
      startRemoteVideoStream();
      setTimeout(() => canvas.focus(), 40);
    }

    document.getElementById('remoteTargetTitle').textContent = rem.deviceName;

    const seg = document.getElementById('remoteMonitorSeg');
    const mons = rem.monitors || [];
    if (mons.length > 1) {
      seg.classList.remove('hidden');
      seg.innerHTML = mons
        .map((m, idx) => {
          const active = String(m.id) === String(s.remoteMonitorId) ? 'active' : '';
          return (
            '<button class="remote-seg-item ' +
            active +
            '" data-remote-mon="' +
            escapeHtml(m.id) +
            '">' +
            escapeHtml(t('screenTab', { n: idx + 1 })) +
            '</button>'
          );
        })
        .join('');
    } else {
      seg.classList.add('hidden');
      seg.innerHTML = '';
    }

    const fpsText = s.liveFps > 0 ? s.liveFps : s.config.fps || 60;
    const mbpsText = s.liveMbps > 0 ? s.liveMbps : '--';
    document.getElementById('remoteNetSummary').textContent = fpsText + ' FPS';
    document.getElementById('tuningGradeText').textContent = t('netExcellent');
    document.getElementById('tmRtt').textContent = '<1 ms';
    document.getElementById('tmFps').textContent = String(fpsText);
    document.getElementById('tmMbps').textContent = mbpsText + ' Mbps';
    document.getElementById('tmResLoss').textContent =
      canvas.width > 0 ? canvas.width + '\u00d7' + canvas.height : '1080p';

    const muted = Boolean(s.remoteAudioMuted);
    const audBtn = document.getElementById('remoteAudioToggleBtn');
    audBtn.classList.toggle('is-muted', muted);
    audBtn.querySelector('.icon-vol-on').classList.toggle('hidden', muted);
    audBtn.querySelector('.icon-vol-off').classList.toggle('hidden', !muted);
    audBtn.setAttribute('title', muted ? t('audioOffTip') : t('audioOnTip'));

    const fitBtn = document.getElementById('remoteFitToggleBtn');
    fitBtn.classList.toggle('is-active', ui.remoteFitActual);
    fitBtn.setAttribute('title', ui.remoteFitActual ? t('fillModeOnTip') : t('fillModeOffTip'));
    canvas.classList.toggle('fit-actual', ui.remoteFitActual);
    canvas.classList.toggle('cursor-hidden', ui.remoteHideLocalCursor);
    if (!ui.remoteHideLocalCursor) {
      canvas.style.cursor = s.remoteCursorShape || 'default';
    }

    document.getElementById('remoteCursorModeBtn').textContent = ui.remoteHideLocalCursor
      ? t('zeroLagCursorOff')
      : t('zeroLagCursorOn');
    document.getElementById('remoteCmdSwapBtn').textContent = s.config.swapCmdCtrl
      ? t('cmdSwapOn')
      : t('cmdSwapOff');

    document.querySelectorAll('[data-remote-fps]').forEach((b) => {
      b.classList.toggle('active', Number(b.getAttribute('data-remote-fps')) === Number(s.config.fps));
    });
    document.querySelectorAll('[data-remote-bitrate]').forEach((b) => {
      b.classList.toggle('active', Number(b.getAttribute('data-remote-bitrate')) === Number(s.config.bitrateMbps));
    });

    const isFs = Boolean(s.isFullscreen);
    document.body.classList.toggle('is-fullscreen', isFs);
    const fsBtn = document.getElementById('remoteFullscreenBtn');
    fsBtn.querySelector('.icon-fs-enter').classList.toggle('hidden', isFs);
    fsBtn.querySelector('.icon-fs-exit').classList.toggle('hidden', !isFs);
  }

  function renderTransferHud() {
    const s = ui.server;
    const hud = document.getElementById('fileTransferHud');
    const h = s && s.transferHud;
    if (!h) {
      hud.classList.add('hidden');
      return;
    }
    hud.classList.remove('hidden');
    const titleEl = document.getElementById('fthTitle');
    const metaEl = document.getElementById('fthMeta');
    const fillEl = document.getElementById('fthBarFill');
    const actEl = document.getElementById('fthActions');
    const revBtn = document.getElementById('fthRevealBtn');

    if (h.status === 'done') {
      titleEl.textContent =
        h.direction === 'receive'
          ? t('receivedDone', { name: h.fileName })
          : h.direction === 'pull'
          ? t('pulledDone', { name: h.fileName })
          : t('sentDone', { name: h.fileName });
      metaEl.textContent = h.speedMBps > 0 ? h.speedMBps + ' MB/s' : '100%';
      fillEl.style.width = '100%';
      actEl.classList.remove('hidden');
      revBtn.classList.toggle('hidden', !h.savedPath);
    } else if (h.status === 'error') {
      titleEl.textContent = t('transferFailed', { name: h.fileName });
      metaEl.textContent = '';
      fillEl.style.width = '0%';
      actEl.classList.remove('hidden');
      revBtn.classList.add('hidden');
    } else {
      titleEl.textContent =
        h.direction === 'receive'
          ? t('receivingFile', { name: h.fileName })
          : h.direction === 'pull'
          ? t('pullingFile', { name: h.fileName })
          : t('sendingFile', { name: h.fileName });
      metaEl.textContent = h.percent + '% \u00b7 ' + (h.speedMBps || 0) + ' MB/s';
      fillEl.style.width = Math.min(100, Math.max(2, h.percent || 0)) + '%';
      actEl.classList.add('hidden');
    }
  }

  function renderPinModal() {
    const s = ui.server;
    const modal = document.getElementById('pinModal');
    const pending = s && s.pendingPinPeer;
    if (!pending) {
      lastPendingPinPeerId = '';
      modal.classList.add('hidden');
      return;
    }
    modal.classList.remove('hidden');
    document.getElementById('pinModalTitle').textContent = t('pinModalTitle', { name: pending.deviceName });
    document.getElementById('pinErrorMsg').textContent = s.pinErrorCode ? t(s.pinErrorCode) : '';

    if (lastPendingPinPeerId !== pending.deviceId) {
      lastPendingPinPeerId = pending.deviceId;
      const boxes = document.querySelectorAll('#pinInputGroup .pin-box');
      boxes.forEach((b) => {
        b.value = '';
        b.disabled = false;
      });
      setTimeout(() => {
        if (boxes[0]) boxes[0].focus();
      }, 40);
    }
  }

  function renderWinMaxIcon() {
    const s = ui.server;
    const btn = document.getElementById('winMaxBtn');
    if (!btn || !s) return;
    if (s.isMaximized) {
      btn.innerHTML =
        '<svg width="10" height="10" viewBox="0 0 10 10" fill="none">' +
        '<path d="M2.5 2.5V0.5h7v7h-2" stroke="currentColor" stroke-width="1"/>' +
        '<rect x="0.5" y="2.5" width="7" height="7" stroke="currentColor" stroke-width="1"/>' +
        '</svg>';
    } else {
      btn.innerHTML =
        '<svg width="10" height="10" viewBox="0 0 10 10" fill="none">' +
        '<rect x="0.5" y="0.5" width="9" height="9" stroke="currentColor" stroke-width="1"/>' +
        '</svg>';
    }
  }

  function renderAll() {
    const s = ui.server;
    if (!s) return;

    if (lastAppliedLocale !== s.locale) {
      lastAppliedLocale = s.locale;
      applyDomI18n(document);
    }
    syncModeAndProSelects();
    renderWinMaxIcon();

    document.getElementById('selfNameLabel').textContent = s.config.deviceName;
    document.getElementById('selfPinBadge').textContent = s.config.pinCode;

    const hosts = getAvailableDisplayHosts();
    const hostTabs = document.getElementById('hostTabs');
    const isSettings = ui.activePage === 'settings';
    if (hosts.length > 1 && !isSettings) {
      if (!hosts.some((h) => h.id === ui.selectedHostId)) {
        ui.selectedHostId = hosts[0].id;
      }
      hostTabs.classList.remove('hidden');
      hostTabs.innerHTML = hosts
        .map((h) => {
          const label =
            h.kind === 'self' ? s.config.deviceName + ' (' + t('selfSuffix') + ')' : h.peer.deviceName;
          const cls = h.id === ui.selectedHostId ? 'host-tab active' : 'host-tab';
          return (
            '<button class="' +
            cls +
            '" data-select-host="' +
            escapeHtml(h.id) +
            '">' +
            escapeHtml(label) +
            '</button>'
          );
        })
        .join('');
    } else {
      hostTabs.classList.add('hidden');
      if (hosts.length === 1) ui.selectedHostId = hosts[0].id;
      else if (hosts.length === 0) ui.selectedHostId = null;
    }

    const currentHost = hosts.find((h) => h.id === ui.selectedHostId) || hosts[0] || null;
    renderCenterStage(currentHost);

    const heroPinShown = !document.getElementById('screenPinHero').classList.contains('hidden');
    const showHeaderPin = Boolean(s.config.requirePinPairing) && !isSettings && !heroPinShown;
    document.getElementById('pinHeaderBadge').classList.toggle('hidden', !showHeaderPin);

    renderPeripheralFooter();
    renderSettingsValues();
    renderRemoteOverlay();
    renderTransferHud();
    renderPinModal();

    if (s.toast && s.toast !== lastToastShown) {
      lastToastShown = s.toast;
      showLocalToast(s.toast);
    } else if (!s.toast) {
      lastToastShown = '';
    }
  }

  // =========================================================================
  // Remote File Popover & Drag-and-Drop
  // =========================================================================
  function closeAllRemoteMenus() {
    ['remoteFileMenu', 'remoteKeysMenu', 'remoteSettingsMenu'].forEach((id) => {
      document.getElementById(id).classList.add('hidden');
    });
    document.getElementById('remoteMenuBackdrop').classList.add('hidden');
  }

  function toggleRemoteMenu(menuId) {
    const target = document.getElementById(menuId);
    const willOpen = target.classList.contains('hidden');
    closeAllRemoteMenus();
    if (willOpen) {
      target.classList.remove('hidden');
      document.getElementById('remoteMenuBackdrop').classList.remove('hidden');
      if (menuId === 'remoteFileMenu') {
        loadRemoteDirectory(ui.remoteFileRoot, ui.remoteFileSubPath);
      }
    }
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (n < 1024) return n + ' B';
    if (n < 1048576) return (n / 1024).toFixed(1) + ' KB';
    if (n < 1073741824) return (n / 1048576).toFixed(1) + ' MB';
    return (n / 1073741824).toFixed(2) + ' GB';
  }

  async function loadRemoteDirectory(root, sub) {
    ui.remoteFileRoot = root || 'downloads';
    ui.remoteFileSubPath = sub || '';
    document.querySelectorAll('#remoteFileRootRow [data-file-root]').forEach((b) => {
      b.classList.toggle('active', b.getAttribute('data-file-root') === ui.remoteFileRoot);
    });
    const upBtn = document.getElementById('remoteFileUpBtn');
    const pathBar = document.getElementById('remoteFilePathBar');
    upBtn.classList.toggle('hidden', !ui.remoteFileSubPath);
    pathBar.classList.toggle('hidden', !ui.remoteFileSubPath);
    pathBar.textContent = ui.remoteFileSubPath ? '/' + ui.remoteFileSubPath : '';

    const listEl = document.getElementById('remoteFileList');
    listEl.innerHTML = '<div class="file-empty-tip">' + escapeHtml(t('loadingDir')) + '</div>';

    const resp = await rpc('list_remote_dir', { root: ui.remoteFileRoot, sub: ui.remoteFileSubPath });
    const entries = (resp && resp.entries) || [];
    if (entries.length === 0) {
      listEl.innerHTML = '<div class="file-empty-tip">' + escapeHtml(t('emptyDir')) + '</div>';
      return;
    }

    listEl.innerHTML = entries
      .map((e) => {
        const nextRel = ui.remoteFileSubPath ? ui.remoteFileSubPath + '/' + e.name : e.name;
        if (e.isDir) {
          return (
            '<div class="file-row is-dir" data-enter-dir="' +
            escapeHtml(nextRel) +
            '"><div class="file-row-main"><span class="file-row-icon">\ud83d\udcc1</span>' +
            '<div class="file-row-info"><span class="file-row-name">' +
            escapeHtml(e.name) +
            '</span></div></div></div>'
          );
        }
        return (
          '<div class="file-row"><div class="file-row-main"><span class="file-row-icon">\ud83d\udcc4</span>' +
          '<div class="file-row-info"><span class="file-row-name">' +
          escapeHtml(e.name) +
          '</span><span class="file-row-size">' +
          escapeHtml(formatBytes(e.size)) +
          '</span></div></div>' +
          '<button class="file-pull-btn" data-pull-rel="' +
          escapeHtml(nextRel) +
          '">' +
          escapeHtml(t('pullBtn')) +
          '</button></div>'
        );
      })
      .join('');
  }

  async function uploadDroppedFiles(fileList, peerIdOpt) {
    if (!isProUnlocked()) {
      openBuyoutSheet();
      return;
    }
    const peerParam = peerIdOpt ? '&peerId=' + encodeURIComponent(peerIdOpt) : '';
    for (let i = 0; i < fileList.length; i++) {
      const f = fileList[i];
      if (!f) continue;
      const q =
        '/ui-upload-drop?name=' +
        encodeURIComponent(f.name) +
        '&size=' +
        encodeURIComponent(String(f.size || 0)) +
        peerParam;
      try {
        await fetch(q, {
          method: 'POST',
          headers: { 'Content-Type': 'application/octet-stream' },
          body: f
        });
      } catch (_) {}
    }
  }

  // =========================================================================
  // Event Wiring
  // =========================================================================
  function bindEvents() {
    document.getElementById('winMinBtn').addEventListener('click', () => rpc('win_minimize'));
    document.getElementById('winMaxBtn').addEventListener('click', () => rpc('win_maximize'));
    document.getElementById('winCloseBtn').addEventListener('click', () => rpc('win_close'));

    function bindDragHeader(headerEl) {
      if (!headerEl) return;
      const interactiveSel =
        'button, input, select, a, .host-tabs, .pin-header-badge, .self-pill, .remote-screen-seg, .remote-titlebar-actions, .toolbar-menu';
      headerEl.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        if (e.target.closest(interactiveSel)) return;
        rpc('win_drag');
      });
      headerEl.addEventListener('dblclick', (e) => {
        if (e.target.closest(interactiveSel)) return;
        rpc('win_maximize');
      });
    }

    bindDragHeader(document.querySelector('.topbar'));
    bindDragHeader(document.getElementById('remoteTitlebar'));

    document.getElementById('openSettingsBtn').addEventListener('click', () => switchPageView('settings'));
    document.getElementById('backFromSettingsBtn').addEventListener('click', () => switchPageView('stage'));
    document.getElementById('topbarPageTitle').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-settings-tab]');
      if (btn) {
        switchSettingsSubTab(btn.getAttribute('data-settings-tab'));
      }
    });

    document.getElementById('pinHeaderBadge').addEventListener('click', () => {
      if (ui.server && ui.server.config) {
        const pin = ui.server.config.pinCode;
        rpc('copy_text', { text: pin, toast: t('copiedPinToast', { pin: pin }) });
      }
    });
    document.getElementById('selfIdentityPill').addEventListener('click', () => {
      switchPageView('settings');
      setTimeout(() => document.getElementById('deviceNameInput').focus(), 40);
    });

    document.getElementById('hostTabs').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-select-host]');
      if (btn) {
        ui.selectedHostId = btn.getAttribute('data-select-host');
        renderAll();
      }
    });

    document.getElementById('stageMonitorTabs').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-select-monitor]');
      if (btn) {
        const hid = btn.getAttribute('data-host-id');
        ui.selectedMonitorByHost[hid] = btn.getAttribute('data-select-monitor');
        renderAll();
      }
    });

    document.addEventListener('click', (e) => {
      const actBtn = e.target.closest('[data-stage-action]');
      if (actBtn) {
        const act = actBtn.getAttribute('data-stage-action');
        const pid = actBtn.getAttribute('data-peer-id');
        const mid = actBtn.getAttribute('data-monitor-id') || '1';
        if (act === 'refresh') {
          rpc('rescan');
        } else if (act === 'manual-ip') {
          switchPageView('settings', 'security');
          setTimeout(() => document.getElementById('manualIpInput').focus(), 50);
        } else if (act === 'host-pop') {
          rpc('pop_host_top', { monitorId: mid }).then(pollState);
        } else if (act === 'host-peek') {
          rpc('toggle_stage_peek').then(pollState);
        } else if (act === 'outbound-peek') {
          rpc('toggle_outbound_peek').then(pollState);
        } else if (act === 'send-files') {
          rpc('pick_and_send_files', { peerId: pid }).then(pollState);
        } else if (act === 'join-extend') {
          rpc('start_extend', { peerId: pid, monitorId: mid }).then(pollState);
        } else if (act === 'leave-extend') {
          rpc('stop_extend').then(pollState);
        } else if (act === 'remote-control') {
          rpc('start_remote', { peerId: pid, monitorId: mid }).then(pollState);
        }
        return;
      }

      const linkBtn = e.target.closest('[data-open-link]');
      if (linkBtn) {
        rpc('open_link', { key: linkBtn.getAttribute('data-open-link') });
        return;
      }

      const dbgBtn = e.target.closest('[data-debug-tier]');
      if (dbgBtn) {
        rpc('update_config', { debugOverride: dbgBtn.getAttribute('data-debug-tier') }).then(pollState);
      }
    });

    // Settings Controls
    const devInput = document.getElementById('deviceNameInput');
    devInput.addEventListener('change', () => {
      rpc('update_config', { deviceName: devInput.value }).then(pollState);
    });
    document.getElementById('languageSelect').addEventListener('change', (e) => {
      rpc('update_config', { language: e.target.value }).then(pollState);
    });
    document.getElementById('isDisplayHostToggle').addEventListener('change', (e) => {
      rpc('update_config', { isDisplayHost: e.target.checked }).then(pollState);
    });
    const lalEl = document.getElementById('launchAtLoginToggle');
    if (lalEl) {
      lalEl.addEventListener('change', (e) => {
        rpc('update_config', { launchAtLogin: e.target.checked }).then(pollState);
      });
    }
    const scEl = document.getElementById('syncClipboardToggle');
    if (scEl) {
      scEl.addEventListener('change', (e) => {
        rpc('update_config', { syncClipboard: e.target.checked }).then(pollState);
      });
    }
    document.getElementById('fpsSelect').addEventListener('change', (e) => {
      const val = Number(e.target.value);
      if (val > 60 && !isProUnlocked()) {
        e.target.value = '60';
        openBuyoutSheet();
        return;
      }
      rpc('update_config', { fps: val }).then(pollState);
    });
    document.getElementById('bitrateSelect').addEventListener('change', (e) => {
      const val = Number(e.target.value);
      if (val > 60 && !isProUnlocked()) {
        e.target.value = '35';
        openBuyoutSheet();
        return;
      }
      rpc('update_config', { bitrateMbps: val }).then(pollState);
    });
    document.getElementById('adaptiveFillToggle').addEventListener('change', (e) => {
      ui.remoteFitActual = e.target.checked;
      rpc('update_config', { adaptiveAspectFill: e.target.checked }).then(pollState);
    });
    document.getElementById('swapCtrlCmdToggle').addEventListener('change', (e) => {
      rpc('update_config', { swapCmdCtrl: e.target.checked }).then(pollState);
    });
    const clamEl = document.getElementById('clamshellNoSleepToggle');
    if (clamEl) {
      clamEl.addEventListener('change', (e) => {
        rpc('update_config', { preventClamshellSleep: e.target.checked }).then(pollState);
      });
    }
    document.getElementById('muteTargetSpeakersToggle').addEventListener('change', (e) => {
      rpc('update_config', { muteTargetSpeakers: e.target.checked }).then(pollState);
    });
    const volEl = document.getElementById('displayVolumeSlider');
    if (volEl) {
      volEl.addEventListener('input', (e) => {
        const lbl = document.getElementById('displayVolumeValue');
        if (lbl) lbl.textContent = e.target.value + '%';
      });
      volEl.addEventListener('change', (e) => {
        rpc('update_config', { displayVolume: Number(e.target.value) }).then(pollState);
      });
    }
    document.getElementById('regenPinBtn').addEventListener('click', () => {
      rpc('regen_pin').then(pollState);
    });
    document.getElementById('requirePinToggle').addEventListener('change', (e) => {
      rpc('update_config', { requirePinPairing: e.target.checked }).then(pollState);
    });
    const chkUpdBtn = document.getElementById('checkUpdatesBtn');
    if (chkUpdBtn) {
      chkUpdBtn.addEventListener('click', () => {
        checkForUpdates(true);
      });
    }

    function submitManualIp() {
      const inp = document.getElementById('manualIpInput');
      const v = inp.value.trim();
      if (!v) return;
      inp.value = '';
      rpc('add_manual_ip', { ip: v });
    }
    document.getElementById('addManualIpBtn').addEventListener('click', submitManualIp);
    document.getElementById('manualIpInput').addEventListener('keydown', (e) => {
      if (e.key === 'Enter') submitManualIp();
    });

    // Buyout Modal
    document.getElementById('openBuyoutBtn').addEventListener('click', openBuyoutSheet);
    document.getElementById('closeBuyoutBtn').addEventListener('click', closeBuyoutSheet);

    // Wi-Fi 80MHz Bandwidth & Router Login Guide Modal
    document.getElementById('openWifiGuideBtn').addEventListener('click', openWifiGuideSheet);
    document.getElementById('remoteWifiGuideBtn').addEventListener('click', openWifiGuideSheet);
    document.getElementById('closeWifiGuideBtn').addEventListener('click', closeWifiGuideSheet);
    document.getElementById('openGatewayUrlBtn').addEventListener('click', () => {
      rpc('open_gateway');
    });
    document.getElementById('confirmBuyoutBtn').addEventListener('click', () => {
      rpc('update_config', { buyoutPro: true }).then(() => {
        closeBuyoutSheet();
        pollState();
      });
    });
    document.getElementById('restorePurchaseBtn').addEventListener('click', () => {
      rpc('update_config', { restorePurchase: true }).then(() => {
        closeBuyoutSheet();
        pollState();
      });
    });

    // PIN Sheet
    const pinBoxes = Array.from(document.querySelectorAll('#pinInputGroup .pin-box'));
    pinBoxes.forEach((box, idx) => {
      box.addEventListener('input', () => {
        box.value = box.value.replace(/\D/g, '').slice(-1);
        if (box.value && idx + 1 < pinBoxes.length) {
          pinBoxes[idx + 1].focus();
        }
        const code = pinBoxes.map((b) => b.value).join('');
        if (code.length === 4 && !ui.pinSubmitting) {
          ui.pinSubmitting = true;
          pinBoxes.forEach((b) => {
            b.disabled = true;
          });
          rpc('verify_pin', { pin: code }).then((res) => {
            ui.pinSubmitting = false;
            if (!res || !res.ok) {
              pinBoxes.forEach((b) => {
                b.disabled = false;
                b.value = '';
              });
              if (pinBoxes[0]) pinBoxes[0].focus();
            }
            pollState();
          });
        }
      });
      box.addEventListener('keydown', (e) => {
        if (e.key === 'Backspace' && !box.value && idx > 0) {
          pinBoxes[idx - 1].focus();
        } else if (e.key === 'Escape') {
          rpc('cancel_pin').then(pollState);
        }
      });
    });
    document.getElementById('cancelPinBtn').addEventListener('click', () => {
      rpc('cancel_pin').then(pollState);
    });

    // Transfer HUD
    document.getElementById('fthDismissBtn').addEventListener('click', () => {
      rpc('dismiss_hud').then(pollState);
    });
    document.getElementById('fthRevealBtn').addEventListener('click', () => {
      rpc('reveal_saved').then(pollState);
    });

    // Remote Toolbar
    document.getElementById('remoteMenuBackdrop').addEventListener('click', closeAllRemoteMenus);
    document.getElementById('remoteNetStatusBtn').addEventListener('click', () =>
      toggleRemoteMenu('remoteSettingsMenu')
    );
    document.getElementById('remoteSettingsBtn').addEventListener('click', () =>
      toggleRemoteMenu('remoteSettingsMenu')
    );
    document.getElementById('remoteMoreKeysBtn').addEventListener('click', () =>
      toggleRemoteMenu('remoteKeysMenu')
    );
    document.getElementById('remoteFileBtn').addEventListener('click', () => {
      if (!isProUnlocked()) {
        openBuyoutSheet();
        return;
      }
      toggleRemoteMenu('remoteFileMenu');
    });

    document.getElementById('remoteAudioToggleBtn').addEventListener('click', () => {
      rpc('toggle_remote_audio').then(pollState);
    });
    document.getElementById('remoteFitToggleBtn').addEventListener('click', () => {
      const next = !ui.remoteFitActual;
      ui.remoteFitActual = next;
      rpc('update_config', { adaptiveAspectFill: next }).then(pollState);
      renderRemoteOverlay();
    });
    document.getElementById('remoteFullscreenBtn').addEventListener('click', () => {
      ui.autoEnteredFullscreen = false;
      rpc('win_fullscreen').then(() => setTimeout(pollState, 60));
    });
    document.getElementById('closeRemoteBtn').addEventListener('click', () => {
      rpc('stop_remote').then(pollState);
    });

    document.getElementById('remoteMonitorSeg').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-remote-mon]');
      if (btn && ui.server && ui.server.remoteTarget) {
        rpc('start_remote', {
          peerId: ui.server.remoteTarget.deviceId,
          monitorId: btn.getAttribute('data-remote-mon')
        }).then(pollState);
      }
    });

    document.getElementById('remoteCursorModeBtn').addEventListener('click', () => {
      ui.remoteHideLocalCursor = !ui.remoteHideLocalCursor;
      closeAllRemoteMenus();
      renderRemoteOverlay();
    });
    document.getElementById('remoteCmdSwapBtn').addEventListener('click', () => {
      const next = !(ui.server && ui.server.config && ui.server.config.swapCmdCtrl);
      closeAllRemoteMenus();
      rpc('update_config', { swapCmdCtrl: next }).then(pollState);
    });
    document.querySelectorAll('#remoteKeysMenu [data-combo]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const combo = btn.getAttribute('data-combo');
        closeAllRemoteMenus();
        rpc('remote_input', { event: { kind: 'combo', combo: combo } });
      });
    });

    document.getElementById('tuningFpsRow').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-remote-fps]');
      if (!btn) return;
      const fps = Number(btn.getAttribute('data-remote-fps'));
      if (fps > 60 && !isProUnlocked()) {
        closeAllRemoteMenus();
        openBuyoutSheet();
        return;
      }
      const br = (ui.server && ui.server.config && ui.server.config.bitrateMbps) || 35;
      rpc('reconfig_quality', { fps: fps, bitrateMbps: br }).then(pollState);
    });

    document.getElementById('tuningBitrateRow').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-remote-bitrate]');
      if (!btn) return;
      const br = Number(btn.getAttribute('data-remote-bitrate'));
      if (br > 60 && !isProUnlocked()) {
        closeAllRemoteMenus();
        openBuyoutSheet();
        return;
      }
      const fps = (ui.server && ui.server.config && ui.server.config.fps) || 60;
      rpc('reconfig_quality', { fps: fps, bitrateMbps: br }).then(pollState);
    });

    document.querySelector('[data-remote-open-settings]').addEventListener('click', () => {
      closeAllRemoteMenus();
      rpc('stop_remote').then(() => {
        switchPageView('settings');
        pollState();
      });
    });

    // File Transfer Menu Actions
    document.getElementById('sendLocalFilesBtn').addEventListener('click', () => {
      closeAllRemoteMenus();
      rpc('pick_and_send_files');
    });
    document.getElementById('remoteFileRootRow').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-file-root]');
      if (btn) {
        loadRemoteDirectory(btn.getAttribute('data-file-root'), '');
      }
    });
    document.getElementById('remoteFileUpBtn').addEventListener('click', () => {
      const parts = ui.remoteFileSubPath.split('/').filter(Boolean);
      parts.pop();
      loadRemoteDirectory(ui.remoteFileRoot, parts.join('/'));
    });
    document.getElementById('remoteFileList').addEventListener('click', (e) => {
      const pull = e.target.closest('[data-pull-rel]');
      if (pull) {
        closeAllRemoteMenus();
        rpc('pull_remote_file', {
          root: ui.remoteFileRoot,
          rel: pull.getAttribute('data-pull-rel')
        });
        return;
      }
      const dir = e.target.closest('[data-enter-dir]');
      if (dir) {
        loadRemoteDirectory(ui.remoteFileRoot, dir.getAttribute('data-enter-dir'));
      }
    });

    // Remote Canvas Input Forwarding & Drag-and-Drop
    const canvas = document.getElementById('remoteVideo');
    const remoteOverlay = document.getElementById('remoteViewerOverlay');
    const titlebar = document.getElementById('remoteTitlebar');
    const dropOverlay = document.getElementById('remoteDropOverlay');

    remoteOverlay.addEventListener('mousemove', (e) => {
      if (e.clientY <= 18) {
        titlebar.classList.add('fs-visible');
        clearTimeout(fsHoverTimer);
      } else if (
        e.clientY > 68 &&
        !titlebar.matches(':hover') &&
        document.getElementById('remoteMenuBackdrop').classList.contains('hidden')
      ) {
        clearTimeout(fsHoverTimer);
        fsHoverTimer = setTimeout(() => {
          if (!titlebar.matches(':hover') && document.getElementById('remoteMenuBackdrop').classList.contains('hidden')) {
            titlebar.classList.remove('fs-visible');
          }
        }, 420);
      }
    });

    canvas.addEventListener('mousemove', (e) => {
      if (!ui.server || !ui.server.remoteTarget) return;
      pendingMove = computeCanvasNormalizedCoords(e, canvas, ui.remoteFitActual);
      if (!moveRafPending) {
        moveRafPending = true;
        requestAnimationFrame(() => {
          moveRafPending = false;
          if (pendingMove) {
            rpc('remote_move', pendingMove);
          }
        });
      }
    });

    canvas.addEventListener('mousedown', (e) => {
      canvas.focus();
      if (!ui.server || !ui.server.remoteTarget) return;
      e.preventDefault();
      const pos = computeCanvasNormalizedCoords(e, canvas, ui.remoteFitActual);
      rpc('remote_input', {
        event: {
          kind: 'mousedown',
          nx: pos.nx,
          ny: pos.ny,
          button: e.button,
          clickCount: e.detail || 1
        }
      });
    });

    canvas.addEventListener('mouseup', (e) => {
      if (!ui.server || !ui.server.remoteTarget) return;
      e.preventDefault();
      const pos = computeCanvasNormalizedCoords(e, canvas, ui.remoteFitActual);
      rpc('remote_input', {
        event: {
          kind: 'mouseup',
          nx: pos.nx,
          ny: pos.ny,
          button: e.button,
          clickCount: e.detail || 1
        }
      });
    });

    canvas.addEventListener('contextmenu', (e) => e.preventDefault());

    canvas.addEventListener(
      'wheel',
      (e) => {
        if (!ui.server || !ui.server.remoteTarget) return;
        e.preventDefault();
        rpc('remote_input', {
          event: {
            kind: 'wheel',
            dx: Math.round(e.deltaX),
            dy: Math.round(e.deltaY)
          }
        });
      },
      { passive: false }
    );

    window.addEventListener('keydown', (e) => {
      if (!ui.server || !ui.server.remoteTarget) return;
      if (remoteOverlay.classList.contains('hidden')) return;
      if (e.target && (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT')) return;
      e.preventDefault();
      rpc('remote_input', {
        event: {
          kind: 'keydown',
          code: e.code,
          swapCtrlCmd: Boolean(ui.server.config && ui.server.config.swapCmdCtrl)
        }
      });
    });

    window.addEventListener('keyup', (e) => {
      if (!ui.server || !ui.server.remoteTarget) return;
      if (remoteOverlay.classList.contains('hidden')) return;
      if (e.target && (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT')) return;
      e.preventDefault();
      rpc('remote_input', {
        event: {
          kind: 'keyup',
          code: e.code,
          swapCtrlCmd: Boolean(ui.server.config && ui.server.config.swapCmdCtrl)
        }
      });
    });

    window.addEventListener('blur', () => {
      if (ui.server && ui.server.remoteTarget) {
        rpc('remote_input', { event: { kind: 'reset_modifiers' } });
      }
    });

    const stageScreenEl = document.getElementById('monitorScreen');
    if (stageScreenEl) {
      stageScreenEl.addEventListener('dragover', (e) => {
        if (stageScreenEl.getAttribute('data-drop-peer-id')) {
          e.preventDefault();
        }
      });
      stageScreenEl.addEventListener('drop', (e) => {
        const targetPid = stageScreenEl.getAttribute('data-drop-peer-id');
        if (!targetPid) return;
        e.preventDefault();
        if (e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files.length > 0) {
          uploadDroppedFiles(e.dataTransfer.files, targetPid);
        }
      });
    }

    remoteOverlay.addEventListener('dragenter', (e) => {
      if (!ui.server || !ui.server.remoteTarget) return;
      e.preventDefault();
      dropDragDepth += 1;
      document.getElementById('remoteDropTitle').textContent = t('dropOverlayTitle', {
        name: ui.server.remoteTarget.deviceName
      });
      dropOverlay.classList.remove('hidden');
    });
    remoteOverlay.addEventListener('dragover', (e) => {
      e.preventDefault();
    });
    remoteOverlay.addEventListener('dragleave', (e) => {
      e.preventDefault();
      dropDragDepth = Math.max(0, dropDragDepth - 1);
      if (dropDragDepth === 0) dropOverlay.classList.add('hidden');
    });
    remoteOverlay.addEventListener('drop', (e) => {
      e.preventDefault();
      dropDragDepth = 0;
      dropOverlay.classList.add('hidden');
      if (e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files.length > 0) {
        uploadDroppedFiles(e.dataTransfer.files);
      }
    });
  }

  async function pollState() {
    try {
      const resp = await fetch('/ui-state', { cache: 'no-store' });
      if (resp.ok) {
        ui.server = await resp.json();
        renderAll();
      }
    } catch (_) {}
  }

  async function boot() {
    try {
      const locResp = await fetch('/locales.json', { cache: 'no-store' });
      if (locResp.ok) {
        localesBundle = await locResp.json();
      }
    } catch (_) {}

    bindEvents();
    await pollState();
    setInterval(pollState, 350);
    setTimeout(() => checkForUpdates(false), 4000);
  }

  boot();
})();
