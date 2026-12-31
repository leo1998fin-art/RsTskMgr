(() => {
  'use strict';

  // --- IPC ---
  let nextId = 1;
  const pending = new Map();

  window.__rtmResolve = (msg) => {
    const entry = pending.get(msg.id);
    if (!entry) return;
    pending.delete(msg.id);
    clearTimeout(entry.timer);
    entry.resolve(msg.data);
  };

  function ipc(cmd, args = {}) {
    return new Promise((resolve, reject) => {
      const id = nextId++;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`IPC timeout: ${cmd}`));
      }, 15000);
      pending.set(id, { resolve, reject, timer });
      try {
        window.ipc.postMessage(JSON.stringify({ id, cmd, args }));
      } catch (e) {
        pending.delete(id);
        clearTimeout(timer);
        reject(e);
      }
    });
  }

  // --- State ---
  const state = {
    tab: 'processes',
    snapshot: null,
    settings: { interval_ms: 1000, theme: 'dark', always_on_top: false, accent_color: '#60cdff', paused: false, history_retention_hours: 168, compact_mode: false },
    search: '',
    procFilter: 'all',
    procSort: 'cpu',
    procAsc: false,
    groupByName: true,
    expandedGroups: new Set(),
    selectedPid: null,
    selectedPath: '',
    selectedName: '',
    selectedSuspended: false,
    selectedEco: false,
    perfMetric: 'cpu',
    perfRange: '1h',
    perfHistory: null,
    analyticsRange: '1h',
    analyticsData: null,
    analyticsSort: 'score',
    analyticsAsc: false,
    detailsSort: 'cpu',
    detailsAsc: false,
    svcFilter: 'all',
    services: [],
    startup: [],
    chartHoverIdx: -1,
    pollTimer: null,
    auxTick: 0,
  };

  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  function toast(msg, kind = 'info') {
    const el = document.createElement('div');
    el.className = `toast ${kind === 'err' ? 'err' : kind === 'ok' ? 'ok' : ''}`;
    el.textContent = msg;
    $('toastWrap').appendChild(el);
    setTimeout(() => el.remove(), 3500);
  }

  function fmtBytesSpeed(bps) {
    const mb = bps / (1024 * 1024);
    if (mb >= 1) return `${mb.toFixed(1)} МБ/с`;
    const kb = bps / 1024;
    if (kb >= 1) return `${kb.toFixed(0)} КБ/с`;
    return `${bps} Б/с`;
  }

  function fmtNetSpeed(bps) {
    const mbps = (bps * 8) / 1_000_000;
    if (mbps >= 1) return `${mbps.toFixed(1)} Мбит/с`;
    const kbps = (bps * 8) / 1000;
    return `${kbps.toFixed(0)} Кбит/с`;
  }

  function fmtMem(mb) {
    if (mb >= 1024) return `${(mb / 1024).toFixed(2)} ГБ`;
    return `${mb.toFixed(0)} МБ`;
  }

  function fmtDuration(sec) {
    sec = Math.max(0, Math.floor(sec || 0));
    const h = Math.floor(sec / 3600);
    const m = Math.floor((sec % 3600) / 60);
    const s = sec % 60;
    if (h > 0) return `${h}ч ${m}м ${s}с`;
    if (m > 0) return `${m}м ${s}с`;
    return `${s}с`;
  }

  function fmtTime(ts) {
    if (!ts) return '—';
    const d = new Date(ts * 1000);
    return d.toLocaleTimeString(document.documentElement.lang === 'ru' ? 'ru-RU' : undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  }

  function heatClass(val, mid, high) {
    if (val >= high) return 'heat-high';
    if (val >= mid) return 'heat-mid';
    if (val > 0.1) return 'heat-low';
    return '';
  }

  function hexToRgb(hex) {
    const h = (hex || '#60cdff').replace('#', '');
    if (h.length !== 6) return '96, 205, 255';
    return `${parseInt(h.slice(0, 2), 16)}, ${parseInt(h.slice(2, 4), 16)}, ${parseInt(h.slice(4, 6), 16)}`;
  }

  const SVG_PAUSE = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.2"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>';
  const SVG_PLAY = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.2"><polygon points="6 4 20 12 6 20 6 4"/></svg>';
  const SVG_SUN = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="5"/><line x1="12" y1="1" x2="12" y2="3"/><line x1="12" y1="21" x2="12" y2="23"/><line x1="4.22" y1="4.22" x2="5.64" y2="5.64"/><line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/><line x1="1" y1="12" x2="3" y2="12"/><line x1="21" y1="12" x2="23" y2="12"/><line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/><line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/></svg>';
  const SVG_MOON = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>';
  const SVG_USER = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" style="vertical-align:-2px;margin-right:5px"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>';

  const iconCache = new Map();
  const iconInflight = new Set();
  const iconToFetch = new Set();
  let iconFetchTimer = null;

  function scheduleIconFetch() {
    if (iconFetchTimer || iconToFetch.size === 0) return;
    iconFetchTimer = setTimeout(async () => {
      iconFetchTimer = null;
      const batch = Array.from(iconToFetch).slice(0, 50);
      batch.forEach((p) => { iconToFetch.delete(p); iconInflight.add(p); });
      try {
        const res = await ipc('get_icons', { paths: batch });
        let changed = false;
        for (const p of batch) {
          iconInflight.delete(p);
          if (res && res[p]) {
            iconCache.set(p, res[p]);
            changed = true;
          } else {
            iconCache.set(p, null);
          }
        }
        if (changed) {
          if (state.tab === 'processes') renderProcesses();
          else if (state.tab === 'analytics' || state.tab === 'history') renderAnalytics();
          else if (state.tab === 'startup') renderStartup();
          else if (state.tab === 'details') renderDetails();
        }
      } catch (_) {
        batch.forEach((p) => iconInflight.delete(p));
      }
      if (iconToFetch.size > 0) scheduleIconFetch();
    }, 80);
  }

  function procIconHtml(name, category, exePath) {
    if (exePath && iconCache.has(exePath)) {
      const url = iconCache.get(exePath);
      if (url) return `<img class="proc-real-icon" src="${url}" alt="">`;
    } else if (exePath && !iconInflight.has(exePath)) {
      iconToFetch.add(exePath);
      scheduleIconFetch();
    }
    const cls = category === 'windows' ? 'icon-win' : category === 'background' ? 'icon-bg' : '';
    const ch = (name || '?').replace(/\.exe$/i, '').slice(0, 1).toUpperCase();
    return `<span class="proc-icon ${cls}">${esc(ch)}</span>`;
  }

  function applySettingsUI(s) {
    if (!s) return;
    state.settings = s;
    document.documentElement.dataset.theme = s.theme === 'light' ? 'light' : 'dark';
    document.documentElement.style.setProperty('--accent', s.accent_color || '#60cdff');
    document.documentElement.style.setProperty('--accent-rgb', hexToRgb(s.accent_color));
    $('themeIcon').innerHTML = s.theme === 'light' ? SVG_MOON : SVG_SUN;
    $('pinBtn').classList.toggle('active', !!s.always_on_top);
    $('pauseBtn').classList.toggle('active', !!s.paused);
    $('pauseIcon').innerHTML = s.paused ? SVG_PLAY : SVG_PAUSE;
    $('pauseText').textContent = s.paused ? 'Пуск' : 'Пауза';
    $('hudPauseBtn').innerHTML = s.paused ? SVG_PLAY : SVG_PAUSE;
    $('hudDot').classList.toggle('paused', !!s.paused);
    $('appShell').classList.toggle('hidden', !!s.compact_mode);
    $('compactHud').classList.toggle('hidden', !s.compact_mode);
    $('setInterval').value = String(s.interval_ms || 1000);
    $('setRetention').value = String(s.history_retention_hours || 168);
    $('setTheme').value = s.theme || 'dark';
    $('setAlwaysOnTop').checked = !!s.always_on_top;
    document.querySelectorAll('#accentSwatches .swatch').forEach((el) => {
      el.classList.toggle('active', el.dataset.color === s.accent_color);
    });
  }

  // --- Processes ---
  function matchesSearch(text) {
    if (!state.search) return true;
    return String(text || '').toLowerCase().includes(state.search);
  }

  function statusPill(status) {
    if (status === 'Приостановлен') return `<span class="status-pill pill-warn">${esc(status)}</span>`;
    if (status === 'Эффективность') return `<span class="status-pill pill-eco">${esc(status)}</span>`;
    if (status === 'Выполняется') return `<span class="status-pill pill-run">${esc(status)}</span>`;
    return `<span class="status-pill pill-stop">${esc(status)}</span>`;
  }

  function renderProcesses() {
    if (!state.snapshot) return;
    const procs = state.snapshot.processes || [];
    const filtered = procs.filter((p) => {
      if (state.procFilter !== 'all' && p.category !== state.procFilter) return false;
      if (state.search && !matchesSearch(p.name) && !matchesSearch(p.pid) && !matchesSearch(p.exe_path)) return false;
      return true;
    });

    const sum = state.snapshot.summary;
    $('procSubtitle').textContent = `Показано: ${filtered.length} из ${procs.length} • Потоков: ${sum.total_threads} • Аптайм: ${fmtDuration(sum.uptime_sec)}`;

    const dir = state.procAsc ? 1 : -1;
    const sortKey = state.procSort;
    const getVal = (p) => {
      switch (sortKey) {
        case 'name': return p.name.toLowerCase();
        case 'pid': return p.pid;
        case 'status': return p.status;
        case 'cpu': return p.cpu_percent;
        case 'avg_cpu': return p.avg_cpu_percent;
        case 'mem': return p.mem_mb;
        case 'avg_mem': return p.avg_mem_mb;
        case 'disk': return (p.disk_read_bps || 0) + (p.disk_write_bps || 0);
        case 'threads': return p.threads || 0;
        default: return p.cpu_percent;
      }
    };

    const tbody = $('procTbody');
    let html = '';

    if (state.groupByName) {
      const map = new Map();
      for (const p of filtered) {
        let g = map.get(p.name);
        if (!g) {
          g = { name: p.name, category: p.category, items: [], cpu: 0, avg_cpu: 0, mem: 0, avg_mem: 0, disk: 0, threads: 0, status: p.status, main: p };
          map.set(p.name, g);
        }
        g.items.push(p);
        g.cpu += p.cpu_percent;
        g.avg_cpu += p.avg_cpu_percent;
        g.mem += p.mem_mb;
        g.avg_mem += p.avg_mem_mb;
        g.disk += (p.disk_read_bps || 0) + (p.disk_write_bps || 0);
        g.threads += p.threads || 0;
        if (p.cpu_percent > g.main.cpu_percent) g.main = p;
      }
      const groups = Array.from(map.values()).sort((a, b) => {
        const av = sortKey === 'name' ? a.name.toLowerCase() : sortKey === 'pid' ? a.main.pid : sortKey === 'status' ? a.status : sortKey === 'cpu' ? a.cpu : sortKey === 'avg_cpu' ? a.avg_cpu : sortKey === 'mem' ? a.mem : sortKey === 'avg_mem' ? a.avg_mem : sortKey === 'disk' ? a.disk : a.threads;
        const bv = sortKey === 'name' ? b.name.toLowerCase() : sortKey === 'pid' ? b.main.pid : sortKey === 'status' ? b.status : sortKey === 'cpu' ? b.cpu : sortKey === 'avg_cpu' ? b.avg_cpu : sortKey === 'mem' ? b.mem : sortKey === 'avg_mem' ? b.avg_mem : sortKey === 'disk' ? b.disk : b.threads;
        if (typeof av === 'string') return av.localeCompare(bv) * dir;
        return (av - bv) * dir;
      });

      const renderGroupRow = (g) => {
        const expanded = state.expandedGroups.has(g.name);
        const multi = g.items.length > 1;
        const sel = state.selectedPid === g.main.pid ? 'selected' : '';
        let out = `<tr class="${sel}" data-pid="${g.main.pid}" data-name="${esc(g.name)}" data-path="${esc(g.main.exe_path)}" data-susp="${g.main.is_suspended ? 1 : 0}" data-eco="${g.main.is_eco ? 1 : 0}">
          <td class="col-name"><div class="proc-name-cell">
            ${multi ? `<span class="group-caret" data-group="${esc(g.name)}">${expanded ? '▾' : '▸'}</span>` : '<span style="width:16px;display:inline-block"></span>'}
            ${procIconHtml(g.name, g.category, g.main.exe_path)}
            <span>${esc(g.name)}</span>
            ${multi ? `<span class="proc-count">${g.items.length}</span>` : ''}
          </div></td>
          <td class="col-num">${g.main.pid}</td>
          <td class="col-status">${statusPill(g.main.status)}</td>
          <td class="col-heat ${heatClass(g.cpu, 15, 40)}">${g.cpu.toFixed(1)}%</td>
          <td class="col-num">${g.avg_cpu.toFixed(1)}%</td>
          <td class="col-heat ${heatClass(g.mem, 500, 1500)}">${fmtMem(g.mem)}</td>
          <td class="col-num">${fmtMem(g.avg_mem)}</td>
          <td class="col-heat ${heatClass(g.disk / 1048576, 5, 40)}">${fmtBytesSpeed(g.disk)}</td>
          <td class="col-num">${g.threads}</td>
        </tr>`;
        if (multi && expanded) {
          g.items.sort((a, b) => b.cpu_percent - a.cpu_percent);
          for (const p of g.items) {
            const csel = state.selectedPid === p.pid ? 'selected' : '';
            const disk = (p.disk_read_bps || 0) + (p.disk_write_bps || 0);
            out += `<tr class="child-row ${csel}" data-pid="${p.pid}" data-name="${esc(p.name)}" data-path="${esc(p.exe_path)}" data-susp="${p.is_suspended ? 1 : 0}" data-eco="${p.is_eco ? 1 : 0}">
              <td class="col-name">${esc(p.name)}</td>
              <td class="col-num">${p.pid}</td>
              <td class="col-status">${statusPill(p.status)}</td>
              <td class="col-heat ${heatClass(p.cpu_percent, 15, 40)}">${p.cpu_percent.toFixed(1)}%</td>
              <td class="col-num">${p.avg_cpu_percent.toFixed(1)}%</td>
              <td class="col-heat ${heatClass(p.mem_mb, 500, 1500)}">${fmtMem(p.mem_mb)}</td>
              <td class="col-num">${fmtMem(p.avg_mem_mb)}</td>
              <td class="col-heat">${fmtBytesSpeed(disk)}</td>
              <td class="col-num">${p.threads}</td>
            </tr>`;
          }
        }
        return out;
      };

      if (sortKey === 'status') {
        const apps = groups.filter((g) => g.category === 'app');
        const bg = groups.filter((g) => g.category === 'background');
        const win = groups.filter((g) => g.category === 'windows');
        const sections = [
          { title: 'Приложения', items: apps },
          { title: 'Фоновые процессы', items: bg },
          { title: 'Процессы Windows', items: win },
        ];
        if (state.procAsc) sections.reverse();
        for (const sec of sections) {
          if (!sec.items.length) continue;
          html += `<tr class="section-row"><td colspan="9">${sec.title} (${sec.items.length}):</td></tr>`;
          for (const g of sec.items) html += renderGroupRow(g);
        }
      } else {
        for (const g of groups) html += renderGroupRow(g);
      }
    } else {
      const sorted = filtered.slice().sort((a, b) => {
        const av = getVal(a), bv = getVal(b);
        if (typeof av === 'string') return av.localeCompare(bv) * dir;
        return (av - bv) * dir;
      });
      for (const p of sorted) {
        const sel = state.selectedPid === p.pid ? 'selected' : '';
        const disk = (p.disk_read_bps || 0) + (p.disk_write_bps || 0);
        html += `<tr class="${sel}" data-pid="${p.pid}" data-name="${esc(p.name)}" data-path="${esc(p.exe_path)}" data-susp="${p.is_suspended ? 1 : 0}" data-eco="${p.is_eco ? 1 : 0}">
          <td class="col-name"><div class="proc-name-cell">${procIconHtml(p.name, p.category, p.exe_path)}<span>${esc(p.name)}</span></div></td>
          <td class="col-num">${p.pid}</td>
          <td class="col-status">${statusPill(p.status)}</td>
          <td class="col-heat ${heatClass(p.cpu_percent, 15, 40)}">${p.cpu_percent.toFixed(1)}%</td>
          <td class="col-num">${p.avg_cpu_percent.toFixed(1)}%</td>
          <td class="col-heat ${heatClass(p.mem_mb, 500, 1500)}">${fmtMem(p.mem_mb)}</td>
          <td class="col-num">${fmtMem(p.avg_mem_mb)}</td>
          <td class="col-heat ${heatClass(disk / 1048576, 5, 40)}">${fmtBytesSpeed(disk)}</td>
          <td class="col-num">${p.threads}</td>
        </tr>`;
      }
    }
    tbody.innerHTML = html;
  }

  function updateEndTaskButtons() {
    const dis = !state.selectedPid;
    $('endTaskBtn').disabled = dis;
    $('detailsEndTaskBtn').disabled = dis;
  }

  // --- Performance Charts ---
  function metricMeta(m) {
    const css = getComputedStyle(document.documentElement);
    const accent = css.getPropertyValue('--accent').trim() || '#60cdff';
    switch (m) {
      case 'mem': return { label: 'Память (ОЗУ)', color: '#a78bfa', unit: '%', max: 100 };
      case 'disk': return { label: 'Диск', color: '#34d399', unit: '%', max: 100 };
      case 'net': return { label: 'Сеть (RX+TX)', color: '#fbbf24', unit: ' Мбит/с', max: null };
      case 'gpu': return { label: 'Графический процессор (ГП)', color: '#fb7185', unit: '%', max: 100 };
      default: return { label: 'ЦП', color: accent, unit: '%', max: 100 };
    }
  }

  function pointValue(p, m) {
    switch (m) {
      case 'mem': return p.mem_percent || 0;
      case 'disk': return p.disk_active || 0;
      case 'net': return (p.net_rx_mbps || 0) + (p.net_tx_mbps || 0);
      case 'gpu': return p.gpu || 0;
      default: return p.cpu || 0;
    }
  }

  function drawSpark(canvasId, values, color, maxVal = 100) {
    const c = $(canvasId);
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    const rect = c.getBoundingClientRect();
    if (rect.width < 2 || rect.height < 2) return;
    c.width = Math.floor(rect.width * dpr);
    c.height = Math.floor(rect.height * dpr);
    const ctx = c.getContext('2d');
    ctx.scale(dpr, dpr);
    const w = rect.width, h = rect.height;
    ctx.clearRect(0, 0, w, h);
    if (!values || values.length < 2) return;
    const max = maxVal || Math.max(1, ...values) * 1.15;
    ctx.beginPath();
    values.forEach((v, i) => {
      const x = (i / (values.length - 1)) * w;
      const y = h - (Math.min(v, max) / max) * (h - 4) - 2;
      if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
    });
    ctx.strokeStyle = color;
    ctx.lineWidth = 1.6;
    ctx.stroke();
    ctx.lineTo(w, h);
    ctx.lineTo(0, h);
    ctx.closePath();
    ctx.fillStyle = color + '28';
    ctx.fill();
  }

  function renderMainChart() {
    const c = $('perfMainChart');
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    const rect = c.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) return;
    c.width = Math.floor(rect.width * dpr);
    c.height = Math.floor(rect.height * dpr);
    const ctx = c.getContext('2d');
    ctx.scale(dpr, dpr);
    const w = rect.width, h = rect.height;
    const padL = 42, padR = 12, padT = 12, padB = 24;
    const pw = w - padL - padR, ph = h - padT - padB;
    ctx.clearRect(0, 0, w, h);

    const hist = state.perfHistory;
    const pts = (hist && hist.points) ? hist.points : [];
    const meta = metricMeta(state.perfMetric);
    const vals = pts.map((p) => pointValue(p, state.perfMetric));
    const maxY = meta.max || Math.max(1, ...vals, 1) * 1.15;

    // Grid
    ctx.strokeStyle = 'rgba(148,163,184,0.16)';
    ctx.lineWidth = 1;
    ctx.font = '10.5px Segoe UI, sans-serif';
    ctx.fillStyle = 'rgba(166,176,191,0.75)';
    for (let i = 0; i <= 4; i++) {
      const y = padT + (ph * i) / 4;
      ctx.beginPath(); ctx.moveTo(padL, y); ctx.lineTo(padL + pw, y); ctx.stroke();
      const label = (maxY * (1 - i / 4)).toFixed(meta.max ? 0 : 1);
      ctx.textAlign = 'right';
      ctx.fillText(meta.max ? `${label}%` : label, padL - 6, y + 3.5);
    }

    if (pts.length < 2) {
      ctx.fillStyle = 'rgba(166,176,191,0.7)';
      ctx.textAlign = 'center';
      ctx.fillText('Накапливаем данные...', padL + pw / 2, padT + ph / 2);
      return;
    }

    const xOf = (i) => padL + (i / (pts.length - 1)) * pw;
    const yOf = (v) => padT + ph - (Math.min(v, maxY) / maxY) * ph;

    // Time labels
    ctx.textAlign = 'center';
    const steps = Math.min(5, pts.length - 1);
    for (let s = 0; s <= steps; s++) {
      const idx = Math.round((s / steps) * (pts.length - 1));
      ctx.fillText(fmtTime(pts[idx].ts), xOf(idx), h - 6);
    }

    // Area + Line
    const grad = ctx.createLinearGradient(0, padT, 0, padT + ph);
    grad.addColorStop(0, meta.color + '55');
    grad.addColorStop(1, meta.color + '05');
    ctx.beginPath();
    vals.forEach((v, i) => {
      if (i === 0) ctx.moveTo(xOf(i), yOf(v)); else ctx.lineTo(xOf(i), yOf(v));
    });
    ctx.strokeStyle = meta.color;
    ctx.lineWidth = 2;
    ctx.stroke();
    ctx.lineTo(xOf(vals.length - 1), padT + ph);
    ctx.lineTo(xOf(0), padT + ph);
    ctx.closePath();
    ctx.fillStyle = grad;
    ctx.fill();

    // Average line
    const avg = vals.reduce((a, b) => a + b, 0) / vals.length;
    if ($('showAvgLine').checked) {
      ctx.save();
      ctx.setLineDash([5, 4]);
      ctx.strokeStyle = 'rgba(255,255,255,0.45)';
      ctx.lineWidth = 1.2;
      ctx.beginPath(); ctx.moveTo(padL, yOf(avg)); ctx.lineTo(padL + pw, yOf(avg)); ctx.stroke();
      ctx.restore();
    }

    // P95 line
    if ($('showP95Line').checked) {
      const sorted = vals.slice().sort((a, b) => a - b);
      const p95 = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95))];
      ctx.save();
      ctx.setLineDash([3, 3]);
      ctx.strokeStyle = '#fbbf24';
      ctx.lineWidth = 1.2;
      ctx.beginPath(); ctx.moveTo(padL, yOf(p95)); ctx.lineTo(padL + pw, yOf(p95)); ctx.stroke();
      ctx.restore();
    }

    // Hover crosshair
    if (state.chartHoverIdx >= 0 && state.chartHoverIdx < pts.length) {
      const i = state.chartHoverIdx;
      const x = xOf(i), y = yOf(vals[i]);
      ctx.strokeStyle = 'rgba(255,255,255,0.35)';
      ctx.lineWidth = 1;
      ctx.beginPath(); ctx.moveTo(x, padT); ctx.lineTo(x, padT + ph); ctx.stroke();
      ctx.beginPath(); ctx.arc(x, y, 4.5, 0, Math.PI * 2);
      ctx.fillStyle = meta.color; ctx.fill();
      ctx.strokeStyle = '#fff'; ctx.lineWidth = 1.5; ctx.stroke();
    }
  }

  function renderPerformance() {
    if (!state.snapshot) return;
    const sum = state.snapshot.summary;
    const h60 = state.snapshot.history_60s || [];
    const accent = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() || '#60cdff';

    $('pcCpuVal').textContent = `${sum.cpu_usage.toFixed(0)}%`;
    $('pcCpuSub').textContent = `${(sum.cpu_freq_mhz / 1000).toFixed(2)} ГГц • ${sum.cpu_physical_cores}C/${sum.cpu_logical_cores}T`;
    $('pcMemVal').textContent = `${sum.mem_percent.toFixed(0)}%`;
    $('pcMemSub').textContent = `${sum.mem_used_gb.toFixed(1)} / ${sum.mem_total_gb.toFixed(1)} ГБ`;
    const diskAct = h60.length ? h60[h60.length - 1].disk_active : 0;
    $('pcDiskVal').textContent = `${diskAct.toFixed(0)}%`;
    $('pcDiskSub').textContent = `Чт ${fmtBytesSpeed(sum.total_disk_read_bps)} / Зп ${fmtBytesSpeed(sum.total_disk_write_bps)}`;
    $('pcNetVal').textContent = fmtNetSpeed(sum.total_rx_bps + sum.total_tx_bps);
    $('pcNetSub').textContent = `↓ ${fmtNetSpeed(sum.total_rx_bps)} / ↑ ${fmtNetSpeed(sum.total_tx_bps)}`;
    $('pcGpuVal').textContent = sum.gpu.available ? `${sum.gpu.utilization_percent.toFixed(0)}%` : '—';
    $('pcGpuSub').textContent = sum.gpu.available ? `${sum.gpu.temperature_c != null ? sum.gpu.temperature_c.toFixed(0) + '°C • ' : ''}${(sum.gpu.mem_used_mb / 1024).toFixed(1)}/${(sum.gpu.mem_total_mb / 1024).toFixed(1)} ГБ` : 'Нет данных';

    drawSpark('sparkCpu', h60.map((p) => p.cpu), accent, 100);
    drawSpark('sparkMem', h60.map((p) => p.mem_percent), '#a78bfa', 100);
    drawSpark('sparkDisk', h60.map((p) => p.disk_active), '#34d399', 100);
    drawSpark('sparkNet', h60.map((p) => p.net_rx_mbps + p.net_tx_mbps), '#fbbf24', null);
    drawSpark('sparkGpu', h60.map((p) => p.gpu), '#fb7185', 100);

    const meta = metricMeta(state.perfMetric);
    $('perfTitle').textContent = meta.label;
    $('perfDeviceName').textContent =
      state.perfMetric === 'cpu' ? sum.cpu_brand :
      state.perfMetric === 'mem' ? `${sum.mem_total_gb.toFixed(1)} ГБ ОЗУ • Подкачка: ${sum.swap_used_gb.toFixed(1)}/${sum.swap_total_gb.toFixed(1)} ГБ` :
      state.perfMetric === 'gpu' ? (sum.gpu.available ? `${sum.gpu.name} (${sum.gpu.source})` : 'GPU не обнаружен') :
      state.perfMetric === 'disk' ? (sum.disks.map((d) => `${d.mount} (${d.kind})`).join(', ') || 'Диски') :
      (sum.networks.map((n) => n.name).join(', ') || 'Сеть');

    $('coreViewWrap').classList.toggle('hidden', state.perfMetric !== 'cpu');
    const showCores = state.perfMetric === 'cpu' && $('showCores').checked;
    $('coreGrid').classList.toggle('hidden', !showCores);
    if (showCores) {
      $('coreGrid').innerHTML = sum.cpu_per_core.map((v, i) =>
        `<div class="core-cell"><div class="core-top"><span>Ядро ${i}</span><span>${v.toFixed(0)}%</span></div><div class="core-bar"><div class="core-bar-fill" style="width:${Math.min(100, v)}%"></div></div></div>`
      ).join('');
    }

    const hist = state.perfHistory;
    if (hist && hist.points && hist.points.length) {
      const vals = hist.points.map((p) => pointValue(p, state.perfMetric));
      const sorted = vals.slice().sort((a, b) => a - b);
      const nowV = vals[vals.length - 1];
      const avgV = vals.reduce((a, b) => a + b, 0) / vals.length;
      const minV = sorted[0];
      const maxV = sorted[sorted.length - 1];
      const p95V = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95))];
      const maxIdx = vals.indexOf(maxV);
      const peakPt = hist.points[maxIdx];
      $('kpiNow').textContent = `${nowV.toFixed(1)}${meta.unit}`;
      $('kpiAvg').textContent = `${avgV.toFixed(1)}${meta.unit}`;
      $('kpiMin').textContent = `${minV.toFixed(1)}${meta.unit}`;
      $('kpiMax').textContent = `${maxV.toFixed(1)}${meta.unit}`;
      $('kpiMaxHint').textContent = peakPt ? `${fmtTime(peakPt.ts)} • ${state.perfMetric === 'mem' ? peakPt.top_mem_name : peakPt.top_cpu_name}` : '—';
      $('kpiP95').textContent = `${p95V.toFixed(1)}${meta.unit}`;
      $('chartPointsInfo').textContent = `${hist.points.length} точек • всего в базе ${hist.total_saved_points}`;
    }

    const tiles = [
      ['Частота ЦП', `${(sum.cpu_freq_mhz / 1000).toFixed(2)} ГГц`, `${sum.cpu_physical_cores} ядер / ${sum.cpu_logical_cores} потоков`],
      ['Память', `${sum.mem_used_gb.toFixed(1)} ГБ`, `Свободно: ${sum.mem_avail_gb.toFixed(1)} ГБ`],
      ['Процессы / потоки', `${sum.process_count}`, `Потоков: ${sum.total_threads}`],
      ['Время работы', fmtDuration(sum.uptime_sec), sum.host_name],
    ];
    if (state.perfMetric === 'gpu' && sum.gpu.available) {
      tiles[0] = ['VRAM', `${sum.gpu.mem_used_mb.toFixed(0)} МБ`, `из ${sum.gpu.mem_total_mb.toFixed(0)} МБ`];
      tiles[1] = ['Температура', sum.gpu.temperature_c != null ? `${sum.gpu.temperature_c.toFixed(0)} °C` : '—', sum.gpu.power_w != null ? `${sum.gpu.power_w.toFixed(1)} Вт` : ''];
      tiles[2] = ['Частота ядра', sum.gpu.clock_mhz ? `${sum.gpu.clock_mhz} МГц` : '—', sum.gpu.source];
    }
    $('perfStatsGrid').innerHTML = tiles.map(([l, v, s]) =>
      `<div class="stat-tile"><div class="stat-tile-label">${esc(l)}</div><div class="stat-tile-val">${esc(v)}</div><div class="stat-tile-sub">${esc(s)}</div></div>`
    ).join('');

    const rangeNames = { '60s': '60 сек', '15m': '15 минут', '1h': '1 час', '6h': '6 часов', '24h': '24 часа' };
    $('chartRangeLabel').textContent = `График за ${rangeNames[state.perfRange] || state.perfRange} • наведите курсор для деталей`;
    renderMainChart();
  }

  // --- Analytics & History ---
  function renderAnalytics() {
    const data = state.analyticsData;
    if (!data) return;
    $('analyticsSubtitle').textContent = `Период: ${data.range} • Отслежено: ${fmtDuration(data.tracked_seconds)} • Выборок: ${data.total_samples}`;

    const allItems = data.items || [];
    $('insightsGrid').innerHTML = (data.insights || []).map((ins) => {
      const m = allItems.find((i) => i.name === ins.app_name);
      return `<div class="insight-card kind-${esc(ins.kind)}">
        <div class="insight-title">${esc(ins.title)}</div>
        <div class="insight-main">
          <span class="insight-app proc-name-cell">${procIconHtml(ins.app_name, m?.category || 'app', m?.exe_path || '')}<span>${esc(ins.app_name)}</span></span>
          <span class="insight-val">${esc(ins.value)}</span>
        </div>
        <div class="insight-detail">${esc(ins.detail)}</div>
      </div>`;
    }).join('');

    const items = (data.items || []).filter((i) => !state.search || matchesSearch(i.name));
    const topCpu = items.slice().sort((a, b) => b.avg_cpu - a.avg_cpu).slice(0, 8);
    const maxCpu = Math.max(1, ...topCpu.map((x) => Math.max(x.peak_cpu, x.avg_cpu)));
    $('cpuBars').innerHTML = topCpu.map((x) =>
      `<div class="bar-row">
        <div class="bar-label-line"><span class="bar-name proc-name-cell">${procIconHtml(x.name, x.category, x.exe_path)}<span>${esc(x.name)}</span></span><span class="bar-nums">${x.avg_cpu.toFixed(1)}% / ${x.peak_cpu.toFixed(1)}%</span></div>
        <div class="bar-track"><div class="bar-peak" style="width:${(x.peak_cpu / maxCpu) * 100}%"></div><div class="bar-avg" style="width:${(x.avg_cpu / maxCpu) * 100}%"></div></div>
      </div>`
    ).join('');

    const topMem = items.slice().sort((a, b) => b.avg_mem_mb - a.avg_mem_mb).slice(0, 8);
    const maxMem = Math.max(1, ...topMem.map((x) => Math.max(x.peak_mem_mb, x.avg_mem_mb)));
    $('memBars').innerHTML = topMem.map((x) =>
      `<div class="bar-row">
        <div class="bar-label-line"><span class="bar-name proc-name-cell">${procIconHtml(x.name, x.category, x.exe_path)}<span>${esc(x.name)}</span></span><span class="bar-nums">${fmtMem(x.avg_mem_mb)} / ${fmtMem(x.peak_mem_mb)}</span></div>
        <div class="bar-track"><div class="bar-peak bar-peak-mem" style="width:${(x.peak_mem_mb / maxMem) * 100}%"></div><div class="bar-avg bar-avg-mem" style="width:${(x.avg_mem_mb / maxMem) * 100}%"></div></div>
      </div>`
    ).join('');

    const dir = state.analyticsAsc ? 1 : -1;
    const sk = state.analyticsSort;
    const aGet = (x) => ({ name: x.name.toLowerCase(), score: x.load_score, avg_cpu: x.avg_cpu, peak_cpu: x.peak_cpu, cur_cpu: x.current_cpu, avg_mem: x.avg_mem_mb, peak_mem: x.peak_mem_mb, disk: x.disk_total_mb, growth: x.mem_growth_mb, instances: x.instances }[sk] ?? x.load_score);
    const sorted = items.slice().sort((a, b) => {
      const av = aGet(a), bv = aGet(b);
      return (typeof av === 'string' ? av.localeCompare(bv) : av - bv) * dir;
    });
    $('analyticsTbody').innerHTML = sorted.map((x) =>
      `<tr>
        <td><div class="proc-name-cell">${procIconHtml(x.name, x.category, x.exe_path)}<span>${esc(x.name)}</span></div></td>
        <td class="col-num"><strong>${x.load_score.toFixed(1)}</strong></td>
        <td class="col-num">${x.avg_cpu.toFixed(1)}%</td>
        <td class="col-num">${x.peak_cpu.toFixed(1)}%</td>
        <td class="col-num">${x.current_cpu.toFixed(1)}%</td>
        <td class="col-num">${fmtMem(x.avg_mem_mb)}</td>
        <td class="col-num">${fmtMem(x.peak_mem_mb)}</td>
        <td class="col-num">${x.disk_total_mb.toFixed(1)} МБ</td>
        <td class="col-num">${x.mem_growth_mb > 1 ? '+' + x.mem_growth_mb.toFixed(0) + ' МБ' : '—'}</td>
        <td class="col-num">${x.instances}</td>
      </tr>`
    ).join('');

    // Also populate App History tab
    $('historyTbody').innerHTML = items.map((x) =>
      `<tr>
        <td><div class="proc-name-cell">${procIconHtml(x.name, x.category, x.exe_path)}<span>${esc(x.name)}</span></div></td>
        <td class="col-num">${fmtDuration(x.cpu_time_sec)}</td>
        <td class="col-num">${x.avg_cpu.toFixed(1)}%</td>
        <td class="col-num">${x.peak_cpu.toFixed(1)}%</td>
        <td class="col-num">${fmtMem(x.avg_mem_mb)}</td>
        <td class="col-num">${fmtMem(x.peak_mem_mb)}</td>
        <td class="col-num">${x.disk_total_mb.toFixed(1)} МБ</td>
        <td class="col-num">${fmtDuration(x.active_seconds)}</td>
      </tr>`
    ).join('');
  }

  function renderStartup() {
    const rows = state.startup.filter((s) => !state.search || matchesSearch(s.name) || matchesSearch(s.command) || matchesSearch(s.exe_path));
    $('startupTbody').innerHTML = rows.map((s) =>
      `<tr>
        <td><div class="proc-name-cell">${procIconHtml(s.name, 'app', s.exe_path)}<strong>${esc(s.name)}</strong></div></td>
        <td><span class="status-pill ${s.enabled ? 'pill-run' : 'pill-stop'}">${s.enabled ? 'Включено' : 'Отключено'}</span></td>
        <td><span class="status-pill ${s.impact === 'Высокое' ? 'pill-high' : s.impact === 'Среднее' ? 'pill-warn' : 'pill-stop'}">${esc(s.impact)}</span></td>
        <td class="startup-cell-wrap">
          <div>${esc(s.location)}</div>
          <div style="margin-top:4px;">
            <button class="tbl-btn" data-copy-text="${esc(s.location)}">Копировать</button>
          </div>
        </td>
        <td class="startup-cell-wrap">
          <div>${esc(s.command)}</div>
          <div style="margin-top:4px;display:flex;gap:4px;flex-wrap:wrap;">
            <button class="tbl-btn" data-copy-text="${esc(s.command)}">Копировать команду</button>
            ${s.exe_path ? `<button class="tbl-btn" data-copy-text="${esc(s.exe_path)}">Копировать путь</button>` : ''}
          </div>
        </td>
        <td class="col-num" style="white-space:nowrap;">
          <button class="tbl-btn" data-startup-id="${esc(s.id)}" data-enable="${s.enabled ? 0 : 1}">${s.enabled ? 'Отключить' : 'Включить'}</button>
          <button class="tbl-btn tbl-btn-danger" data-startup-del="${esc(s.id)}" data-startup-name="${esc(s.name)}">Удалить</button>
        </td>
      </tr>`
    ).join('');
  }

  function renderUsers() {
    if (!state.snapshot) return;
    const map = new Map();
    for (const p of state.snapshot.processes) {
      const u = p.user || 'Система';
      if (!map.has(u)) map.set(u, { user: u, count: 0, cpu: 0, mem: 0 });
      const g = map.get(u);
      g.count++; g.cpu += p.cpu_percent; g.mem += p.mem_mb;
    }
    const list = Array.from(map.values()).sort((a, b) => b.mem - a.mem);
    $('usersContainer').innerHTML = list.map((u) =>
      `<div class="user-card"><div class="user-head">
        <span class="user-name">${SVG_USER}${esc(u.user)}</span>
        <div class="user-stats"><span>Процессов: <strong>${u.count}</strong></span><span>ЦП: <strong>${u.cpu.toFixed(1)}%</strong></span><span>ОЗУ: <strong>${fmtMem(u.mem)}</strong></span></div>
      </div></div>`
    ).join('');
  }

  function renderServices() {
    const rows = state.services.filter((s) => {
      if (state.svcFilter === 'running' && s.status !== 'Выполняется') return false;
      if (state.svcFilter === 'stopped' && s.status === 'Выполняется') return false;
      if (state.search && !matchesSearch(s.name) && !matchesSearch(s.display_name)) return false;
      return true;
    });
    $('svcSubtitle').textContent = `Системные службы Windows (SCM) • показано ${rows.length} из ${state.services.length}`;
    $('servicesTbody').innerHTML = rows.map((s) => {
      const running = s.status === 'Выполняется';
      return `<tr>
        <td>${esc(s.display_name)}</td>
        <td>${esc(s.name)}</td>
        <td class="col-num">${s.pid || '—'}</td>
        <td><span class="status-pill ${running ? 'pill-run' : 'pill-stop'}">${esc(s.status)}</span></td>
        <td>${esc(s.start_type)}</td>
        <td class="col-num">
          ${running
            ? `<button class="tbl-btn" data-svc="${esc(s.name)}" data-svc-act="stop">Стоп</button><button class="tbl-btn" data-svc="${esc(s.name)}" data-svc-act="restart">Рестарт</button>`
            : `<button class="tbl-btn" data-svc="${esc(s.name)}" data-svc-act="start">Запуск</button>`}
        </td>
      </tr>`;
    }).join('');
  }

  function renderDetails() {
    if (!state.snapshot) return;
    const filtered = state.snapshot.processes.filter((p) => !state.search || matchesSearch(p.name) || matchesSearch(p.pid) || matchesSearch(p.cmd));
    const dir = state.detailsAsc ? 1 : -1;
    const sk = state.detailsSort;
    const dGet = (p) => ({ name: p.name.toLowerCase(), pid: p.pid, status: p.status, user: p.user, cpu: p.cpu_percent, mem: p.mem_mb, vmem: p.virtual_mem_mb, priority: p.priority, threads: p.threads }[sk] ?? p.cpu_percent);
    filtered.sort((a, b) => {
      const av = dGet(a), bv = dGet(b);
      return (typeof av === 'string' ? av.localeCompare(bv) : av - bv) * dir;
    });
    $('detailsTbody').innerHTML = filtered.map((p) =>
      `<tr class="${state.selectedPid === p.pid ? 'selected' : ''}" data-pid="${p.pid}" data-name="${esc(p.name)}" data-path="${esc(p.exe_path)}" data-susp="${p.is_suspended ? 1 : 0}" data-eco="${p.is_eco ? 1 : 0}">
        <td><div class="proc-name-cell">${procIconHtml(p.name, p.category, p.exe_path)}<span>${esc(p.name)}</span></div></td>
        <td class="col-num">${p.pid}</td>
        <td>${statusPill(p.status)}</td>
        <td>${esc(p.user)}</td>
        <td class="col-num">${p.cpu_percent.toFixed(1)}%</td>
        <td class="col-num">${fmtMem(p.mem_mb)}</td>
        <td class="col-num">${fmtMem(p.virtual_mem_mb)}</td>
        <td>${esc(p.priority)}</td>
        <td class="col-num">${p.threads}</td>
        <td title="${esc(p.cmd)}">${esc(p.cmd || p.exe_path || '—')}</td>
      </tr>`
    ).join('');
  }

  function renderStatusAndHud() {
    if (!state.snapshot) return;
    const sum = state.snapshot.summary;
    $('stCpu').textContent = `ЦП: ${sum.cpu_usage.toFixed(1)}%`;
    $('stRam').textContent = `ОЗУ: ${sum.mem_percent.toFixed(0)}% (${sum.mem_used_gb.toFixed(1)} ГБ)`;
    $('stGpu').textContent = sum.gpu.available ? `ГП: ${sum.gpu.utilization_percent.toFixed(0)}%` : 'ГП: —';
    $('stNet').textContent = `Сеть: ${fmtNetSpeed(sum.total_rx_bps + sum.total_tx_bps)}`;
    $('stProcs').textContent = `Процессов: ${sum.process_count}`;
    $('stHistory').textContent = `История: ${sum.history_points_count} точек`;
    $('stSelf').textContent = `RS: ${sum.self_cpu.toFixed(1)}% • ${sum.self_mem_mb.toFixed(0)} МБ`;
    $('aboutSysLine').textContent = `${sum.os_name} • ${sum.cpu_brand} • ${sum.gpu.name}`;
    $('adminBadge').classList.toggle('hidden', !!sum.is_admin);
    $('adminOkBadge').classList.toggle('hidden', !sum.is_admin);

    // Compact HUD
    if (state.settings.compact_mode) {
      $('hudCpu').textContent = `${sum.cpu_usage.toFixed(0)}%`;
      $('hudRam').textContent = `${sum.mem_percent.toFixed(0)}%`;
      $('hudGpu').textContent = sum.gpu.available ? `${sum.gpu.utilization_percent.toFixed(0)}%` : '—';
      $('hudNet').textContent = fmtNetSpeed(sum.total_rx_bps + sum.total_tx_bps).replace(' Мбит/с', 'М').replace(' Кбит/с', 'К');
      $('hudTopProc').textContent = `Топ: ${sum.top_cpu_name} (${sum.top_cpu_val.toFixed(1)}%)`;
      $('hudTemp').textContent = sum.gpu.temperature_c != null ? `${sum.gpu.temperature_c.toFixed(0)}°C` : '';
      const accent = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() || '#60cdff';
      drawSpark('hudSpark', (state.snapshot.history_60s || []).map((p) => p.cpu), accent, 100);
    }
  }

  // --- Data Polling ---
  async function refreshLive() {
    try {
      const snap = await ipc('get_snapshot');
      if (!snap) return;
      state.snapshot = snap;
      renderStatusAndHud();
      if (state.tab === 'processes') renderProcesses();
      else if (state.tab === 'performance') renderPerformance();
      else if (state.tab === 'users') renderUsers();
      else if (state.tab === 'details') renderDetails();

      state.auxTick++;
      if (state.tab === 'performance' && state.auxTick % 2 === 0) await loadHistory();
      if ((state.tab === 'analytics' || state.tab === 'history') && state.auxTick % 3 === 0) await loadAnalytics();
    } catch (_) {}
  }

  async function loadHistory() {
    try {
      state.perfHistory = await ipc('get_history', { range: state.perfRange });
      if (state.tab === 'performance') renderPerformance();
    } catch (_) {}
  }

  async function loadAnalytics() {
    try {
      state.analyticsData = await ipc('get_analytics', { range: state.analyticsRange });
      if (state.tab === 'analytics' || state.tab === 'history') renderAnalytics();
    } catch (_) {}
  }

  async function loadStartup() {
    try {
      state.startup = (await ipc('get_startup')) || [];
      renderStartup();
    } catch (_) {}
  }

  async function loadServices() {
    try {
      state.services = (await ipc('get_services')) || [];
      renderServices();
    } catch (_) {}
  }

  async function switchTab(tab) {
    state.tab = tab;
    document.querySelectorAll('.nav-item').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
    document.querySelectorAll('.tab-view').forEach((s) => s.classList.toggle('active', s.id === `tab-${tab}`));
    hideContextMenu();
    if (tab === 'processes') renderProcesses();
    if (tab === 'performance') { await loadHistory(); renderPerformance(); }
    if (tab === 'analytics' || tab === 'history') { await loadAnalytics(); }
    if (tab === 'startup') await loadStartup();
    if (tab === 'services') await loadServices();
    if (tab === 'users') renderUsers();
    if (tab === 'details') renderDetails();
  }

  async function updateSettings(patch) {
    const next = Object.assign({}, state.settings, patch);
    try {
      const saved = await ipc('update_settings', next);
      applySettingsUI(saved);
    } catch (e) { toast('Ошибка сохранения настроек', 'err'); }
  }

  // --- Context Menu ---
  function hideContextMenu() {
    $('contextMenu').classList.add('hidden');
  }

  function showContextMenu(e, tr) {
    e.preventDefault();
    selectRow(tr);
    const menu = $('contextMenu');
    const prioMap = {
      'Реального времени': 'realtime',
      'Высокий': 'high',
      'Выше среднего': 'above_normal',
      'Обычный': 'normal',
      'Ниже среднего': 'below_normal',
      'Низкий': 'idle',
    };
    const procObj = state.snapshot?.processes?.find((p) => p.pid === state.selectedPid);
    const curPrioLevel = procObj ? prioMap[procObj.priority] : null;
    $('ctxSuspendBtn').textContent = state.selectedSuspended ? 'Возобновить процесс' : 'Приостановить процесс';
    $('ctxSuspendBtn').classList.toggle('ctx-active', !!state.selectedSuspended);
    $('ctxEcoBtn').textContent = state.selectedEco ? 'Режим эффективности (включён)' : 'Режим эффективности (EcoQoS)';
    $('ctxEcoBtn').classList.toggle('ctx-active', !!state.selectedEco);
    menu.querySelectorAll('.ctx-submenu button[data-level]').forEach((b) => {
      b.classList.toggle('ctx-active', !!curPrioLevel && b.dataset.level === curPrioLevel);
    });
    menu.classList.remove('hidden');
    const mw = menu.offsetWidth || 225, mh = menu.offsetHeight || 280;
    const x = Math.min(e.clientX, window.innerWidth - mw - 6);
    const y = Math.min(e.clientY, window.innerHeight - mh - 6);
    menu.style.left = `${x}px`;
    menu.style.top = `${y}px`;
  }

  function selectRow(tr) {
    if (!tr || !tr.dataset.pid) return;
    state.selectedPid = Number(tr.dataset.pid);
    state.selectedName = tr.dataset.name || '';
    state.selectedPath = tr.dataset.path || '';
    state.selectedSuspended = tr.dataset.susp === '1';
    state.selectedEco = tr.dataset.eco === '1';
    document.querySelectorAll('tbody tr.selected').forEach((r) => r.classList.remove('selected'));
    tr.classList.add('selected');
    updateEndTaskButtons();
  }

  async function handleAction(action, level) {
    hideContextMenu();
    const pid = state.selectedPid;
    if (!pid) return;
    let res = null;
    if (action === 'kill') res = await ipc('kill_process', { pid });
    else if (action === 'kill_tree') res = await ipc('kill_tree', { pid });
    else if (action === 'suspend') res = await ipc('suspend_process', { pid, suspend: !state.selectedSuspended });
    else if (action === 'eco') res = await ipc('set_eco', { pid, enable: !state.selectedEco });
    else if (action === 'prio') res = await ipc('set_priority', { pid, level });
    else if (action === 'open_loc') res = await ipc('open_location', { path: state.selectedPath });
    else if (action === 'props') res = await ipc('open_properties', { path: state.selectedPath });
    else if (action === 'search_web') res = await ipc('search_web', { name: state.selectedName });
    else if (action === 'copy_pid') { navigator.clipboard?.writeText(String(pid)); toast(`PID ${pid} скопирован`, 'ok'); return; }
    else if (action === 'copy_path') { navigator.clipboard?.writeText(state.selectedPath || ''); toast('Путь скопирован', 'ok'); return; }
    if (res) {
      toast(res.message, res.ok ? 'ok' : 'err');
      setTimeout(refreshLive, 250);
    }
  }

  // --- Events ---
  function bindEvents() {
    document.querySelectorAll('.nav-item').forEach((b) => b.addEventListener('click', () => switchTab(b.dataset.tab)));

    const sb = $('sidebar');
    if (localStorage.getItem('rtm_sb_collapsed') === '1') sb.classList.add('collapsed');
    $('sidebarToggleBtn').addEventListener('click', () => {
      sb.classList.toggle('collapsed');
      localStorage.setItem('rtm_sb_collapsed', sb.classList.contains('collapsed') ? '1' : '0');
      if (state.tab === 'performance') setTimeout(renderPerformance, 180);
    });

    $('globalSearch').addEventListener('input', (e) => {
      state.search = e.target.value.trim().toLowerCase();
      $('clearSearchBtn').classList.toggle('hidden', !state.search);
      if (state.tab === 'processes') renderProcesses();
      if (state.tab === 'analytics') renderAnalytics();
      if (state.tab === 'startup') renderStartup();
      if (state.tab === 'services') renderServices();
      if (state.tab === 'details') renderDetails();
    });
    $('clearSearchBtn').addEventListener('click', () => {
      $('globalSearch').value = '';
      state.search = '';
      $('clearSearchBtn').classList.add('hidden');
      $('globalSearch').dispatchEvent(new Event('input'));
    });

    $('pauseBtn').addEventListener('click', () => updateSettings({ paused: !state.settings.paused }));
    $('hudPauseBtn').addEventListener('click', () => updateSettings({ paused: !state.settings.paused }));
    $('pinBtn').addEventListener('click', () => updateSettings({ always_on_top: !state.settings.always_on_top }));
    $('themeBtn').addEventListener('click', () => updateSettings({ theme: state.settings.theme === 'dark' ? 'light' : 'dark' }));
    $('compactBtn').addEventListener('click', () => ipc('toggle_compact', { compact: true }).then(() => applySettingsUI(Object.assign({}, state.settings, { compact_mode: true }))));
    $('hudExpandBtn').addEventListener('click', () => ipc('toggle_compact', { compact: false }).then(() => applySettingsUI(Object.assign({}, state.settings, { compact_mode: false }))));
    $('elevateBtn').addEventListener('click', () => ipc('relaunch_admin').then((r) => toast(r.message, r.ok ? 'ok' : 'err')));
    $('setElevateBtn').addEventListener('click', () => ipc('relaunch_admin').then((r) => toast(r.message, r.ok ? 'ok' : 'err')));

    $('groupByName').addEventListener('change', (e) => { state.groupByName = e.target.checked; renderProcesses(); });
    $('endTaskBtn').addEventListener('click', () => handleAction('kill'));
    $('detailsEndTaskBtn').addEventListener('click', () => handleAction('kill'));

    document.querySelectorAll('#procFilterSeg .seg-btn').forEach((b) => b.addEventListener('click', () => {
      document.querySelectorAll('#procFilterSeg .seg-btn').forEach((x) => x.classList.remove('active'));
      b.classList.add('active');
      state.procFilter = b.dataset.filter;
      renderProcesses();
    }));

    document.querySelectorAll('#procTable th[data-sort]').forEach((th) => th.addEventListener('click', () => {
      const k = th.dataset.sort;
      if (state.procSort === k) state.procAsc = !state.procAsc; else { state.procSort = k; state.procAsc = k === 'name'; }
      document.querySelectorAll('#procTable th').forEach((x) => x.classList.remove('sorted-asc', 'sorted-desc'));
      th.classList.add(state.procAsc ? 'sorted-asc' : 'sorted-desc');
      renderProcesses();
    }));

    document.querySelectorAll('#analyticsTable th[data-asort]').forEach((th) => th.addEventListener('click', () => {
      const k = th.dataset.asort;
      if (state.analyticsSort === k) state.analyticsAsc = !state.analyticsAsc; else { state.analyticsSort = k; state.analyticsAsc = k === 'name'; }
      document.querySelectorAll('#analyticsTable th').forEach((x) => x.classList.remove('sorted-asc', 'sorted-desc'));
      th.classList.add(state.analyticsAsc ? 'sorted-asc' : 'sorted-desc');
      renderAnalytics();
    }));

    document.querySelectorAll('#detailsTable th[data-dsort]').forEach((th) => th.addEventListener('click', () => {
      const k = th.dataset.dsort;
      if (state.detailsSort === k) state.detailsAsc = !state.detailsAsc; else { state.detailsSort = k; state.detailsAsc = k === 'name'; }
      renderDetails();
    }));

    ['procTbody', 'detailsTbody'].forEach((tid) => {
      $(tid).addEventListener('click', (e) => {
        const caret = e.target.closest('.group-caret');
        if (caret) {
          const g = caret.dataset.group;
          if (state.expandedGroups.has(g)) state.expandedGroups.delete(g); else state.expandedGroups.add(g);
          renderProcesses();
          return;
        }
        const tr = e.target.closest('tr[data-pid]');
        if (tr) selectRow(tr);
      });
      $(tid).addEventListener('contextmenu', (e) => {
        const tr = e.target.closest('tr[data-pid]');
        if (tr) showContextMenu(e, tr);
      });
    });

    $('contextMenu').addEventListener('click', (e) => {
      const btn = e.target.closest('button[data-action]');
      if (!btn || btn.dataset.action === 'noop') return;
      handleAction(btn.dataset.action, btn.dataset.level);
    });
    document.addEventListener('click', (e) => {
      if (!e.target.closest('#contextMenu')) hideContextMenu();
    });

    // Performance cards & range
    document.querySelectorAll('#perfSidebar .perf-card').forEach((b) => b.addEventListener('click', () => {
      document.querySelectorAll('#perfSidebar .perf-card').forEach((x) => x.classList.remove('active'));
      b.classList.add('active');
      state.perfMetric = b.dataset.metric;
      renderPerformance();
    }));
    document.querySelectorAll('#perfRangeSeg .seg-btn').forEach((b) => b.addEventListener('click', () => {
      document.querySelectorAll('#perfRangeSeg .seg-btn').forEach((x) => x.classList.remove('active'));
      b.classList.add('active');
      state.perfRange = b.dataset.range;
      loadHistory();
    }));
    ['showAvgLine', 'showP95Line', 'showCores'].forEach((id) => $(id).addEventListener('change', renderPerformance));

    // Chart hover tooltip
    $('perfMainChart').addEventListener('mousemove', (e) => {
      const pts = state.perfHistory?.points || [];
      if (pts.length < 2) return;
      const rect = e.target.getBoundingClientRect();
      const padL = 42, padR = 12;
      const pw = rect.width - padL - padR;
      const relX = Math.max(0, Math.min(pw, e.clientX - rect.left - padL));
      const idx = Math.round((relX / pw) * (pts.length - 1));
      state.chartHoverIdx = idx;
      const pt = pts[idx];
      const meta = metricMeta(state.perfMetric);
      const val = pointValue(pt, state.perfMetric);
      const tt = $('chartTooltip');
      tt.innerHTML = `<div class="tt-time">${fmtTime(pt.ts)}</div><div><strong>${val.toFixed(1)}${meta.unit}</strong></div><div class="tt-proc">Топ ЦП: ${esc(pt.top_cpu_name)} (${pt.top_cpu_val.toFixed(1)}%)<br>Топ ОЗУ: ${esc(pt.top_mem_name)} (${fmtMem(pt.top_mem_mb)})</div>`;
      tt.classList.remove('hidden');
      tt.style.left = `${Math.min(rect.width - 190, Math.max(8, e.clientX - rect.left + 12))}px`;
      tt.style.top = `${Math.max(8, e.clientY - rect.top - 10)}px`;
      renderMainChart();
    });
    $('perfMainChart').addEventListener('mouseleave', () => {
      state.chartHoverIdx = -1;
      $('chartTooltip').classList.add('hidden');
      renderMainChart();
    });

    // Analytics range
    document.querySelectorAll('#analyticsRangeSeg .seg-btn').forEach((b) => b.addEventListener('click', () => {
      document.querySelectorAll('#analyticsRangeSeg .seg-btn').forEach((x) => x.classList.remove('active'));
      b.classList.add('active');
      state.analyticsRange = b.dataset.range;
      loadAnalytics();
    }));

    $('exportReportBtn').addEventListener('click', () => ipc('export_report').then((r) => toast(r.message, r.ok ? 'ok' : 'err')));
    $('setExportBtn').addEventListener('click', () => ipc('export_report').then((r) => toast(r.message, r.ok ? 'ok' : 'err')));
    $('clearHistoryBtn').addEventListener('click', () => ipc('clear_history').then((r) => { toast(r.message, 'ok'); loadAnalytics(); }));
    $('setClearHistoryBtn').addEventListener('click', () => ipc('clear_history').then((r) => { toast(r.message, 'ok'); loadHistory(); loadAnalytics(); }));

    $('refreshStartupBtn').addEventListener('click', loadStartup);
    $('startupTbody').addEventListener('click', async (e) => {
      const copyBtn = e.target.closest('button[data-copy-text]');
      if (copyBtn) {
        navigator.clipboard?.writeText(copyBtn.dataset.copyText || '');
        toast('Скопировано в буфер обмена', 'ok');
        return;
      }
      const delBtn = e.target.closest('button[data-startup-del]');
      if (delBtn) {
        const res = await ipc('delete_startup', { id: delBtn.dataset.startupDel });
        toast(res.message, res.ok ? 'ok' : 'err');
        loadStartup();
        return;
      }
      const btn = e.target.closest('button[data-startup-id]');
      if (!btn) return;
      const res = await ipc('set_startup', { id: btn.dataset.startupId, enable: btn.dataset.enable === '1' });
      toast(res.message, res.ok ? 'ok' : 'err');
      loadStartup();
    });

    $('refreshServicesBtn').addEventListener('click', loadServices);
    document.querySelectorAll('#svcFilterSeg .seg-btn').forEach((b) => b.addEventListener('click', () => {
      document.querySelectorAll('#svcFilterSeg .seg-btn').forEach((x) => x.classList.remove('active'));
      b.classList.add('active');
      state.svcFilter = b.dataset.filter;
      renderServices();
    }));
    $('servicesTbody').addEventListener('click', async (e) => {
      const btn = e.target.closest('button[data-svc]');
      if (!btn) return;
      const res = await ipc('control_service', { name: btn.dataset.svc, action: btn.dataset.svcAct });
      toast(res.message, res.ok ? 'ok' : 'err');
      setTimeout(loadServices, 500);
    });

    // Settings
    $('setInterval').addEventListener('change', (e) => updateSettings({ interval_ms: Number(e.target.value) }));
    $('setRetention').addEventListener('change', (e) => updateSettings({ history_retention_hours: Number(e.target.value) }));
    $('setTheme').addEventListener('change', (e) => updateSettings({ theme: e.target.value }));
    $('setAlwaysOnTop').addEventListener('change', (e) => updateSettings({ always_on_top: e.target.checked }));
    document.querySelectorAll('#accentSwatches .swatch').forEach((sw) => sw.addEventListener('click', () => {
      updateSettings({ accent_color: sw.dataset.color });
    }));

    // Keyboard shortcuts
    document.addEventListener('keydown', (e) => {
      if (e.ctrlKey && e.key.toLowerCase() === 'f') { e.preventDefault(); $('globalSearch').focus(); $('globalSearch').select(); }
      else if (e.key === 'Escape') { hideContextMenu(); $('globalSearch').blur(); }
      else if (e.key === 'Delete' && document.activeElement.tagName !== 'INPUT' && state.selectedPid) { handleAction('kill'); }
      else if (e.key === ' ' && document.activeElement.tagName !== 'INPUT' && document.activeElement.tagName !== 'BUTTON') { e.preventDefault(); updateSettings({ paused: !state.settings.paused }); }
      else if (e.key === 'F5') { e.preventDefault(); refreshLive(); }
      else if (e.ctrlKey && e.key >= '1' && e.key <= '8') {
        e.preventDefault();
        const tabs = ['processes', 'performance', 'analytics', 'history', 'startup', 'users', 'services', 'details'];
        switchTab(tabs[Number(e.key) - 1]);
      }
    });

    window.addEventListener('resize', () => {
      if (state.tab === 'performance') renderPerformance();
    });
  }

  // --- UI Preferences Persistence ---
  function saveUiPrefs() {
    try {
      localStorage.setItem('rtm_ui_prefs', JSON.stringify({
        tab: state.tab,
        procFilter: state.procFilter,
        procSort: state.procSort,
        procAsc: state.procAsc,
        groupByName: state.groupByName,
        perfMetric: state.perfMetric,
        perfRange: state.perfRange,
        showAvgLine: $('showAvgLine').checked,
        showP95Line: $('showP95Line').checked,
        showCores: $('showCores').checked,
        analyticsRange: state.analyticsRange,
        analyticsSort: state.analyticsSort,
        analyticsAsc: state.analyticsAsc,
        svcFilter: state.svcFilter,
        detailsSort: state.detailsSort,
        detailsAsc: state.detailsAsc,
      }));
    } catch (_) {}
  }

  function loadUiPrefs() {
    try {
      const raw = localStorage.getItem('rtm_ui_prefs');
      if (!raw) return;
      const p = JSON.parse(raw);
      if (p.procFilter) state.procFilter = p.procFilter;
      if (p.procSort) state.procSort = p.procSort;
      if (typeof p.procAsc === 'boolean') state.procAsc = p.procAsc;
      if (typeof p.groupByName === 'boolean') state.groupByName = p.groupByName;
      if (p.perfMetric) state.perfMetric = p.perfMetric;
      if (p.perfRange) state.perfRange = p.perfRange;
      if (p.analyticsRange) state.analyticsRange = p.analyticsRange;
      if (p.analyticsSort) state.analyticsSort = p.analyticsSort;
      if (typeof p.analyticsAsc === 'boolean') state.analyticsAsc = p.analyticsAsc;
      if (p.svcFilter) state.svcFilter = p.svcFilter;
      if (p.detailsSort) state.detailsSort = p.detailsSort;
      if (typeof p.detailsAsc === 'boolean') state.detailsAsc = p.detailsAsc;
      if (typeof p.showAvgLine === 'boolean') $('showAvgLine').checked = p.showAvgLine;
      if (typeof p.showP95Line === 'boolean') $('showP95Line').checked = p.showP95Line;
      if (typeof p.showCores === 'boolean') $('showCores').checked = p.showCores;
      $('groupByName').checked = state.groupByName;

      // Sync active buttons and sort indicators
      document.querySelectorAll('#procFilterSeg .seg-btn').forEach((b) => b.classList.toggle('active', b.dataset.filter === state.procFilter));
      document.querySelectorAll('#procTable th').forEach((th) => {
        th.classList.remove('sorted-asc', 'sorted-desc');
        if (th.dataset.sort === state.procSort) th.classList.add(state.procAsc ? 'sorted-asc' : 'sorted-desc');
      });
      document.querySelectorAll('#perfSidebar .perf-card').forEach((b) => b.classList.toggle('active', b.dataset.metric === state.perfMetric));
      document.querySelectorAll('#perfRangeSeg .seg-btn').forEach((b) => b.classList.toggle('active', b.dataset.range === state.perfRange));
      document.querySelectorAll('#analyticsRangeSeg .seg-btn').forEach((b) => b.classList.toggle('active', b.dataset.range === state.analyticsRange));
      document.querySelectorAll('#analyticsTable th').forEach((th) => {
        th.classList.remove('sorted-asc', 'sorted-desc');
        if (th.dataset.asort === state.analyticsSort) th.classList.add(state.analyticsAsc ? 'sorted-asc' : 'sorted-desc');
      });
      document.querySelectorAll('#svcFilterSeg .seg-btn').forEach((b) => b.classList.toggle('active', b.dataset.filter === state.svcFilter));
      if (p.tab) switchTab(p.tab);
    } catch (_) {}
  }

  // --- Boot ---
  async function init() {
    bindEvents();
    loadUiPrefs();
    // Auto-save UI prefs whenever user interacts with controls
    document.addEventListener('click', () => setTimeout(saveUiPrefs, 30));
    document.addEventListener('change', () => setTimeout(saveUiPrefs, 30));
    try {
      const s = await ipc('get_settings');
      if (s) applySettingsUI(s);
    } catch (_) {}
    await refreshLive();
    setInterval(refreshLive, 1000);
  }

  init();
})();

  // --- Auto OS Language Detection (RU / EN) for Open-Source Release ---
  (() => {
    const sysLang = (navigator.language || 'en').toLowerCase();
    const pref = localStorage.getItem('rtm_lang') || 'auto';
    const lang = pref === 'auto' ? (sysLang.startsWith('ru') ? 'ru' : 'en') : pref;
    document.documentElement.lang = lang;
    if (lang === 'ru') return;

    const dict = {
      'Процессы': 'Processes',
      'Производительность': 'Performance',
      'Аналитика нагрузки': 'Load Analytics',
      'Аналитика средней нагрузки': 'Average Load Analytics',
      'Журнал приложений': 'App History',
      'Автозагрузка': 'Startup',
      'Пользователи': 'Users',
      'Службы': 'Services',
      'Подробности': 'Details',
      'Параметры': 'Settings',
      'Пауза': 'Pause',
      'Пуск': 'Resume',
      'Мини-режим': 'Mini HUD',
      'От админа': 'As Admin',
      'Администратор': 'Administrator',
      'Все': 'All',
      'Приложения': 'Apps',
      'Фоновые': 'Background',
      'Группировка': 'Group',
      'Снять задачу': 'End task',
      'Имя': 'Name',
      'Статус': 'Status',
      'ЦП': 'CPU',
      'Ср. ЦП': 'Avg CPU',
      'Память': 'Memory',
      'Ср. ОЗУ': 'Avg RAM',
      'Диск': 'Disk',
      'Потоки': 'Threads',
      'Сеть': 'Network',
      'ГП': 'GPU',
      '60 сек': '60 sec',
      '15 мин': '15 min',
      '1 час': '1 hour',
      '6 часов': '6 hours',
      '24 часа': '24 hours',
      'Сессия': 'Session',
      'Средняя': 'Average',
      'По ядрам': 'Per core',
      'Текущая': 'Current',
      'Среднее за период': 'Period Avg',
      'Минимум': 'Min',
      'Пик (причина)': 'Peak (top app)',
      '95-й перцентиль': '95th percentile',
      'Экспорт отчёта': 'Export report',
      'Сбросить журнал': 'Clear history',
      'Обновить': 'Refresh',
      'Выполняются': 'Running',
      'Остановлены': 'Stopped',
      'Название': 'Name',
      'Состояние': 'State',
      'Влияние': 'Impact',
      'Источник': 'Source',
      'Команда': 'Command',
      'Действие': 'Action',
      'Отображаемое имя': 'Display name',
      'Имя службы': 'Service name',
      'Тип запуска': 'Startup type',
      'Управление': 'Control',
      'Пользователь': 'User',
      'Приоритет': 'Priority',
      'Командная строка': 'Command line',
      'ОЗУ': 'RAM',
      'Вирт.': 'Virtual',
      'Программа': 'App',
      'Индекс нагрузки': 'Load score',
      'Ср. ЦП %': 'Avg CPU %',
      'Пик ЦП %': 'Peak CPU %',
      'Сейчас ЦП': 'Current CPU',
      'Пик ОЗУ': 'Peak RAM',
      'Диск (всего)': 'Disk (total)',
      'Рост ОЗУ': 'RAM growth',
      'Шт.': 'Count',
      'Время ЦП': 'CPU time',
      'Диск I/O': 'Disk I/O',
      'Очистить': 'Clear',
      'Экспорт': 'Export',
      'Перезапустить от админа': 'Relaunch as admin',
      'Rust • Быстрый': 'Rust • Fast',
    };

    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const nodes = [];
    let n;
    while ((n = walker.nextNode())) nodes.push(n);
    for (const node of nodes) {
      const t = node.nodeValue.trim();
      if (t && dict[t]) node.nodeValue = node.nodeValue.replace(t, dict[t]);
    }
    const search = document.getElementById('globalSearch');
    if (search) search.placeholder = 'Search process, service or PID (Ctrl+F)...';
  })();
