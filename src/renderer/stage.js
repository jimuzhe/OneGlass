(function () {
  const api = window.lanHubAPI;
  const { LanStreamReceiver, computeNormalizedVideoCoords } = window.LanWebRTCEngine;
  const { resolveLocale, applyDomTranslations } = window.OneGlassI18n;

  const videoEl = document.getElementById('stageVideo');
  const waitingSpinner = document.getElementById('waitingSpinner');
  const cornerHotspot = document.getElementById('cornerHotspot');
  const cornerExitAction = document.getElementById('cornerExitAction');

  let receiver = null;
  let hoverTimer = null;
  let hideTimer = null;

  // Physical pointer movement filter: prevents an idle host mouse on the desk
  // from firing synthetic focus/jitter events that steal Mac's cursor
  let lastClientX = null;
  let lastClientY = null;
  let lastActiveMoveTs = 0;
  let lastSendTs = 0;
  let wakeAccumDist = 0;
  let pendingCoords = null;
  let trailTimer = 0;

  function flushStageMove() {
    trailTimer = 0;
    if (!pendingCoords || !receiver) return;
    const { nx, ny } = pendingCoords;
    pendingCoords = null;
    lastSendTs = performance.now();
    receiver.sendInput({ kind: 'mousemove', nx, ny });
  }

  function showExitBriefly(ms = 3200) {
    cornerExitAction.classList.add('visible');
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (!cornerExitAction.matches(':hover')) {
        cornerExitAction.classList.remove('visible');
      }
    }, ms);
  }

  cornerHotspot.addEventListener('mouseenter', () => {
    hoverTimer = setTimeout(() => {
      showExitBriefly(4000);
    }, 750);
  });

  cornerHotspot.addEventListener('mouseleave', () => {
    if (hoverTimer) clearTimeout(hoverTimer);
  });

  cornerExitAction.addEventListener('mouseleave', () => {
    showExitBriefly(600);
  });

  cornerExitAction.addEventListener('click', async () => {
    await api.popTopStackMember();
  });

  videoEl.addEventListener('playing', () => {
    waitingSpinner.classList.add('hidden');
    videoEl.focus();
  });

  videoEl.addEventListener('pointermove', (ev) => {
    if (!receiver) return;

    // Ignore synthetic zero-displacement pointermove events fired on window focus/resize
    if (lastClientX !== null && ev.clientX === lastClientX && ev.clientY === lastClientY) {
      return;
    }

    const now = performance.now();
    const dx = lastClientX !== null ? ev.clientX - lastClientX : 0;
    const dy = lastClientY !== null ? ev.clientY - lastClientY : 0;
    lastClientX = ev.clientX;
    lastClientY = ev.clientY;

    // Require >= 5px intentional movement after > 1.2s idle before waking host mouse forwarding
    if (now - lastActiveMoveTs > 1200) {
      wakeAccumDist += Math.hypot(dx, dy);
      if (wakeAccumDist < 5) return;
      wakeAccumDist = 0;
    }
    lastActiveMoveTs = now;

    const c = computeNormalizedVideoCoords(ev, videoEl);
    if (!c.inside) return;
    if (now - lastSendTs >= 4) {
      if (trailTimer) {
        clearTimeout(trailTimer);
        trailTimer = 0;
      }
      pendingCoords = null;
      lastSendTs = now;
      receiver.sendInput({ kind: 'mousemove', nx: c.nx, ny: c.ny });
    } else {
      pendingCoords = { nx: c.nx, ny: c.ny };
      if (!trailTimer) {
        trailTimer = setTimeout(flushStageMove, 4);
      }
    }
  });

  videoEl.addEventListener('pointerdown', (ev) => {
    videoEl.focus();
    if (!receiver) return;
    lastActiveMoveTs = performance.now();
    const c = computeNormalizedVideoCoords(ev, videoEl);
    if (!c.inside) return;
    ev.preventDefault();
    receiver.sendInput({
      kind: 'mousedown',
      nx: c.nx,
      ny: c.ny,
      button: ev.button,
      clickCount: ev.detail || 1
    });
  });

  videoEl.addEventListener('pointerup', (ev) => {
    if (!receiver) return;
    const c = computeNormalizedVideoCoords(ev, videoEl);
    ev.preventDefault();
    receiver.sendInput({
      kind: 'mouseup',
      nx: c.nx,
      ny: c.ny,
      button: ev.button,
      clickCount: ev.detail || 1
    });
  });

  videoEl.addEventListener('contextmenu', (ev) => ev.preventDefault());

  videoEl.addEventListener(
    'wheel',
    (ev) => {
      if (!receiver) return;
      ev.preventDefault();
      receiver.sendInput({
        kind: 'wheel',
        dx: Math.round(ev.deltaX),
        dy: Math.round(ev.deltaY)
      });
    },
    { passive: false }
  );

  window.addEventListener('keydown', (ev) => {
    if (!receiver) return;
    if ((ev.ctrlKey || ev.metaKey) && ev.altKey && ev.shiftKey && ev.code === 'KeyQ') {
      return;
    }
    ev.preventDefault();
    receiver.sendInput({
      kind: 'keydown',
      code: ev.code
    });
  });

  window.addEventListener('keyup', (ev) => {
    if (!receiver) return;
    ev.preventDefault();
    receiver.sendInput({
      kind: 'keyup',
      code: ev.code
    });
  });

  api.onStageOwnerChanged(() => {
    waitingSpinner.classList.remove('hidden');
  });

  api.onWebRTCSignal(async (sig) => {
    if (sig.sessionKind !== 'extend') return;

    if (sig.signalType === 'offer') {
      if (receiver) {
        receiver.stop();
        receiver = null;
      }
      receiver = new LanStreamReceiver({
        sessionId: sig.sessionId,
        sessionKind: 'extend',
        fromPeerId: sig.fromPeerId,
        replyContext: 'main',
        videoElement: videoEl,
        initialAudioMuted: false
      });
      await receiver.handleSignal(sig);
    } else if (receiver && sig.sessionId === receiver.sessionId) {
      await receiver.handleSignal(sig);
    }
  });

  api.getBootstrap().then((boot) => {
    if (boot && boot.profile) {
      const loc = resolveLocale(boot.profile.language, boot.systemLocale);
      applyDomTranslations(document, loc);
    }
  }).catch(() => {});

  if (api.onStageLocaleChanged) {
    api.onStageLocaleChanged(({ locale }) => {
      applyDomTranslations(document, locale || 'en');
    });
  }

  api.notifyStageReady();
})();
