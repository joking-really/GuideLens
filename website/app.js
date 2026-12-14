/* GuideLens Workbench Interactions (engine remains untouched in scrollcraft.js) */
(function () {
  'use strict';

  if (window.ScrollCraft && typeof window.ScrollCraft.mount === 'function') {
    window.ScrollCraft.mount(document);
  }

  var reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var finePointer = window.matchMedia('(hover: hover) and (pointer: fine)').matches;

  // 1. Subtle pointer depth on Hero Stage planes (CSS `translate`, separate from scrollcraft `transform`)
  var heroStage = document.getElementById('hero-stage');
  if (heroStage && finePointer && !reduceMotion) {
    var planes = Array.prototype.slice.call(heroStage.querySelectorAll('.hero-plane[data-depth]'));
    heroStage.addEventListener('pointermove', function (e) {
      var rect = heroStage.getBoundingClientRect();
      var nx = (e.clientX - rect.left) / Math.max(rect.width, 1) - 0.5;
      var ny = (e.clientY - rect.top) / Math.max(rect.height, 1) - 0.5;
      planes.forEach(function (plane) {
        var d = parseFloat(plane.getAttribute('data-depth')) || 0.5;
        plane.style.translate = (nx * -18 * d).toFixed(1) + 'px ' + (ny * -14 * d).toFixed(1) + 'px';
      });
    }, { passive: true });
    heroStage.addEventListener('pointerleave', function () {
      planes.forEach(function (plane) { plane.style.translate = '0px 0px'; });
    });
  }

  // 2. Signature Move: Execution-Trace HUD Rail + Left Workbench Rail sync
  var sectionIds = ['overview', 'demo-scrub', 'guide', 'gallery', 'brains', 'shortcuts', 'download'];
  var sections = sectionIds.map(function (id) { return document.getElementById(id); }).filter(Boolean);
  var traceHud = document.getElementById('trace-hud');
  var traceNodes = Array.prototype.slice.call(document.querySelectorAll('[data-trace-step]'));
  var railLinks = Array.prototype.slice.call(document.querySelectorAll('[data-rail-target]'));

  var lastStep = -1;
  function updateTrace() {
    var mid = window.scrollY + window.innerHeight * 0.42;
    var activeIdx = 0;
    for (var i = 0; i < sections.length; i++) {
      var top = sections[i].offsetTop;
      if (mid >= top) activeIdx = i;
    }

    var docMax = Math.max(document.documentElement.scrollHeight - window.innerHeight, 1);
    var p = Math.min(Math.max(window.scrollY / docMax, 0), 1);
    if (traceHud) {
      traceHud.setAttribute('data-sc-verify-state', 'step:' + activeIdx + ';p:' + p.toFixed(2));
    }

    if (activeIdx === lastStep) return;
    lastStep = activeIdx;

    traceNodes.forEach(function (node, idx) {
      node.classList.toggle('is-current', idx === activeIdx);
      node.classList.toggle('is-passed', idx < activeIdx);
    });

    var activeId = sectionIds[activeIdx];
    railLinks.forEach(function (link) {
      link.classList.toggle('is-active', link.getAttribute('data-rail-target') === activeId);
    });
  }

  window.addEventListener('scroll', updateTrace, { passive: true });
  window.addEventListener('resize', updateTrace, { passive: true });
  updateTrace();

  // 3. Act 5: Brains / Offline STT / Companions Inspector Tabs (clickable + gentle scroll sync on desktop)
  var tabs = Array.prototype.slice.call(document.querySelectorAll('[data-wb-tab]'));
  var panels = [
    document.getElementById('panel-brains'),
    document.getElementById('panel-voice'),
    document.getElementById('panel-companions')
  ];
  var userSelectedTab = false;

  function setTab(index, fromUser) {
    if (fromUser) userSelectedTab = true;
    tabs.forEach(function (tab, idx) {
      var on = idx === index;
      tab.classList.toggle('is-active', on);
      tab.setAttribute('aria-selected', on ? 'true' : 'false');
    });
    panels.forEach(function (panel, idx) {
      if (!panel) return;
      var on = idx === index;
      panel.classList.toggle('is-active', on);
      if (on) panel.removeAttribute('hidden');
      else panel.setAttribute('hidden', '');
    });
  }

  tabs.forEach(function (tab) {
    tab.addEventListener('click', function () {
      var idx = parseInt(tab.getAttribute('data-wb-tab'), 10) || 0;
      setTab(idx, true);
    });
  });

  var brainsAct = document.getElementById('brains');
  if (brainsAct && !reduceMotion && window.innerWidth > 860) {
    window.addEventListener('scroll', function () {
      if (userSelectedTab) return;
      var p = parseFloat(getComputedStyle(brainsAct).getPropertyValue('--sc-p')) || 0;
      var idx = p < 0.34 ? 0 : (p < 0.68 ? 1 : 2);
      setTab(idx, false);
    }, { passive: true });
  }

  // 4. Companion & Pose Switcher inside Panel 2
  var compData = {
    mochi: '<strong>Mochi (pixel_cat):</strong> Minimal ivory studio feline that perches quietly above the taskbar and follows active UI focus. Switch to Hidden stealth mode anytime.',
    byte: '<strong>Byte (tech_nerd):</strong> Matte obsidian visor bot paired with local tiny-voca M2 voice cues and crisp step callouts.',
    sora: '<strong>Sora (anime_guide):</strong> Serene floating halo sprite with F2 voice cues and clean visual pacing beside active apps.',
    flow: '<strong>Flow (minimal_orb):</strong> Frosted geometric concentric ring companion with M2 voice cues for distraction-free focus.'
  };
  var compButtons = Array.prototype.slice.call(document.querySelectorAll('[data-pick-comp]'));
  var compDesc = document.getElementById('comp-wb-desc');

  compButtons.forEach(function (btn) {
    btn.addEventListener('click', function () {
      var key = btn.getAttribute('data-pick-comp');
      compButtons.forEach(function (b) { b.classList.toggle('is-active', b === btn); });
      if (compDesc && compData[key]) compDesc.innerHTML = compData[key];
    });
  });

  var poseData = {
    peek: { src: './assets/screenshot-overlay-peeking.png', cap: 'Screen Day idle perch', alt: 'GuideLens companion peeking while Screen Day is active' },
    dance: { src: './assets/screenshot-overlay-dance.png', cap: 'Celebration & task complete', alt: 'GuideLens companion dancing after step completion' },
    bonk: { src: './assets/screenshot-overlay-bonk.png', cap: 'UI drift re-grounding alert', alt: 'GuideLens companion re-grounding when UI shifts' }
  };
  var poseButtons = Array.prototype.slice.call(document.querySelectorAll('[data-pose]'));
  var poseImg = document.getElementById('wb-pose-img');
  var poseCap = document.getElementById('wb-pose-cap');

  poseButtons.forEach(function (btn) {
    btn.addEventListener('click', function () {
      var key = btn.getAttribute('data-pose');
      var item = poseData[key];
      if (!item) return;
      poseButtons.forEach(function (b) {
        var on = b === btn;
        b.classList.toggle('wb-btn--accent', on);
        b.classList.toggle('wb-btn--ghost', !on);
      });
      if (poseImg) {
        poseImg.src = item.src;
        poseImg.alt = item.alt;
      }
      if (poseCap) poseCap.textContent = item.cap;
    });
  });

  // 5. Copy-to-Clipboard Buttons
  Array.prototype.forEach.call(document.querySelectorAll('[data-copy-target]'), function (btn) {
    btn.addEventListener('click', function () {
      var targetId = btn.getAttribute('data-copy-target');
      var codeEl = document.getElementById(targetId);
      if (!codeEl) return;
      var text = codeEl.textContent.trim();
      var box = btn.closest('.code-copy-box');
      var feedback = box && box.nextElementSibling && box.nextElementSibling.classList.contains('copy-feedback')
        ? box.nextElementSibling
        : null;

      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(function () {
          if (feedback) feedback.textContent = 'Copied to clipboard.';
        }).catch(function () {
          if (feedback) feedback.textContent = 'Copy manually from the box above.';
        });
      } else if (feedback) {
        feedback.textContent = 'Copy manually from the box above.';
      }
    });
  });

  // 6. Filterable Command Launchers (Act 7 inline + Ctrl+K modal)
  function wireFilter(inputId, listId) {
    var input = document.getElementById(inputId);
    var list = document.getElementById(listId);
    if (!input || !list) return;
    var items = Array.prototype.slice.call(list.querySelectorAll('li'));
    input.addEventListener('input', function () {
      var q = input.value.trim().toLowerCase();
      items.forEach(function (li) {
        var hay = (li.textContent + ' ' + (li.getAttribute('data-keywords') || '')).toLowerCase();
        li.hidden = Boolean(q && hay.indexOf(q) === -1);
      });
    });
  }
  wireFilter('close-filter', 'close-results');
  wireFilter('modal-filter', 'modal-results');

  // 7. Quick Launcher Modal & Image Lightbox Modal
  var launcherModal = document.getElementById('launcher-modal');
  var modalFilter = document.getElementById('modal-filter');
  var launcherClose = document.getElementById('launcher-close');
  var lightboxModal = document.getElementById('lightbox-modal');
  var lightboxImg = document.getElementById('lightbox-img');
  var lightboxCap = document.getElementById('lightbox-caption');
  var lightboxClose = document.getElementById('lightbox-close');
  var lastTrigger = null;

  function openLauncher(trigger) {
    if (!launcherModal) return;
    lastTrigger = trigger || document.activeElement;
    launcherModal.removeAttribute('hidden');
    if (modalFilter) {
      modalFilter.value = '';
      modalFilter.dispatchEvent(new Event('input'));
      modalFilter.focus();
    }
  }

  function closeLauncher() {
    if (!launcherModal || launcherModal.hasAttribute('hidden')) return;
    launcherModal.setAttribute('hidden', '');
    if (lastTrigger && typeof lastTrigger.focus === 'function') lastTrigger.focus();
  }

  function openLightbox(src, title, trigger) {
    if (!lightboxModal || !lightboxImg) return;
    lastTrigger = trigger || document.activeElement;
    lightboxImg.src = src;
    lightboxImg.alt = title || 'GuideLens screenshot preview';
    if (lightboxCap) lightboxCap.textContent = title || 'Screenshot preview';
    lightboxModal.removeAttribute('hidden');
    if (lightboxClose) lightboxClose.focus();
  }

  function closeLightbox() {
    if (!lightboxModal || lightboxModal.hasAttribute('hidden')) return;
    lightboxModal.setAttribute('hidden', '');
    if (lastTrigger && typeof lastTrigger.focus === 'function') lastTrigger.focus();
  }

  Array.prototype.forEach.call(document.querySelectorAll('[data-open-launcher]'), function (btn) {
    btn.addEventListener('click', function () { openLauncher(btn); });
  });
  if (launcherClose) launcherClose.addEventListener('click', closeLauncher);
  if (launcherModal) {
    launcherModal.addEventListener('click', function (e) {
      if (e.target === launcherModal) closeLauncher();
    });
    Array.prototype.forEach.call(launcherModal.querySelectorAll('[data-jump-close]'), function (a) {
      a.addEventListener('click', closeLauncher);
    });
  }

  Array.prototype.forEach.call(document.querySelectorAll('[data-lightbox-src]'), function (btn) {
    btn.addEventListener('click', function () {
      openLightbox(btn.getAttribute('data-lightbox-src'), btn.getAttribute('data-lightbox-title'), btn);
    });
  });
  if (lightboxClose) lightboxClose.addEventListener('click', closeLightbox);
  if (lightboxModal) {
    lightboxModal.addEventListener('click', function (e) {
      if (e.target === lightboxModal) closeLightbox();
    });
  }

  document.addEventListener('keydown', function (e) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (launcherModal && launcherModal.hasAttribute('hidden')) openLauncher(document.activeElement);
      else closeLauncher();
    } else if (e.key === 'Escape') {
      closeLauncher();
      closeLightbox();
    }
  });

  // 5. Mixpanel core product events
  function trackMp(eventName, props) {
    if (window.mixpanel && typeof window.mixpanel.track === 'function') {
      try {
        window.mixpanel.track(eventName, props);
      } catch (_err) {}
    }
  }

  trackMp('Landing Page Viewed', {
    product: 'GuideLens',
    version: '2.3.0',
    host: window.location.hostname,
    path: window.location.pathname
  });

  document.addEventListener('click', function (e) {
    var link = e.target && e.target.closest ? e.target.closest('a') : null;
    if (link) {
      var href = link.getAttribute('href') || '';
      var label = (link.textContent || '').trim().slice(0, 80);
      if (href.indexOf('GuideLens-v2.3.0-windows-x64') !== -1) {
        trackMp('Download Clicked', {
          artifact: href.indexOf('.zip') !== -1 ? 'zip' : 'exe',
          href: href,
          label: label
        });
        return;
      }
      if (href.indexOf('github.com/joking-really/GuideLens') !== -1 || href.indexOf('youtu.be/x-D5DxyOj_k') !== -1) {
        trackMp('CTA Clicked', {
          target: href.indexOf('github.com') !== -1 ? 'github' : 'youtube_demo',
          label: label
        });
        return;
      }
    }
    var launcherBtn = e.target && e.target.closest ? e.target.closest('[data-open-launcher]') : null;
    if (launcherBtn) {
      trackMp('CTA Clicked', {
        target: 'quick_launcher',
        label: (launcherBtn.textContent || '').trim().slice(0, 80)
      });
    }
  });
}());
