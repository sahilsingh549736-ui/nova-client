import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { openUrl } from '@tauri-apps/plugin-opener';
import './styles.css';

const $ = (s) => document.querySelector(s);
const SUPPORTED_MODRINTH_LOADERS = new Set(['fabric', 'forge', 'neoforge', 'quilt']);

const state = {
  account: null,
  code: null,
  launching: false,
  signingIn: false,
  guestName: localStorage.getItem('nova-guest-name') || '',
  remoteVersions: [],
  timer: null
};

function toast(message) {
  const n = $('#toast');
  n.textContent = message;
  n.classList.add('show');
  clearTimeout(state.timer);
  state.timer = setTimeout(() => n.classList.remove('show'), 3600);
}

function status(message) {
  $('#client-status').textContent = message;
}

function page(name) {
  document.querySelectorAll('.page').forEach((x) => x.classList.toggle('active-page', x.id === `page-${name}`));
  document.querySelectorAll('.nav-item').forEach((x) => x.classList.toggle('active', x.dataset.page === name));
  const activeNav = document.querySelector(`.nav-item[data-page="${name}"]`);
  const label = activeNav?.querySelectorAll('span')[1]?.textContent || name;
  $('#crumb-current').textContent = label.toUpperCase();
}

function normalizeTextureUrl(url) {
  if (!url) return '';
  if (url.startsWith('http://textures.minecraft.net/')) {
    return url.replace('http://', 'https://');
  }
  return url;
}

function bytesToBase64(bytes) {
  const chunkSize = 0x8000;
  let binary = '';
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function formatDownloads(count) {
  if (typeof count !== 'number' || !Number.isFinite(count)) return '';
  if (count >= 1_000_000) return `${(count / 1_000_000).toFixed(1)}M downloads`;
  if (count >= 1_000) return `${(count / 1_000).toFixed(1)}K downloads`;
  return `${count} downloads`;
}

function syncLaunchButton() {
  const yes = !!state.account;
  $('#launch-btn').disabled = !yes || !state.account.canPlay || state.launching;
}

function syncModalControls() {
  const yes = !!state.account;
  $('#signed-in-panel').classList.toggle('hidden', !yes);
  if (yes) {
    $('#signed-in-name').textContent = state.account.name;
    $('#signed-in-detail').textContent = state.account.canPlay
      ? 'Microsoft linked · Java Edition access detected'
      : 'Microsoft linked · Java Edition access not confirmed';
  }
  $('#clear-guest-profile').classList.toggle('hidden', !state.guestName);
  $('#microsoft-signin-actions').classList.toggle('hidden', state.signingIn);
  $('#start-microsoft-login').textContent = yes ? 'SWITCH MICROSOFT ACCOUNT ↗' : 'SIGN IN WITH MICROSOFT ↗';
}

function resetLoginModalView() {
  if (!state.signingIn) {
    $('#login-waiting').classList.add('hidden');
    $('#login-code-area').classList.add('hidden');
    $('#login-error').classList.add('hidden');
    $('#login-error').textContent = '';
    state.code = null;
  }
  syncModalControls();
}

function openLoginModal() {
  resetLoginModalView();
  const dialog = $('#login-modal');
  if (!dialog.open) {
    dialog.showModal();
  }
}

function closeLoginModal() {
  const dialog = $('#login-modal');
  if (dialog.open) {
    dialog.close();
  }
}

function accountView(a) {
  state.account = a || null;
  const yes = !!state.account;

  $('#account-label').textContent = yes
    ? state.account.name
    : state.guestName
      ? `Guest · ${state.guestName}`
      : 'Connect account';
  $('#account-subline').textContent = yes
    ? `${state.account.name} · Microsoft linked`
    : state.guestName
      ? `${state.guestName} · Guest profile`
      : 'Not connected yet';
  $('#launch-note-title').textContent = yes
    ? `Signed in as ${state.account.name}`
    : state.guestName
      ? `Guest profile: ${state.guestName}`
      : 'Microsoft account required';
  $('#launch-note-sub').textContent = yes
    ? state.account.canPlay
      ? 'Java Edition access detected.'
      : 'Java Edition access not confirmed.'
    : state.guestName
      ? 'Guest profiles personalise the launcher only. Sign in with an account that owns Java Edition to play.'
      : 'Sign in with the account that owns Java Edition.';

  syncLaunchButton();
  syncModalControls();
  $('#upload-skin-btn').disabled = !yes;
  $('#hide-cape-btn').disabled = !yes || !(state.account.capes || []).some((c) => c.state === 'ACTIVE');
  $('#skin-name').textContent = yes ? state.account.name : state.guestName || 'No profile connected';

  const skin = yes ? (state.account.skins || []).find((s) => s.state === 'ACTIVE') || (state.account.skins || [])[0] : null;
  const skinUrl = normalizeTextureUrl(skin?.url);
  if (skinUrl) {
    $('#active-skin-image').src = skinUrl;
    $('#active-skin-image').classList.add('visible');
    $('#skin-empty').classList.add('hidden');
    $('#skin-variant').textContent = `${skin.variant || 'CLASSIC'} MODEL`;
    $('#skin-state').textContent = skin.state || 'ACTIVE';
  } else {
    $('#active-skin-image').removeAttribute('src');
    $('#active-skin-image').classList.remove('visible');
    $('#skin-empty').classList.remove('hidden');
    $('#skin-variant').textContent = 'Waiting for account';
    $('#skin-state').textContent = yes ? 'NO SKIN' : 'OFFLINE';
  }

  const list = $('#cape-list');
  list.replaceChildren();
  const capes = state.account?.capes || [];
  $('#cape-count').textContent = `${capes.length} OWNED`;
  if (!yes) {
    list.innerHTML = '<div class="empty-capes"><b>Your capes live here.</b><small>Connect your Microsoft account to see owned capes.</small></div>';
    return;
  }
  if (!capes.length) {
    list.innerHTML = '<div class="empty-capes"><b>No capes on this account.</b><small>Capes unlocked on Minecraft.net will appear here.</small></div>';
    return;
  }
  for (const c of capes) {
    const row = document.createElement('div');
    row.className = 'cape-item';
    const label = document.createElement('b');
    label.textContent = c.alias || 'Minecraft Cape';
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.textContent = c.state === 'ACTIVE' ? 'ACTIVE' : 'EQUIP';
    btn.disabled = c.state === 'ACTIVE';
    btn.onclick = () => cape(c.id);
    row.append(label, btn);
    list.append(row);
  }
}

async function signIn() {
  if (state.signingIn) return;
  state.signingIn = true;
  state.code = null;
  $('#login-error').classList.add('hidden');
  $('#login-error').textContent = '';
  $('#login-code-area').classList.add('hidden');
  $('#login-waiting').classList.remove('hidden');
  syncModalControls();
  status('Waiting for Microsoft sign-in');

  try {
    const a = await invoke('sign_in');
    accountView(a);
    state.signingIn = false;
    closeLoginModal();
    status(a.canPlay ? `Ready · ${a.name}` : 'Signed in (no Java license)');
    toast(a.canPlay ? 'Account connected.' : 'Account connected, Java Edition access not confirmed.');
  } catch (e) {
    const message = String(e);
    state.signingIn = false;
    $('#login-waiting').classList.add('hidden');
    $('#login-code-area').classList.add('hidden');
    if (!message.toLowerCase().includes('cancelled')) {
      $('#login-error').textContent = message;
      $('#login-error').classList.remove('hidden');
      toast('Sign-in failed');
    }
    status('Ready');
    syncModalControls();
  }
}

async function cancelSignIn() {
  if (!state.signingIn) return;
  try {
    await invoke('cancel_sign_in');
  } catch {}
  state.signingIn = false;
  state.code = null;
  $('#login-waiting').classList.add('hidden');
  $('#login-code-area').classList.add('hidden');
  status('Ready');
  syncModalControls();
}

async function signOut() {
  try {
    await invoke('sign_out');
    accountView(null);
    status('Ready');
    toast('Signed out.');
  } catch (e) {
    toast(`Could not sign out: ${e}`);
  }
}

const root = () => $('#game-root').value.trim() || null;

function renderVersionOptions(remoteVersions, localVersions) {
  const select = $('#version-select');
  const previous = select.value;
  select.replaceChildren();

  if (localVersions.length) {
    const localGroup = document.createElement('optgroup');
    localGroup.label = 'Local profiles';
    for (const v of localVersions) {
      const o = document.createElement('option');
      o.value = v.id;
      o.textContent = `${v.id} · local`;
      localGroup.append(o);
    }
    select.append(localGroup);
  }

  if (remoteVersions.length) {
    const releaseGroup = document.createElement('optgroup');
    releaseGroup.label = 'Mojang releases';
    for (const v of remoteVersions) {
      const o = document.createElement('option');
      o.value = v.id;
      o.textContent = v.id;
      releaseGroup.append(o);
    }
    select.append(releaseGroup);
  }

  if (!localVersions.length && !remoteVersions.length) {
    select.innerHTML = '<option value="1.21.1">1.21.1 · fallback</option>';
    return;
  }

  if (previous && Array.from(select.options).some((opt) => opt.value === previous)) {
    select.value = previous;
  }
}

async function loadVersions() {
  try {
    state.remoteVersions = await invoke('get_versions');
  } catch (e) {
    state.remoteVersions = [];
    toast(`Could not load version list: ${e}`);
  }
  await refreshLocalVersions();
}

async function refreshLocalVersions() {
  const folder = root();
  let localVersions = [];
  if (folder) {
    try {
      localVersions = await invoke('get_local_versions', { root: folder });
    } catch (e) {
      toast(`Could not scan local versions: ${e}`);
    }
  }
  renderVersionOptions(state.remoteVersions, localVersions);
}

async function mods() {
  const version = $('#version-select').value;
  if (!version) return;
  try {
    const names = await invoke('list_mods', { root: root(), version });
    $('#mods-count').textContent = `${names.length} JAR ${names.length === 1 ? 'FILE' : 'FILES'}`;
    const box = $('#mods-list');
    box.replaceChildren();
    if (!names.length) {
      box.innerHTML = '<div class="empty-capes"><b>No mods found.</b><small>Add compatible .jar files for the selected loader.</small></div>';
      return;
    }
    for (const filename of names) {
      const row = document.createElement('div');
      row.className = 'mod-row';
      const label = document.createElement('span');
      label.textContent = filename;
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = 'REMOVE';
      b.onclick = async () => {
        try {
          await invoke('remove_mod', { root: root(), version, filename });
          await mods();
        } catch (e) {
          toast(String(e));
        }
      };
      row.append(label, b);
      box.append(row);
    }
  } catch (e) {
    toast(`Could not read mods: ${e}`);
  }
}

async function launch() {
  if (!state.account?.canPlay || state.launching) return;
  state.launching = true;
  syncLaunchButton();
  $('#progress-wrap').classList.add('visible');
  $('#progress-label').textContent = 'PREPARING GAME FILES';
  $('#progress-percent').textContent = '0%';
  $('#progress-bar').style.width = '0%';
  status('Preparing launch…');

  try {
    await invoke('launch_game', {
      version: $('#version-select').value,
      profile: $('#profile-select').value,
      memory: $('#memory-select').value,
      loader: $('#loader-select').value,
      gameRoot: root(),
      serverAddress: $('#server-address').value.trim() || null
    });
    toast('Game process exited.');
  } catch (e) {
    status('Launch failed');
    $('#progress-label').textContent = 'LAUNCH FAILED';
    toast(`Launch failed: ${e}`);
  } finally {
    state.launching = false;
    syncLaunchButton();
  }
}

async function uploadMod(file) {
  if (!file) return;
  if (!file.name.toLowerCase().endsWith('.jar') || file.size > 60 * 1024 * 1024) {
    toast('Choose a .jar file smaller than 60 MB.');
    $('#mod-file').value = '';
    return;
  }
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    await invoke('add_mod_file', {
      root: root(),
      version: $('#version-select').value,
      filename: file.name,
      jarBase64: bytesToBase64(bytes)
    });
    await mods();
    toast('Mod added. Verify version/loader compatibility.');
  } catch (e) {
    toast(`Could not add mod: ${e}`);
  } finally {
    $('#mod-file').value = '';
  }
}

function syncModrinthAvailability() {
  const loader = $('#loader-select').value;
  const supported = SUPPORTED_MODRINTH_LOADERS.has(loader);
  $('#mod-search-btn').disabled = !supported;
  $('#mod-search').disabled = !supported;
  $('#mod-search').placeholder = supported
    ? 'Search Sodium, minimap, world map…'
    : 'Select Fabric, Forge, NeoForge, or Quilt to search mods';
}

async function searchMods() {
  const query = $('#mod-search').value.trim();
  const loader = $('#loader-select').value;
  if (!SUPPORTED_MODRINTH_LOADERS.has(loader)) {
    toast('Choose Fabric, Forge, NeoForge, or Quilt to search Modrinth mods.');
    return;
  }
  if (!query) return;
  const box = $('#mod-search-results');
  box.textContent = 'Searching Modrinth…';

  try {
    const hits = await invoke('search_modrinth', {
      query,
      gameVersion: $('#version-select').value,
      loader
    });
    box.replaceChildren();
    if (!hits.length) {
      box.innerHTML = '<div class="empty-capes compact-empty"><b>No compatible mods found.</b><small>Try a different search term, version, or loader.</small></div>';
      return;
    }
    for (const hit of hits) {
      const row = document.createElement('article');
      row.className = 'discover-mod-card';
      const info = document.createElement('div');
      info.className = 'discover-mod-info';
      const title = document.createElement('b');
      title.textContent = hit.title;
      const dl = formatDownloads(hit.downloads);
      const desc = document.createElement('small');
      desc.textContent = [hit.description || '', dl].filter(Boolean).join(' · ');
      info.append(title, desc);

      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'install-mod-button';
      b.textContent = 'INSTALL';
      b.onclick = async () => {
        b.disabled = true;
        b.textContent = 'INSTALLING…';
        try {
          await invoke('install_modrinth_project', {
            root: root(),
            version: $('#version-select').value,
            loader,
            projectId: hit.projectId
          });
          b.textContent = 'INSTALLED';
          await mods();
          toast(`Installed ${hit.title}.`);
        } catch (e) {
          b.disabled = false;
          b.textContent = 'RETRY';
          toast(String(e));
        }
      };
      row.append(info, b);
      box.append(row);
    }
  } catch (e) {
    box.textContent = `Search failed: ${e}`;
  }
}

async function uploadSkin(file) {
  if (!file || !state.account) return;
  const isPng = file.type === 'image/png' || file.name.toLowerCase().endsWith('.png');
  if (!isPng || file.size > 524288) {
    toast('Choose a PNG skin smaller than 512 KB.');
    $('#skin-file').value = '';
    return;
  }
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const updated = await invoke('upload_skin', {
      pngBase64: bytesToBase64(bytes),
      variant: $('#skin-variant-select').value
    });
    accountView(updated);
    toast('Skin updated.');
  } catch (e) {
    toast(`Skin update failed: ${e}`);
  } finally {
    $('#skin-file').value = '';
  }
}

async function cape(id) {
  try {
    accountView(await invoke('set_cape', { capeId: id }));
    toast('Cape updated.');
  } catch (e) {
    toast(String(e));
  }
}

async function hideCape() {
  try {
    accountView(await invoke('hide_cape'));
    toast('Cape hidden.');
  } catch (e) {
    toast(String(e));
  }
}

async function checkServer() {
  const address = $('#server-address').value.trim();
  if (!address) return;
  $('#server-status').textContent = 'Checking…';
  try {
    const s = await invoke('get_server_status', { address });
    $('#server-status').textContent = s.online
      ? `ONLINE · ${s.playersOnline ?? '?'} / ${s.playersMax ?? '?'} players${s.version ? ` · ${s.version}` : ''}`
      : 'OFFLINE';
  } catch (e) {
    $('#server-status').textContent = `Unavailable: ${e}`;
  }
}

async function copyDeviceCode() {
  const text = $('#device-code').textContent.trim();
  if (!text || text === '----') return;
  try {
    await navigator.clipboard.writeText(text);
    toast('Code copied.');
  } catch {
    const area = document.createElement('textarea');
    area.value = text;
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.append(area);
    area.select();
    const ok = document.execCommand('copy');
    area.remove();
    toast(ok ? 'Code copied.' : 'Copy failed — please select and copy the code manually.');
  }
}

function setupDialogLightDismissFallback(dialog) {
  if ('closedBy' in HTMLDialogElement.prototype) return;
  const outside = (e) => {
    const r = dialog.getBoundingClientRect();
    return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
  };
  let pressedOutside = false;
  dialog.addEventListener('pointerdown', (e) => {
    pressedOutside = outside(e);
  });
  dialog.addEventListener('pointerup', (e) => {
    if (pressedOutside && outside(e)) dialog.close();
  });
}

async function init() {
  const dialog = $('#login-modal');
  setupDialogLightDismissFallback(dialog);
  dialog.addEventListener('close', () => {
    if (state.signingIn) {
      cancelSignIn();
    }
    resetLoginModalView();
  });

  document.querySelectorAll('.nav-item').forEach((b) => {
    b.onclick = () => page(b.dataset.page);
  });

  $('#login-btn').onclick = openLoginModal;
  $('#account-shortcut').onclick = openLoginModal;
  $('#close-login').onclick = closeLoginModal;
  $('#start-microsoft-login').onclick = signIn;
  $('#cancel-login').onclick = cancelSignIn;
  $('#cancel-login-code').onclick = cancelSignIn;
  $('#sign-out-btn').onclick = signOut;

  $('#guest-profile-name').value = state.guestName;
  $('#save-guest-profile').onclick = () => {
    const name = $('#guest-profile-name').value.trim();
    if (!/^[A-Za-z0-9_]{3,16}$/.test(name)) {
      toast('Use 3–16 letters, numbers or underscores.');
      return;
    }
    state.guestName = name;
    localStorage.setItem('nova-guest-name', name);
    accountView(state.account);
    closeLoginModal();
    toast('Guest profile saved. Game launch still requires Microsoft sign-in and Java Edition ownership.');
  };
  $('#clear-guest-profile').onclick = () => {
    state.guestName = '';
    localStorage.removeItem('nova-guest-name');
    $('#guest-profile-name').value = '';
    accountView(state.account);
    toast('Guest profile cleared.');
  };

  $('#launch-btn').onclick = launch;
  $('#mod-file').onchange = (e) => uploadMod(e.target.files?.[0]);
  $('#mod-search-btn').onclick = searchMods;
  $('#mod-search').onkeydown = (e) => {
    if (e.key === 'Enter') searchMods();
  };
  $('#server-check').onclick = checkServer;
  $('#version-select').onchange = mods;
  $('#game-root').onchange = async () => {
    await refreshLocalVersions();
    await mods();
  };
  $('#loader-select').onchange = () => {
    if ($('#profile-select').value === 'performance' && $('#loader-select').value !== 'fabric') {
      $('#profile-select').value = 'custom';
    }
    syncModrinthAvailability();
  };
  $('#profile-select').onchange = () => {
    if ($('#profile-select').value === 'performance') $('#loader-select').value = 'fabric';
    if ($('#profile-select').value === 'vanilla') $('#loader-select').value = 'vanilla';
    syncModrinthAvailability();
  };
  $('#upload-skin-btn').onclick = () => $('#skin-file').click();
  $('#skin-file').onchange = (e) => uploadSkin(e.target.files?.[0]);
  $('#hide-cape-btn').onclick = hideCape;
  $('#open-microsoft').onclick = () => {
    if (!state.code?.url) return;
    openUrl(state.code.url).catch((e) => toast(`Could not open browser: ${e}`));
  };
  $('#copy-code').onclick = copyDeviceCode;

  await listen('login-code', (e) => {
    state.code = e.payload;
    $('#device-code').textContent = e.payload.userCode;
    $('#login-code-message').textContent = e.payload.message || `Open ${e.payload.verificationUri} and enter this code.`;
    $('#login-waiting').classList.add('hidden');
    $('#login-code-area').classList.remove('hidden');
  });

  await listen('account-updated', (e) => {
    accountView(e.payload || null);
  });

  await listen('launcher-progress', (e) => {
    const p = e.payload;
    $('#progress-wrap').classList.add('visible');
    if (typeof p === 'string') {
      $('#progress-label').textContent = p.slice(0, 64).toUpperCase();
      return;
    }
    const msg = String(p?.message || 'Preparing game files');
    $('#progress-label').textContent = msg.slice(0, 64).toUpperCase();
    if (typeof p?.percent === 'number') {
      $('#progress-percent').textContent = `${p.percent}%`;
      $('#progress-bar').style.width = `${p.percent}%`;
    }
  });

  await listen('game-started', () => {
    status('Minecraft is running');
    $('#progress-label').textContent = 'MINECRAFT IS RUNNING';
    $('#progress-percent').textContent = '100%';
    $('#progress-bar').style.width = '100%';
  });

  await listen('game-exited', (e) => {
    const ok = e.payload?.success !== false;
    status(ok ? 'Ready' : `Game crashed (code ${e.payload?.code ?? '?'})`);
    $('#progress-label').textContent = ok ? 'GAME EXITED' : 'GAME EXITED WITH ERROR';
  });

  syncModrinthAvailability();
  await loadVersions();
  await mods();
  try {
    const a = await invoke('get_account');
    accountView(a || null);
    status(a ? `Ready · ${a.name}` : 'Ready');
  } catch {
    accountView(null);
    status('Ready');
  }
  $('#platform-label').textContent = navigator.userAgent.includes('Windows')
    ? 'WINDOWS'
    : navigator.userAgent.includes('Mac')
      ? 'MACOS'
      : 'LINUX / DESKTOP';
}

init().catch((e) => {
  console.error(e);
  status('Startup issue');
  toast(`Startup issue: ${e}`);
});
