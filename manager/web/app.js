(() => {
  const tauri = window.__TAURI__;
  if (!tauri?.core?.invoke) {
    document.body.innerHTML = '<div style="padding:32px;color:#fecdd3;font-family:Segoe UI,sans-serif">Tauri IPC 不可用。请通过 Scrcpy Manager 桌面应用启动。</div>';
    return;
  }

  const invoke = tauri.core.invoke;
  const state = {
    status: null,
    logs: [],
    settingsDirty: false,
    busy: false,
    toastTimer: 0,
    renderKey: '',
  };

  const el = (id) => document.getElementById(id);
  const escapeHtml = (value) => String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#039;');
  const dash = (value) => value === null || value === undefined || value === '' ? '—' : escapeHtml(value);
  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // Lucide static icons (ISC License): smartphone, wifi, cpu, activity, trash-2.
  const icons = {
    phone: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect width="14" height="20" x="5" y="2" rx="2"/><path d="M12 18h.01"/></svg>',
    network: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 20h.01"/><path d="M2 8.82a15 15 0 0 1 20 0"/><path d="M5 12.859a10 10 0 0 1 14 0"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/></svg>',
    engine: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect width="16" height="16" x="4" y="4" rx="2"/><rect width="6" height="6" x="9" y="9" rx="1"/><path d="M15 2v2M15 20v2M2 15h2M2 9h2M20 15h2M20 9h2M9 2v2M9 20v2"/></svg>',
    activity: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2"/></svg>',
    trash: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><path d="M10 11v6M14 11v6"/></svg>',
  };
  function sectionHead(_number, icon, title, subtitle, tag = '') {
    return `<div class="section-head"><div class="section-title-wrap"><div class="section-icon">${icon}</div><div><h2 class="section-title">${escapeHtml(title)}</h2><p class="section-subtitle">${escapeHtml(subtitle)}</p></div></div>${tag}</div>`;
  }

  function showToast(message, kind = '') {
    const toast = el('toast');
    toast.textContent = message;
    toast.className = `toast show ${kind}`;
    clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => { toast.className = 'toast'; }, 3000);
  }

  function statusLabel(status) {
    const runtime = status.supervisor?.status || {};
    const phone = status.phone;
    if (!status.supervisor?.running) return { tone: 'danger', text: '守护程序未运行' };
    if (runtime.paused) return { tone: 'warn', text: '自动控制已暂停' };
    if (!phone) return { tone: 'muted', text: '等待手机上线' };
    if (!phone.networkTrusted) return { tone: 'warn', text: '当前网络未信任' };
    if (runtime.scrcpy_pid) return { tone: 'good', text: '手机已连接，链路就绪' };
    return { tone: 'warn', text: '手机在线，等待 Scrcpy' };
  }

  function renderTop(status) {
    const runtime = status.supervisor?.status || {};
    const supervisorPill = el('supervisor-pill');
    supervisorPill.textContent = status.supervisor?.running ? (runtime.paused ? '守护程序在线 · 已暂停' : '守护程序在线') : '守护程序离线';
    supervisorPill.className = `pill ${status.supervisor?.running ? (runtime.paused ? 'pill-warn' : 'pill-good') : 'pill-danger'}`;

    const scrcpyPill = el('scrcpy-pill');
    const running = Boolean(runtime.scrcpy_pid) && status.supervisor?.running;
    scrcpyPill.textContent = running ? `Scrcpy 运行中 · ${runtime.scrcpy_pid}` : 'Scrcpy 未运行';
    scrcpyPill.className = `pill ${running ? 'pill-good' : 'pill-muted'}`;
  }

  function renderHero(status) {
    const runtime = status.supervisor?.status || {};
    const phone = status.phone;
    const summary = statusLabel(status);
    const tone = summary.tone === 'good' ? 'tag-good' : summary.tone === 'warn' || summary.tone === 'danger' ? 'tag-warn' : '';
    const deviceName = phone ? `${phone.manufacturer} ${phone.model}`.trim() : status.config.deviceSerial ? '已绑定手机离线' : '尚未绑定手机';
    const networkName = phone?.wifiSsid || runtime.ssid || '等待网络';
    const networkDetail = phone?.wifiIp || runtime.subnet || '没有可用的 Wi‑Fi 状态';
    const session = runtime.paused ? '自动控制已暂停' : runningText(status);
    const daemon = status.supervisor?.running ? `PID ${runtime.supervisor_pid || '—'} · 本地守护程序在线` : '守护程序未运行';
    el('hero').innerHTML = `
      <div class="view-heading">
        <div><h2>概览</h2><p>查看手机、可信网络和 Scrcpy 会话的当前状态。</p></div>
        <span class="tag ${tone}">${escapeHtml(summary.text)}</span>
      </div>
      <div class="overview-list">
        <div class="overview-row">
          <div class="overview-row-icon">${icons.phone}</div>
          <div class="overview-row-copy"><span class="overview-row-label">配对手机</span><strong class="overview-row-value">${escapeHtml(deviceName)}</strong><span class="overview-row-detail">${phone ? `HW ${escapeHtml(phone.hardwareSerial)} · Android ${escapeHtml(phone.android)} · 电量 ${phone.battery ?? '—'}%` : '等待已绑定设备'}</span></div>
          <span class="tag ${phone?.connected === false ? 'tag-warn' : phone ? 'tag-good' : ''}">${phone ? '在线' : '离线'}</span>
        </div>
        <div class="overview-row">
          <div class="overview-row-icon">${icons.network}</div>
          <div class="overview-row-copy"><span class="overview-row-label">可信网络</span><strong class="overview-row-value">${escapeHtml(networkName)}</strong><span class="overview-row-detail">${escapeHtml(networkDetail)}</span></div>
          <span class="tag ${phone?.networkTrusted ? 'tag-good' : 'tag-warn'}">${phone?.networkTrusted ? '可信' : '未确认'}</span>
        </div>
        <div class="overview-row">
          <div class="overview-row-icon">${icons.engine}</div>
          <div class="overview-row-copy"><span class="overview-row-label">Scrcpy 会话</span><strong class="overview-row-value">${escapeHtml(session)}</strong><span class="overview-row-detail">${runtime.scrcpy_pid ? `官方 Scrcpy ${escapeHtml(status.core.version)} · PID ${runtime.scrcpy_pid}` : `官方 Scrcpy ${escapeHtml(status.core.version)} 正在待机`}</span></div>
          <span class="tag ${runtime.scrcpy_pid ? 'tag-good' : ''}">${runtime.scrcpy_pid ? '运行中' : '待机'}</span>
        </div>
        <div class="overview-row">
          <div class="overview-row-icon">${icons.activity}</div>
          <div class="overview-row-copy"><span class="overview-row-label">本地守护程序</span><strong class="overview-row-value">${status.supervisor?.running ? '自动连接服务正常' : '自动连接服务离线'}</strong><span class="overview-row-detail">${escapeHtml(daemon)} · ${escapeHtml(status.core.sourcePath)} ${escapeHtml(status.core.version)}</span></div>
          <span class="tag ${status.supervisor?.running ? 'tag-good' : 'tag-warn'}">${status.supervisor?.running ? '在线' : '离线'}</span>
        </div>
      </div>
      <div class="overview-actions">
        <button class="btn btn-primary" data-view-target="phone">管理手机</button>
        <button class="btn" data-view-target="network">查看网络</button>
        <button class="btn" data-view-target="engine">引擎设置</button>
        ${runtime.paused ? '<button class="btn" data-supervisor="resume">恢复自动控制</button>' : '<button class="btn" data-supervisor="pause">暂停自动控制</button>'}
        <button class="btn" data-supervisor="restart">重启 Scrcpy</button>
      </div>`;
  }
  function runningText(status) {
    const pid = status.supervisor?.status?.scrcpy_pid;
    return pid ? `运行中 · PID ${pid}` : '待机';
  }

  function renderPhone(status) {
    const phone = status.phone;
    const runtime = status.supervisor?.status || {};
    const configuredSerial = status.config.deviceSerial;
    const phoneTag = !status.supervisor?.running
      ? '<span class="tag tag-warn">服务离线</span>'
      : runtime.paused
        ? '<span class="tag tag-warn">已暂停</span>'
        : runtime.scrcpy_pid
          ? '<span class="tag tag-good">已接入</span>'
          : '<span class="tag">待机</span>';

    let body = '';
    if (!phone) {
      body = `
        <div class="empty-state">
          <strong>${configuredSerial ? `等待 ${escapeHtml(configuredSerial)} 上线` : '尚未绑定手机'}</strong>
          ${configuredSerial ? '保持手机处于已授权且可发现的受信任网络上。' : '手机上线并完成 ADB 配对后，会显示在这里。'}
        </div>`;
      if (configuredSerial) {
        body += `<div class="action-row" style="margin-top:14px"><button class="btn btn-danger btn-small" data-action="unbind-phone">取消本地绑定</button><button class="btn btn-small" data-supervisor="reconnect">尝试重连</button></div>`;
      }
    } else {
      const boundLabel = phone.bound ? '<span class="tag tag-good">已绑定</span>' : '<span class="tag tag-warn">未绑定</span>';
      const trustedLabel = phone.networkTrusted ? '<span class="tag tag-good">网络可信</span>' : '<span class="tag tag-warn">网络未信任</span>';
      const battery = phone.battery === null || phone.battery === undefined ? '—' : `${phone.battery}%`;
      const transport = String(phone.adbSerial || '').includes(':') ? '局域网 ADB' : 'Android 17 ADB Wi‑Fi';
      body = `
        <div class="device-headline">
          <div class="device-avatar"></div>
          <div class="device-main">
            <p class="device-name">${escapeHtml(phone.manufacturer)} ${escapeHtml(phone.model)}</p>
            <div class="device-serial">HW ${escapeHtml(phone.hardwareSerial)} · ${escapeHtml(phone.adbSerial)}</div>
          </div>
          <div class="device-state">${boundLabel}${trustedLabel}${phoneTag}</div>
        </div>
        <div class="info-grid">
          <div class="info-item"><span>Android</span><strong>${dash(phone.android)}</strong></div>
          <div class="info-item"><span>电池</span><strong>${escapeHtml(battery)}</strong></div>
          <div class="info-item"><span>当前 IP</span><strong>${dash(phone.wifiIp)}</strong></div>
          <div class="info-item"><span>传输通道</span><strong>${escapeHtml(transport)}</strong></div>
        </div>
        <div class="action-row">
          ${phone.bound
            ? `<button class="btn btn-primary btn-small" data-supervisor="restart">重启 Scrcpy</button>`
            : `<button class="btn btn-primary btn-small" data-action="bind-current">绑定这台手机</button>`}
          ${runtime.paused
            ? '<button class="btn btn-small" data-supervisor="resume">恢复自动控制</button>'
            : '<button class="btn btn-small" data-supervisor="pause">暂停自动控制</button>'}
          <button class="btn btn-small" data-supervisor="reconnect">重新连接</button>
          ${phone.bound ? '<button class="btn btn-danger btn-small" data-action="unbind-phone">取消绑定</button>' : ''}
        </div>`;
    }

    el('phone-card').innerHTML = sectionHead('01', icons.phone, '配对手机', '硬件序列号白名单与当前会话', phoneTag) + body;
  }

  function renderNetwork(status) {
    const runtime = status.supervisor?.status || {};
    const phone = status.phone;
    const networks = status.config.trustedNetworks || [];
    const ssid = phone?.wifiSsid || runtime.ssid || null;
    const subnet = phone?.subnet || runtime.subnet || null;
    const ip = phone?.wifiIp || null;
    const trusted = Boolean(phone?.networkTrusted || runtime.network_trusted);

    let current = '';
    if (ssid && subnet) {
      current = `
        <div class="network-current">
          <div class="network-current-top">
            <div><p class="network-ssid">${escapeHtml(ssid)}</p><p class="network-meta">${dash(subnet)}${ip ? ` · 手机 ${escapeHtml(ip)}` : ''}</p></div>
            <span class="tag ${trusted ? 'tag-good' : 'tag-warn'}">${trusted ? '可信' : '未信任'}</span>
          </div>
          <div class="action-row">
            <button class="btn btn-primary btn-small" data-action="trust-current" ${trusted ? 'disabled' : ''}>${trusted ? '已加入可信网络' : '信任当前网络'}</button>
          </div>
        </div>`;
    } else {
      current = '<div class="empty-state"><strong>未检测到手机网络</strong>手机在线后，可以在这里把当前 SSID 与子网加入白名单。</div>';
    }

    const list = networks.length
      ? `<div class="network-list">${networks.map((network, index) => `
          <div class="network-item">
            <div class="network-item-main"><div class="network-item-name">${escapeHtml(network.ssid)}</div><div class="network-item-sub">${escapeHtml(network.subnet)}</div></div>
            <button class="remove-button" data-action="remove-network" data-network-index="${index}" title="移除可信网络" aria-label="移除 ${escapeHtml(network.ssid)}">${icons.trash}</button>
          </div>`).join('')}</div>`
      : '<div class="empty-state"><strong>没有可信网络</strong>为避免在陌生网络自动控制，所有网络都会被默认阻止。</div>';

    el('network-card').innerHTML = sectionHead('02', icons.network, '信任网络', '自动控制前的本地网络门禁', `<span class="tag">${networks.length} 个白名单</span>`) + current + `<div style="margin-top:15px">${list}</div>`;
  }

  function renderEngine(status) {
    if (state.settingsDirty) return;
    const settings = status.settings;
    const core = status.core;
    const runtime = status.supervisor?.status || {};
    const pauseButton = runtime.paused
      ? '<button class="btn btn-primary btn-small" data-supervisor="resume">恢复</button>'
      : '<button class="btn btn-small" data-supervisor="pause">暂停</button>';
    el('engine-card').innerHTML = `
      ${sectionHead('03', icons.engine, 'Scrcpy 引擎', '开源核心与本次会话参数', '<span class="tag tag-good">官方源码</span>')}
      <div class="engine-banner">
        <div class="engine-version"><span class="version-chip">${escapeHtml(core.version)}</span><div><div style="font-size:12px;font-weight:600">官方 Scrcpy 上游源码</div><div class="engine-source">${escapeHtml(core.sourcePath)} · ${escapeHtml(core.upstreamCommit.slice(0, 9))}</div></div></div>
        <div class="engine-actions"><button class="btn btn-small" data-supervisor="restart">重启</button>${pauseButton}</div>
      </div>
      <form id="settings-form" class="settings-form">
        <div class="settings-row"><div class="setting-copy"><strong>启动后关闭物理屏幕</strong><span>保留镜像与输入，仅关闭手机面板显示</span></div><input class="switch" id="setting-screen-off" type="checkbox" ${settings.turnScreenOff ? 'checked' : ''}></div>
        <div class="settings-row"><div class="setting-copy"><strong>充电时保持唤醒</strong><span>配合息屏功能，减少休眠和自动锁定</span></div><input class="switch" id="setting-stay-awake" type="checkbox" ${settings.stayAwake ? 'checked' : ''}></div>
        <div class="settings-row"><div class="setting-copy"><strong>允许自动同步剪贴板</strong><span>会共享电脑与手机剪贴板，默认关闭</span></div><input class="switch" id="setting-clipboard" type="checkbox" ${settings.clipboardSync ? 'checked' : ''}></div>
        <div class="settings-row"><div class="setting-copy"><strong>传输音频</strong><span>需要音频流和额外带宽，默认关闭</span></div><input class="switch" id="setting-audio" type="checkbox" ${settings.audio ? 'checked' : ''}></div>
        <div class="compact-grid">
          <div class="field"><label for="setting-size">最大分辨率</label><select id="setting-size">${[720, 1080, 1440, 1920, 2400].map((value) => `<option value="${value}" ${Number(settings.maxSize) === value ? 'selected' : ''}>${value} px</option>`).join('')}</select></div>
          <div class="field"><label for="setting-fps">最高帧率</label><select id="setting-fps">${[30, 60, 90, 120].map((value) => `<option value="${value}" ${Number(settings.maxFps) === value ? 'selected' : ''}>${value} FPS</option>`).join('')}</select></div>
          <div class="field"><label for="setting-bitrate">视频码率</label><select id="setting-bitrate">${['2M', '4M', '6M', '8M', '12M'].map((value) => `<option value="${value}" ${settings.videoBitRate === value ? 'selected' : ''}>${value}</option>`).join('')}</select></div>
        </div>
        <div class="form-footer"><span class="form-hint">保存后自动重启 Scrcpy 会话</span><button class="btn btn-primary btn-small" type="submit">应用设置</button></div>
      </form>`;
  }

  function renderActivity(status) {
    const logs = state.logs.slice().reverse().join('\n');
    el('activity-card').innerHTML = `
      ${sectionHead('04', icons.activity, '运行记录', '守护程序最近发生的事件', `<span class="tag">${state.logs.length ? `${state.logs.length} 条` : '实时'}</span>`)}
      <pre class="log-window" id="log-window">${escapeHtml(logs)}</pre>
      <div class="form-footer"><span class="form-hint">日志位置：state/supervisor.log</span><button class="btn btn-small" data-action="refresh">刷新日志</button></div>`;
    const logWindow = el('log-window');
    if (logWindow) logWindow.scrollTop = 0;
  }

  function render() {
    if (!state.status) return;
    const status = state.status;
    renderTop(status);
    renderHero(status);
    renderPhone(status);
    renderNetwork(status);
    renderEngine(status);
    renderActivity(status);
    el('footer-root').textContent = status.root || '项目路径未知';
  }

  async function refresh(showErrors = false) {
    if (state.busy) return;
    try {
      const [status, logs] = await Promise.all([
        invoke('get_status'),
        invoke('get_logs', { lines: 80 }).catch(() => []),
      ]);
      state.status = status;
      state.logs = Array.isArray(logs) ? logs : [];
      const runtime = { ...(status.supervisor?.status || {}) };
      delete runtime.updated_at;
      const stableStatus = {
        ...status,
        generatedAt: 0,
        supervisor: status.supervisor ? { ...status.supervisor, status: runtime } : null,
      };
      const renderKey = `${JSON.stringify(stableStatus)}|${state.logs.join('\n')}`;
      if (renderKey !== state.renderKey) {
        state.renderKey = renderKey;
        render();
      }
      if (showErrors) showToast('状态已刷新');
    } catch (error) {
      if (showErrors) showToast(String(error), 'error');
      console.error(error);
    }
  }

  async function perform(button, task, successMessage) {
    if (button) button.disabled = true;
    state.busy = true;
    try {
      const status = await task();
      if (status) state.status = status;
      state.settingsDirty = false;
      await pause(120);
      state.busy = false;
      await refresh();
      if (button?.isConnected) button.disabled = false;
      showToast(successMessage);
    } catch (error) {
      state.busy = false;
      if (button) button.disabled = false;
      showToast(String(error), 'error');
    }
  }

  document.addEventListener('change', (event) => {
    if (event.target.closest('#settings-form')) {
      state.settingsDirty = true;
    }
  });

  function activateView(view) {
    document.querySelectorAll('.sidebar-item').forEach((item) => {
      const active = item.dataset.view === view;
      item.classList.toggle('active', active);
      if (active) item.setAttribute('aria-current', 'page');
      else item.removeAttribute('aria-current');
    });
    document.querySelectorAll('[data-view-panel]').forEach((panel) => {
      const active = panel.dataset.viewPanel === view;
      panel.hidden = !active;
      panel.classList.toggle('active', active);
    });
    document.querySelector('.main-view')?.scrollTo({ top: 0, behavior: 'auto' });
  }

  function applyTheme(theme) {
    const normalized = theme === 'dark' ? 'dark' : 'light';
    document.documentElement.dataset.theme = normalized;
    localStorage.setItem('scrcpy-manager-theme', normalized);
    document.querySelectorAll('[data-theme-choice]').forEach((button) => {
      const active = button.dataset.themeChoice === normalized;
      button.classList.toggle('active', active);
      button.setAttribute('aria-pressed', active ? 'true' : 'false');
    });
  }
  document.addEventListener('submit', (event) => {
    if (event.target.id !== 'settings-form') return;
    event.preventDefault();
    const button = event.target.querySelector('button[type="submit"]');
    const settings = {
      turnScreenOff: el('setting-screen-off').checked,
      stayAwake: el('setting-stay-awake').checked,
      clipboardSync: el('setting-clipboard').checked,
      audio: el('setting-audio').checked,
      maxSize: Number(el('setting-size').value),
      maxFps: Number(el('setting-fps').value),
      videoBitRate: el('setting-bitrate').value,
    };
    perform(button, () => invoke('update_settings', { settings }), '设置已保存，Scrcpy 正在重启');
  });

  document.addEventListener('click', (event) => {
    const button = event.target.closest('button');
    if (!button) return;

    if (button.dataset.themeChoice) {
      applyTheme(button.dataset.themeChoice);
      return;
    }
    if (button.dataset.viewTarget) {
      activateView(button.dataset.viewTarget);
      return;
    }
    if (button.dataset.view) {
      activateView(button.dataset.view);
      return;
    }
    if (button.dataset.supervisor) {
      const action = button.dataset.supervisor;
      const messages = {
        restart: '已请求重启 Scrcpy',
        pause: '已暂停自动控制',
        resume: '已恢复自动控制',
        reconnect: '已请求重新连接',
        disconnect: '已断开当前设备',
      };
      perform(button, () => invoke('supervisor_action', { action }), messages[action] || '命令已执行');
      return;
    }

    const action = button.dataset.action;
    if (!action) return;
    if (action === 'refresh') {
      refresh(true);
    } else if (action === 'trust-current') {
      perform(button, () => invoke('trust_current_network'), '当前网络已加入可信列表');
    } else if (action === 'remove-network') {
      const network = state.status?.config?.trustedNetworks?.[Number(button.dataset.networkIndex)];
      if (!network) return;
      perform(button, () => invoke('remove_trusted_network', { ssid: network.ssid, subnet: network.subnet }), '可信网络已移除');
    } else if (action === 'bind-current') {
      perform(button, () => invoke('bind_current_phone'), '已绑定当前手机硬件序列号');
    } else if (action === 'unbind-phone') {
      perform(button, () => invoke('unbind_phone'), '已取消本地绑定');
    }
  });

  activateView('overview');
  applyTheme(document.documentElement.dataset.theme || 'light');
  refresh();
  setInterval(() => { if (!document.hidden) refresh(); }, 2500);
})();