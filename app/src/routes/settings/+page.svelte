<script lang="ts">
  // The settings window. General, Look and Hot corners save as you change them (the flyout
  // follows straight away); a tile is edited as a draft and saved with its Save button.
  import { onMount, tick } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { open as pickFile, ask } from '@tauri-apps/plugin-dialog';
  import { api, snapshot, type Candidate, type DesktopUpdate } from '$lib/api';
  import { STYLES, THEMES, KINDS, computeLook, glyph } from '$lib/look';
  import { PINNED, type Boot, type Config, type Group, type Item, type Monitor, type SystemLook } from '$lib/types';

  type Section = 'general' | 'look' | 'corners' | 'tiles' | 'streamdeck' | 'ha' | 'app';
  const NAV: { id: Section; label: string; glyph: string }[] = [
    { id: 'general', label: 'General', glyph: '\uE713' },
    { id: 'look', label: 'Look', glyph: '\uE790' },
    { id: 'corners', label: 'Hot corners', glyph: '\uE7F4' },
    { id: 'tiles', label: 'Tiles', glyph: '\uF0E2' },
    { id: 'streamdeck', label: 'Stream Deck import', glyph: '\uE8B5' },
    { id: 'ha', label: 'Home Assistant', glyph: '\uE80F' },
    { id: 'app', label: 'Updates and about', glyph: '\uE946' },
  ];
  const CORNERS = ['TopLeft', 'TopRight', 'BottomLeft', 'BottomRight'] as const;
  const MEDIA = [['PlayPause', 'Play / pause'], ['Next', 'Next track'], ['Previous', 'Previous track'], ['Stop', 'Stop'], ['VolumeUp', 'Volume up'], ['VolumeDown', 'Volume down'], ['Mute', 'Mute']];
  const ZOOM = [['Mute', 'Mute / unmute (Alt+A)'], ['Video', 'Start / stop video (Alt+V)'], ['Share', 'Share screen (Alt+S)'], ['Leave', 'Leave meeting (Alt+Q)']];

  let cfg = $state<Config | null>(null);
  let boot = $state<Boot | null>(null);
  let sys = $state<SystemLook>({ dark: true, transparency: true, accentDark: '#99ebff', accentLight: '#005fb8' });
  let section = $state<Section>('general');
  let startupOn = $state(false);

  const S = $derived(cfg?.Settings);
  const preview = $derived(cfg ? computeLook(cfg.Settings, sys) : null);
  const accent = $derived(sys.dark ? sys.accentDark : sys.accentLight);

  // ------------------------------------------------------------------ saving
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  function saveSoon(ms = 250) {
    clearTimeout(saveTimer);
    saveTimer = setTimeout(saveNow, ms);
  }
  async function saveNow() {
    clearTimeout(saveTimer);
    if (cfg) await api.save(snapshot(cfg));
  }
  function setting<K extends keyof Config['Settings']>(k: K, v: Config['Settings'][K], ms = 0) {
    if (!cfg) return;
    cfg.Settings[k] = v;
    ms ? saveSoon(ms) : saveNow();
  }

  // ------------------------------------------------------------------ sections
  function go(s: string | null | undefined) {
    if (!s) return;
    if (s.startsWith('tile:')) { section = 'tiles'; const id = s.slice(5); tick().then(() => editItem(id)); return; }
    if (s.startsWith('add:')) { section = 'tiles'; const g = s.slice(4); tick().then(() => newItem(g || undefined)); return; }
    if (s === 'import') { section = 'streamdeck'; if (!sd && !sdBusy) sdScan(); return; }
    if (s === 'update' || s === 'about') { section = 'app'; return; }
    if (NAV.some((n) => n.id === s)) section = s as Section;
  }

  // ------------------------------------------------------------------ hot corners
  let monitors = $state<Monitor[]>([]);
  const DIAGRAM_W = 620, DIAGRAM_H = 240;
  const layout = $derived.by(() => {
    if (!monitors.length) return null;
    const l = Math.min(...monitors.map((m) => m.bounds.l)), t = Math.min(...monitors.map((m) => m.bounds.t));
    const r = Math.max(...monitors.map((m) => m.bounds.r)), b = Math.max(...monitors.map((m) => m.bounds.b));
    const k = Math.min(DIAGRAM_W / (r - l), DIAGRAM_H / (b - t));
    const w = (r - l) * k, h = (b - t) * k;
    return {
      w, h,
      mons: monitors.map((m, i) => ({
        m, n: i + 1,
        x: (m.bounds.l - l) * k, y: (m.bounds.t - t) * k,
        w: (m.bounds.r - m.bounds.l) * k, h: (m.bounds.b - m.bounds.t) * k,
      })),
    };
  });
  const spots = $derived(S?.HotSpots ?? []);
  const isOn = (mon: string, c: string) => spots.some((s) => s.Monitor === mon && s.Corner === c);
  const orphanSpots = $derived(spots.filter((s) => !monitors.some((m) => m.id === s.Monitor)));
  function toggleCorner(mon: string, c: string) {
    if (!cfg) return;
    const list = cfg.Settings.HotSpots ?? [];
    cfg.Settings.HotSpots = isOn(mon, c) ? list.filter((s) => !(s.Monitor === mon && s.Corner === c)) : [...list, { Monitor: mon, Corner: c }];
    saveNow();
  }
  function dropOrphans() {
    if (!cfg) return;
    cfg.Settings.HotSpots = spots.filter((s) => monitors.some((m) => m.id === s.Monitor));
    saveNow();
  }
  const cornerLabel = (c: string) => c.replace(/([a-z])([A-Z])/, '$1 $2').toLowerCase();

  // ------------------------------------------------------------------ tiles
  let draft = $state<Item | null>(null);
  let draftGroup = $state('');
  let draftNew = $state(false);
  let draftIcon = $state<string | null>(null);
  let renamingGroup = $state<string | null>(null);
  let groupName = $state('');
  let tileIcons = $state<Record<string, string | null>>({});

  const groupOf = (id: string) => cfg?.Groups.find((g) => g.Items.some((i) => i.Id === id));
  const iconKey = (it: Item) => `${it.Icon ?? ''}|${it.Kind}|${it.Target}`;

  async function loadTileIcons() {
    if (!cfg) return;
    const todo = cfg.Groups.flatMap((g) => g.Items).filter((it) => !(iconKey(it) in tileIcons));
    await Promise.all(todo.map(async (it) => {
      const k = iconKey(it);
      tileIcons[k] = null;
      tileIcons[k] = await api.icon(it.Icon, it.Kind, it.Target, 32).catch(() => null);
    }));
  }

  function editItem(id: string) {
    const g = groupOf(id);
    const it = g?.Items.find((i) => i.Id === id);
    if (!g || !it) return;
    draft = snapshot(it);
    draftGroup = g.Id;
    draftNew = false;
  }

  async function newItem(groupId?: string) {
    if (!cfg) return;
    const g = cfg.Groups.find((x) => x.Id === groupId) ?? cfg.Groups.find((x) => x.Id !== PINNED) ?? cfg.Groups[0];
    draft = { Id: await api.newId(), Name: '', Kind: 'App', Target: '', RunAsAdmin: false, AppendEnter: false, KeyDelayMs: 10 };
    draftGroup = g?.Id ?? PINNED;
    draftNew = true;
  }

  const draftValid = $derived(!!draft && draft.Name.trim().length > 0 && draft.Target.trim().length > 0);

  async function saveDraft() {
    if (!cfg || !draft || !draftValid) return;
    const d = snapshot(draft);
    for (const k of ['Arguments', 'WorkingDir', 'Alternate', 'Icon'] as const) if (typeof d[k] === 'string' && !(d[k] as string).trim()) delete d[k];
    const target = cfg.Groups.find((g) => g.Id === draftGroup);
    if (!target) return;
    const from = groupOf(d.Id);
    if (from && from.Id === target.Id) {
      const i = from.Items.findIndex((x) => x.Id === d.Id);
      // keep keys this editor doesn't know about
      const old = from.Items[i];
      from.Items[i] = { ...old, ...d };
      for (const k of ['Arguments', 'WorkingDir', 'Alternate', 'Icon'] as const) if (!(k in d)) delete from.Items[i][k];
    } else {
      let moved: Item = d;
      if (from) {
        const old = from.Items.find((x) => x.Id === d.Id)!;
        moved = { ...old, ...d };
        from.Items = from.Items.filter((x) => x.Id !== d.Id);
      }
      if (target.Id === PINNED && from && from.Id !== PINNED) moved.HomeGroup = from.Id;
      if (target.Id !== PINNED) delete moved.HomeGroup;
      target.Items.push(moved);
    }
    draftNew = false;
    await saveNow();
    loadTileIcons();
  }

  async function removeDraft() {
    if (!cfg || !draft) return;
    if (draftNew) { draft = null; return; }
    if (!(await ask(`Remove "${draft.Name}"?`, { title: 'Edge Launcher', kind: 'warning' }))) return;
    const g = groupOf(draft.Id);
    if (g) g.Items = g.Items.filter((x) => x.Id !== draft!.Id);
    draft = null;
    await saveNow();
  }

  async function browseTarget(folder = false) {
    if (!draft) return;
    const p = await pickFile({ directory: folder, multiple: false, title: folder ? 'Choose a folder' : 'Choose a program or file' });
    if (typeof p !== 'string') return;
    draft.Target = p;
    if (!draft.Name.trim()) {
      const [it] = await api.itemsFromPaths([p]);
      if (it) { draft.Name = it.Name; if (it.Kind === 'Url') { draft.Kind = 'Url'; draft.Target = it.Target; draft.Icon = it.Icon; } }
    }
  }

  async function browseIcon() {
    if (!draft) return;
    const p = await pickFile({ multiple: false, title: 'Choose an icon', filters: [{ name: 'Icons and images', extensions: ['ico', 'png', 'jpg', 'jpeg', 'bmp', 'gif', 'exe', 'dll'] }] });
    if (typeof p === 'string') draft.Icon = p;
  }

  // the draft's icon follows what's typed
  $effect(() => {
    if (!draft) return;
    const { Icon, Kind, Target } = draft;
    const t = setTimeout(async () => { draftIcon = Target || Icon ? await api.icon(Icon, Kind, Target, 64).catch(() => null) : null; }, 200);
    return () => clearTimeout(t);
  });

  function moveGroup(g: Group, by: number) {
    if (!cfg) return;
    const i = cfg.Groups.indexOf(g), j = i + by;
    if (j < 0 || j >= cfg.Groups.length || cfg.Groups[j].Id === PINNED || g.Id === PINNED) return;
    [cfg.Groups[i], cfg.Groups[j]] = [cfg.Groups[j], cfg.Groups[i]];
    saveNow();
  }
  function moveItem(g: Group, it: Item, by: number) {
    const i = g.Items.indexOf(it), j = i + by;
    if (j < 0 || j >= g.Items.length) return;
    [g.Items[i], g.Items[j]] = [g.Items[j], g.Items[i]];
    saveNow();
  }
  async function addGroup() {
    if (!cfg) return;
    const g: Group = { Id: await api.newId(), Name: 'New group', Collapsed: false, Items: [] };
    cfg.Groups.push(g);
    await saveNow();
    renamingGroup = g.Id; groupName = g.Name;
  }
  function commitGroupName(g: Group) {
    if (renamingGroup !== g.Id) return;
    renamingGroup = null;
    const n = groupName.trim();
    if (n && n !== g.Name) { g.Name = n; saveNow(); }
  }
  async function deleteGroup(g: Group) {
    if (!cfg || g.Id === PINNED) return;
    const msg = g.Items.length ? `Delete the group "${g.Name}" and its ${g.Items.length} tile${g.Items.length === 1 ? '' : 's'}?` : `Delete the group "${g.Name}"?`;
    if (!(await ask(msg, { title: 'Edge Launcher', kind: 'warning' }))) return;
    cfg.Groups = cfg.Groups.filter((x) => x.Id !== g.Id);
    if (draft && draftGroup === g.Id) draft = null;
    await saveNow();
  }

  // shortcut capture: press the keys, get "Ctrl+Shift+T"
  const KEYNAMES: Record<string, string> = { ' ': 'Space', ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down', Escape: 'Esc' };
  function chordOf(e: KeyboardEvent): string | null {
    if (['Control', 'Shift', 'Alt', 'Meta', 'OS'].includes(e.key)) return null;
    const k = KEYNAMES[e.key] ?? (e.key.length === 1 ? e.key.toUpperCase() : e.key);
    return [e.ctrlKey && 'Ctrl', e.shiftKey && 'Shift', e.altKey && 'Alt', e.metaKey && 'Win', k].filter(Boolean).join('+');
  }
  function captureInto(e: KeyboardEvent, set: (v: string) => void) {
    if (e.key === 'Tab' && !e.ctrlKey && !e.altKey) return;
    e.preventDefault();
    if (e.key === 'Backspace' && !e.ctrlKey && !e.shiftKey && !e.altKey) { set(''); return; }
    const c = chordOf(e);
    if (c) set(c);
  }
  const switchPart = (i: number) => (draft?.Target ?? '').split(';').map((s) => s.trim())[i] ?? '';
  function setSwitchPart(i: number, v: string) {
    if (!draft) return;
    const parts = [switchPart(0), switchPart(1)];
    parts[i] = v;
    draft.Target = parts[1] ? `${parts[0]}; ${parts[1]}` : parts[0];
  }

  // ------------------------------------------------------------------ stream deck
  let sd = $state<Candidate[] | null>(null);
  let sdBusy = $state(false);
  let sdError = $state('');
  let sdOneGroup = $state(false);
  let sdDone = $state('');
  const sdGroups = $derived.by(() => {
    const m = new Map<string, Candidate[]>();
    for (const c of sd ?? []) { if (!m.has(c.group)) m.set(c.group, []); m.get(c.group)!.push(c); }
    return [...m.entries()];
  });
  const sdChosen = $derived((sd ?? []).filter((c) => c.selected && c.can_import && c.item));
  async function sdScan() {
    sdBusy = true; sdError = ''; sdDone = '';
    try { sd = await api.streamdeckScan(); } catch (e) { sdError = String(e); sd = null; }
    sdBusy = false;
  }
  async function sdImport() {
    if (!cfg) return;
    let n = 0;
    for (const c of sdChosen) {
      const name = sdOneGroup ? 'Stream Deck' : c.group;
      let g = cfg.Groups.find((x) => x.Id !== PINNED && x.Name === name);
      if (!g) { g = { Id: await api.newId(), Name: name, Collapsed: false, Items: [] }; cfg.Groups.push(g); g = cfg.Groups[cfg.Groups.length - 1]; }
      g.Items.push(snapshot(c.item!));
      c.already_imported = true; c.selected = false;
      n++;
    }
    await saveNow();
    loadTileIcons();
    sdDone = `Added ${n} tile${n === 1 ? '' : 's'}.`;
  }

  // ------------------------------------------------------------------ home assistant
  let haUrl = $state('');
  let haToken = $state('');
  let haFile = $state('');
  let haResult = $state('');
  let haBusy = $state(false);
  let haDefaultFile = $state('');
  const haUsesToken = $derived(!!(S?.HomeAssistantUrl || S?.HomeAssistantToken));
  async function haSave() {
    if (!cfg) return;
    cfg.Settings.HomeAssistantUrl = haUrl.trim() || undefined;
    if (haToken.trim()) { cfg.Settings.HomeAssistantToken = await api.haProtect(haToken.trim()); haToken = ''; }
    cfg.Settings.HomeAssistantCredential = haFile.trim() || undefined;
    await saveNow();
    haResult = 'Saved.';
  }
  async function haForget() {
    if (!cfg) return;
    delete cfg.Settings.HomeAssistantToken;
    delete cfg.Settings.HomeAssistantUrl;
    haUrl = ''; haToken = '';
    await saveNow();
    haResult = 'Address and token removed.';
  }
  async function haTest() {
    haBusy = true; haResult = 'Testing…';
    try { haResult = haToken.trim() ? await api.haTestWith(haUrl, haToken) : await api.haTest(); } catch (e) { haResult = String(e); }
    haBusy = false;
  }

  // ------------------------------------------------------------------ updates
  let upd = $state<DesktopUpdate | null>(null);
  let updState = $state<'idle' | 'checking' | 'none' | 'found' | 'installing' | 'error'>('idle');
  let updMsg = $state('');
  let dataFolder = $state('');
  async function checkUpdate() {
    updState = 'checking'; updMsg = '';
    try { upd = await api.updateCheck(); updState = upd ? 'found' : 'none'; } catch (e) { updState = 'error'; updMsg = String(e); }
  }
  async function installUpdate() {
    updState = 'installing'; updMsg = boot?.installed ? 'Downloading…' : '';
    try { await api.updateInstall(); if (!boot?.installed) updState = 'found'; } catch (e) { updState = 'error'; updMsg = String(e); }
  }

  // ------------------------------------------------------------------ start
  onMount(() => {
    const un: Promise<() => void>[] = [];
    un.push(listen<Config>('config', (e) => { cfg = e.payload; loadTileIcons(); }));
    un.push(listen<string>('section', (e) => go(e.payload)));
    un.push(listen<DesktopUpdate | null>('update', (e) => { upd = e.payload; if (upd && updState !== 'installing') updState = 'found'; }));
    un.push(listen<{ done: number; total: number | null }>('update-progress', (e) => {
      const p = e.payload;
      updMsg = p.total ? `Downloading… ${Math.round((p.done / p.total) * 100)}%` : 'Downloading…';
    }));
    un.push(getCurrentWindow().onThemeChanged(async () => { sys = await api.look(); }));

    (async () => {
      [boot, sys, cfg, monitors, startupOn, dataFolder, haDefaultFile] = await Promise.all([
        api.boot(), api.look(), api.config(), api.monitors(), api.startupEnabled(), api.dataFolder(), api.haCredentialPath(),
      ]);
      haUrl = cfg!.Settings.HomeAssistantUrl ?? '';
      haFile = cfg!.Settings.HomeAssistantCredential ?? '';
      go(new URLSearchParams(location.search).get('section'));
      await tick();
      const w = getCurrentWindow();
      await w.show();
      await w.setFocus();
      loadTileIcons();
    })();
    return () => un.forEach((u) => u.then((f) => f()));
  });
</script>

<svelte:window oncontextmenu={(e) => { if (!(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) e.preventDefault(); }} />

<div class="win" class:dark={sys.dark} style="--accent:{accent}">
  <nav>
    <div class="brand"><img src="/icon.png" alt="" /> Edge Launcher</div>
    {#each NAV as n}
      <button class="nav" class:sel={section === n.id} onclick={() => (section = n.id)}><span class="g">{n.glyph}</span>{n.label}</button>
    {/each}
  </nav>

  <main>
    {#if !cfg || !S}
      <p class="muted">Loading…</p>
    {:else if section === 'general'}
      <h1>General</h1>
      <div class="card">
        <label class="row"><div><b>Start with Windows</b><small>Opens in the tray when you sign in.</small></div>
          <input type="checkbox" class="sw" checked={S.StartWithWindows ?? startupOn} onchange={(e) => { setting('StartWithWindows', e.currentTarget.checked); startupOn = e.currentTarget.checked; }} /></label>
        {#if boot && !boot.installed}<p class="note">This copy isn't installed, so Windows starts it only if it is the copy the sign-in entry points to.</p>{/if}
        <label class="row"><div><b>Open when the pointer rests on the tray icon</b><small>Otherwise click the tray icon (or use a hot corner).</small></div>
          <input type="checkbox" class="sw" checked={S.OpenOnTrayHover} onchange={(e) => setting('OpenOnTrayHover', e.currentTarget.checked)} /></label>
      </div>
      <div class="card">
        <div class="row"><div><b>Close after the pointer leaves</b><small>How long the flyout waits before closing.</small></div>
          <span class="val">{S.CloseDelayMs} ms</span>
          <input type="range" min="0" max="1500" step="50" value={S.CloseDelayMs} oninput={(e) => setting('CloseDelayMs', +e.currentTarget.value, 400)} /></div>
        <div class="row"><div><b>Columns</b><small>Tiles per row.</small></div>
          <span class="val">{S.Columns}</span>
          <input type="range" min="3" max="10" step="1" value={S.Columns} oninput={(e) => setting('Columns', +e.currentTarget.value, 150)} /></div>
        <label class="row"><div><b>Show names under tiles</b></div>
          <input type="checkbox" class="sw" checked={S.ShowLabels} onchange={(e) => setting('ShowLabels', e.currentTarget.checked)} /></label>
      </div>

    {:else if section === 'look'}
      <h1>Look</h1>
      <div class="look">
        <div>
          <h2>Style</h2>
          <div class="styles">
            {#each STYLES as st}
              <button class="pick" class:sel={S.Style === st.name} onclick={() => setting('Style', st.name)}>
                <span class="swatch" style="border-radius:{st.tileRadius}px;font-family:{st.font}">Aa</span>{st.name}
              </button>
            {/each}
          </div>
          <h2>Colours</h2>
          <div class="themes">
            {#each THEMES as th}
              {@const bg = th.tint ?? (th.dark === null ? (sys.dark ? '#202020' : '#eeeeee') : th.dark ? '#202020' : '#eeeeee')}
              <button class="theme" class:sel={S.Theme === th.name} onclick={() => setting('Theme', th.name)} title={th.name}>
                <span class="chip" style="background:{bg}"><i style="background:{th.accent ?? accent}"></i></span>{th.name}
              </button>
            {/each}
          </div>
          <label class="row plain"><div><b>See-through glass</b><small>Blurs the desktop behind the flyout. Off gives a solid panel; Windows' own transparency setting also turns it off.</small></div>
            <input type="checkbox" class="sw" checked={S.Acrylic} onchange={(e) => setting('Acrylic', e.currentTarget.checked)} /></label>
        </div>
        {#if preview}
          <div class="preview-wrap">
            <div class="preview s-{preview.style.name.toLowerCase()}" class:pdark={preview.dark}
              style={Object.entries(preview.vars).map(([k, v]) => `${k}:${v}`).join(';') + `;background:${preview.vars['--solid']}`}>
              <div class="pv-search">Search apps and actions</div>
              <div class="pv-h">Pinned</div>
              <div class="pv-tiles">
                {#each cfg.Groups.flatMap((g) => g.Items).slice(0, 8) as it}
                  <div class="pv-tile">
                    {#if tileIcons[iconKey(it)]}<img src={tileIcons[iconKey(it)]} alt="" />{:else}<span class="pv-glyph">{glyph(it)}</span>{/if}
                    <span>{it.Name}</span>
                  </div>
                {/each}
              </div>
            </div>
            <small class="muted">Open the flyout to see the glass and the open animation.</small>
          </div>
        {/if}
      </div>

    {:else if section === 'corners'}
      <h1>Hot corners</h1>
      <p class="lead">Push the pointer into a marked corner and the flyout opens there. Click a corner to turn it on or off.</p>
      {#if layout}
        <div class="diagram" style="width:{layout.w}px;height:{layout.h}px">
          {#each layout.mons as d}
            <div class="mon" class:primary={d.m.primary} style="left:{d.x}px;top:{d.y}px;width:{d.w - 6}px;height:{d.h - 6}px">
              <div class="mon-label"><b>{d.n}</b> {d.m.label}{d.m.primary && !/main/i.test(d.m.label) ? ' (main)' : ''}</div>
              {#each CORNERS as c}
                <button class="corner c-{c}" class:on={isOn(d.m.id, c)} title="{d.m.label}: {cornerLabel(c)}" aria-label="{d.m.label} {cornerLabel(c)}"
                  onclick={() => toggleCorner(d.m.id, c)}></button>
              {/each}
            </div>
          {/each}
        </div>
        <ul class="spots">
          {#each layout.mons as d}
            {@const on = CORNERS.filter((c) => isOn(d.m.id, c))}
            <li><b>{d.n}</b> {d.m.label}: {on.length ? on.map(cornerLabel).join(', ') : 'none'}</li>
          {/each}
        </ul>
        {#if orphanSpots.length}
          <p class="note">{orphanSpots.length} corner{orphanSpots.length === 1 ? ' is' : 's are'} set on a monitor that isn't connected now. They come back when it is.
            <button class="link" onclick={dropOrphans}>Forget them</button></p>
        {/if}
      {:else}
        <p class="muted">Reading monitors…</p>
      {/if}
      <div class="card">
        <div class="row"><div><b>Wait in the corner</b><small>How long the pointer rests in a corner before it opens. Longer stops it opening by accident.</small></div>
          <span class="val">{S.HotCornerDelayMs} ms</span>
          <input type="range" min="0" max="1000" step="25" value={S.HotCornerDelayMs} oninput={(e) => setting('HotCornerDelayMs', +e.currentTarget.value, 400)} /></div>
      </div>
      <p class="muted small">Corners don't open over a full-screen game or video.</p>

    {:else if section === 'tiles'}
      <h1>Tiles</h1>
      <div class="tiles">
        <div class="tree">
          {#each cfg.Groups as g, gi (g.Id)}
            <div class="grp">
              <div class="grp-h">
                {#if renamingGroup === g.Id}
                  <!-- svelte-ignore a11y_autofocus -->
                  <input class="grp-name" bind:value={groupName} autofocus onblur={() => commitGroupName(g)}
                    onkeydown={(e) => { if (e.key === 'Enter') commitGroupName(g); if (e.key === 'Escape') renamingGroup = null; }} />
                {:else}
                  <span class="grp-title" ondblclick={() => { if (g.Id !== PINNED) { renamingGroup = g.Id; groupName = g.Name; } }} role="presentation">{#if g.Id === PINNED}<span class="g pin">&#xE718;</span>{/if}{g.Name}</span>
                  <span class="tools">
                    <button class="ib" title="Add a tile here" onclick={() => newItem(g.Id)}>&#xE710;</button>
                    {#if g.Id !== PINNED}
                      <button class="ib" title="Rename" onclick={() => { renamingGroup = g.Id; groupName = g.Name; }}>&#xE70F;</button>
                      <button class="ib" title="Move up" disabled={gi <= 1} onclick={() => moveGroup(g, -1)}>&#xE70E;</button>
                      <button class="ib" title="Move down" disabled={gi === cfg.Groups.length - 1} onclick={() => moveGroup(g, 1)}>&#xE70D;</button>
                      <button class="ib" title="Delete group" onclick={() => deleteGroup(g)}>&#xE74D;</button>
                    {/if}
                  </span>
                {/if}
              </div>
              {#each g.Items as it, ii (it.Id)}
                <div class="item" class:sel={draft?.Id === it.Id}>
                  <button class="item-main" onclick={() => editItem(it.Id)}>
                    {#if tileIcons[iconKey(it)]}<img src={tileIcons[iconKey(it)]} alt="" />{:else}<span class="g">{glyph(it)}</span>{/if}
                    <span class="nm">{it.Name}</span>
                  </button>
                  <span class="tools">
                    <button class="ib" title="Move up" disabled={ii === 0} onclick={() => moveItem(g, it, -1)}>&#xE70E;</button>
                    <button class="ib" title="Move down" disabled={ii === g.Items.length - 1} onclick={() => moveItem(g, it, 1)}>&#xE70D;</button>
                  </span>
                </div>
              {:else}
                <div class="empty">No tiles yet</div>
              {/each}
            </div>
          {/each}
          <button class="btn subtle" onclick={addGroup}>&#xE710;&nbsp; New group</button>
        </div>

        <div class="editor">
          {#if !draft}
            <div class="blank">
              <p>Pick a tile on the left to change it, or add one.</p>
              <button class="btn accent" onclick={() => newItem()}>Add a tile</button>
              <p class="muted small">You can also drop files or shortcuts from Explorer onto the open flyout.</p>
            </div>
          {:else}
            <div class="ed-head">
              <div class="big-icon">{#if draftIcon}<img src={draftIcon} alt="" />{:else}<span class="g">{glyph(draft)}</span>{/if}</div>
              <div><h2>{draftNew ? 'New tile' : draft.Name || 'Tile'}</h2><small class="muted">{KINDS.find((k) => k.kind === draft!.Kind)?.label ?? draft.Kind}</small></div>
            </div>
            <div class="form">
              <label>Name<input bind:value={draft.Name} placeholder="What the tile says" /></label>
              <label>Does<select bind:value={draft.Kind}>
                {#each KINDS as k}<option value={k.kind}>{k.label}</option>{/each}
              </select></label>

              {#if draft.Kind === 'App'}
                <label>Program, file or folder<span class="with">
                  <input bind:value={draft.Target} placeholder="C:\Program Files\…\app.exe, a document, a folder or shell:AppsFolder\…" />
                  <button class="btn" onclick={() => browseTarget(false)}>File…</button><button class="btn" onclick={() => browseTarget(true)}>Folder…</button></span></label>
                <label>Arguments<input bind:value={draft.Arguments} placeholder="Optional" /></label>
                <label>Start in<input bind:value={draft.WorkingDir} placeholder="Optional working folder" /></label>
                <label class="check"><input type="checkbox" bind:checked={draft.RunAsAdmin} /> Always run as administrator</label>
                <div class="field"><span>Window position</span>
                  {#if draft.Placement}
                    <span class="with"><span class="mono">{draft.Placement.Width}×{draft.Placement.Height} at {draft.Placement.X}, {draft.Placement.Y}{draft.Placement.Title ? ` · "${draft.Placement.Title}"` : ''}</span>
                      <button class="btn" onclick={() => { if (draft) delete draft.Placement; }}>Forget</button></span>
                  {:else}
                    <small class="muted">None. Open the app, put its window where you want it, then use "Remember window position" on the tile's right-click menu.</small>
                  {/if}
                </div>
              {:else if draft.Kind === 'Url'}
                <label>Web address<input bind:value={draft.Target} placeholder="https://…" /></label>
              {:else if draft.Kind === 'Hotkey'}
                <label>Shortcut<input class="capture" value={draft.Target} readonly placeholder="Click here and press the keys" onkeydown={(e) => captureInto(e, (v) => (draft!.Target = v))} /></label>
                <small class="muted">Sent to the window you were using before the flyout opened. Backspace clears it.</small>
              {:else if draft.Kind === 'HotkeySwitch'}
                <label>First press<input class="capture" value={switchPart(0)} readonly placeholder="Click here and press the keys" onkeydown={(e) => captureInto(e, (v) => setSwitchPart(0, v))} /></label>
                <label>Second press<input class="capture" value={switchPart(1)} readonly placeholder="Click here and press the keys" onkeydown={(e) => captureInto(e, (v) => setSwitchPart(1, v))} /></label>
              {:else if draft.Kind === 'Text'}
                <label>Text to type<textarea rows="5" bind:value={draft.Target}></textarea></label>
                <label class="check"><input type="checkbox" bind:checked={draft.AppendEnter} /> Press Enter afterwards</label>
              {:else if draft.Kind === 'Macro' || draft.Kind === 'MacroToggle'}
                <label>{draft.Kind === 'MacroToggle' ? 'First press' : 'Macro'}<textarea rows="5" class="mono" bind:value={draft.Target} placeholder={'{{ctrl}}c{{delay:100}}…'}></textarea></label>
                {#if draft.Kind === 'MacroToggle'}<label>Second press<textarea rows="5" class="mono" bind:value={draft.Alternate}></textarea></label>{/if}
                <label>Delay between steps (ms)<input type="number" min="0" max="2000" bind:value={draft.KeyDelayMs} /></label>
              {:else if draft.Kind === 'Media'}
                <label>Key<select bind:value={draft.Target}>{#each MEDIA as [v, l]}<option value={v}>{l}</option>{/each}</select></label>
              {:else if draft.Kind === 'Zoom'}
                <label>Control<select bind:value={draft.Target}>{#each ZOOM as [v, l]}<option value={v}>{l}</option>{/each}</select></label>
              {:else if draft.Kind === 'HomeAssistant'}
                <label>Entity<input bind:value={draft.Target} placeholder="switch.office_pc" /></label>
                <label>Service<input bind:value={draft.Arguments} placeholder="Optional, e.g. button.press. Empty switches it on and off." /></label>
              {:else}
                <label>Target<input bind:value={draft.Target} /></label>
              {/if}

              <label>Icon<span class="with">
                <input bind:value={draft.Icon} placeholder="Automatic" />
                <button class="btn" onclick={browseIcon}>Browse…</button>
                {#if draft.Icon}<button class="btn" onclick={() => { if (draft) draft.Icon = undefined; }}>Automatic</button>{/if}</span></label>
              <label>Group<select bind:value={draftGroup}>
                {#each cfg.Groups as g}<option value={g.Id}>{g.Name}</option>{/each}
              </select></label>
            </div>
            <div class="actions">
              <button class="btn accent" disabled={!draftValid} onclick={saveDraft}>{draftNew ? 'Add tile' : 'Save'}</button>
              <button class="btn" onclick={() => (draft = null)}>Close</button>
              <span class="spacer"></span>
              <button class="btn danger" onclick={removeDraft}>{draftNew ? 'Discard' : 'Remove tile'}</button>
            </div>
          {/if}
        </div>
      </div>

    {:else if section === 'streamdeck'}
      <h1>Stream Deck import</h1>
      <p class="lead">Turns buttons from your Stream Deck profiles into tiles. Buttons that need Stream Deck itself (plugins, folders, multi-actions) are listed but can't come across.</p>
      <div class="bar">
        <button class="btn accent" onclick={sdScan} disabled={sdBusy}>{sd ? 'Scan again' : 'Read my Stream Deck profiles'}</button>
        {#if sd}
          <label class="check"><input type="checkbox" bind:checked={sdOneGroup} /> Put them all in one group called "Stream Deck"</label>
          <span class="spacer"></span>
          <button class="btn accent" disabled={!sdChosen.length} onclick={sdImport}>Add {sdChosen.length} tile{sdChosen.length === 1 ? '' : 's'}</button>
        {/if}
      </div>
      {#if sdBusy}<p class="muted">Reading profiles…</p>{/if}
      {#if sdError}<p class="err">{sdError}</p>{/if}
      {#if sdDone}<p class="ok">{sdDone}</p>{/if}
      {#if sd}
        <p class="muted small">{sd.length} buttons, {sd.filter((c) => c.can_import).length} can be added, {sd.filter((c) => c.already_imported).length} already added.</p>
        {#each sdGroups as [name, list]}
          <div class="card sd">
            <h2>{name}</h2>
            {#each list as c}
              <label class="sd-row" class:off={!c.can_import}>
                <input type="checkbox" bind:checked={c.selected} disabled={!c.can_import} />
                {#if c.image_path}<img alt="" use:sdIcon={c.image_path} />{:else}<span class="g ph">&#xE7F4;</span>{/if}
                <span class="sd-t"><b>{c.title || '(no title)'}</b><small>{c.can_import ? c.detail : (c.reason ?? c.detail)}{c.already_imported ? ' · already added' : ''}</small></span>
              </label>
            {/each}
          </div>
        {/each}
      {/if}

    {:else if section === 'ha'}
      <h1>Home Assistant</h1>
      <p class="lead">Home Assistant tiles show whether a switch is on and turn it on or off. Edge Launcher needs your Home Assistant address and a long-lived access token (your profile page in Home Assistant, Security tab).</p>
      <div class="card form">
        <label>Address<input bind:value={haUrl} placeholder="http://192.168.1.10:8123" /></label>
        <label>Long-lived token<input type="password" bind:value={haToken} placeholder={S.HomeAssistantToken ? 'Saved (type a new one to replace it)' : 'Paste the token'} autocomplete="off" /></label>
        <small class="muted">The token is stored encrypted for your Windows account (DPAPI) in config.json.</small>
        <div class="actions">
          <button class="btn accent" onclick={haSave}>Save</button>
          <button class="btn" onclick={haTest} disabled={haBusy}>Test</button>
          {#if haUsesToken}<button class="btn" onclick={haForget}>Forget address and token</button>{/if}
        </div>
        {#if haResult}<p class:err={/fail|error|couldn|no |not /i.test(haResult)}>{haResult}</p>{/if}
      </div>
      <details class="card">
        <summary>Use a PowerShell credential file instead</summary>
        <p class="muted small">The 1.0 way: a file made with <span class="mono">Export-Clixml</span> holding the address as the user name and the token as the password. Used only when no address and token are saved above.</p>
        <label class="form">Credential file<input bind:value={haFile} placeholder={haDefaultFile} /></label>
        <div class="actions"><button class="btn" onclick={haSave}>Save</button></div>
      </details>

    {:else if section === 'app'}
      <h1>Updates and about</h1>
      <div class="card about">
        <img src="/icon.png" alt="" />
        <div>
          <h2>Edge Launcher {boot?.version}</h2>
          <small class="muted">{boot?.installed ? 'Installed' : 'Running from a build folder (not installed)'}{boot?.isOverride ? ' · separate data folder' : ''}</small>
        </div>
      </div>
      <div class="card">
        <div class="row"><div><b>Updates</b>
          <small>
            {#if updState === 'checking'}Checking…
            {:else if updState === 'none'}You have the latest version.
            {:else if updState === 'found' && upd}Version {upd.version} is ready.
            {:else if updState === 'installing'}{updMsg || 'Starting the installer…'}
            {:else if updState === 'error'}<span class="err">{updMsg}</span>
            {:else}Checks once a day.{/if}
          </small></div>
          {#if updState === 'found' && upd}
            <button class="btn accent" onclick={installUpdate}>{boot?.installed ? 'Update now' : 'Download'}</button>
          {:else}
            <button class="btn" onclick={checkUpdate} disabled={updState === 'checking' || updState === 'installing'}>Check for updates</button>
          {/if}
        </div>
        {#if upd?.notes}<pre class="notes">{upd.notes}</pre>{/if}
      </div>
      <div class="card">
        <div class="row"><div><b>Data folder</b><small class="mono">{dataFolder}</small></div>
          <button class="btn" onclick={() => api.openPath(dataFolder)}>Open</button></div>
        <div class="row"><div><b>Source and releases</b><small>github.com/mversion/edgelauncher</small></div>
          <button class="btn" onclick={() => api.openPath('https://github.com/mversion/edgelauncher')}>Open</button></div>
      </div>
    {/if}
  </main>
</div>

<script lang="ts" module>
  // Stream Deck key images are files; load them through the icon command (data URLs).
  import { invoke as inv } from '@tauri-apps/api/core';
  export function sdIcon(img: HTMLImageElement, path: string) {
    inv<string | null>('icon', { custom: path, kind: 'App', target: '', size: 32 }).then((u) => { if (u) img.src = u; }).catch(() => {});
  }
</script>

<style>
  :global(html), :global(body) { margin: 0; height: 100%; background: transparent; overflow: hidden; }
  :global(*) { box-sizing: border-box; }
  .win {
    --text: #1a1a1a; --text-2: #5d5d5d; --card: rgba(255, 255, 255, .7); --card-2: rgba(255, 255, 255, .5); --stroke: rgba(0, 0, 0, .08);
    --field: rgba(255, 255, 255, .85); --hover: rgba(0, 0, 0, .04); --nav-sel: rgba(0, 0, 0, .05);
    display: grid; grid-template-columns: 260px 1fr; height: 100vh; color: var(--text); color-scheme: light;
    font: 14px/1.4 "Segoe UI Variable Text", "Segoe UI", sans-serif; user-select: none;
  }
  .win.dark {
    color-scheme: dark;
    --text: #fff; --text-2: rgba(255, 255, 255, .7); --card: rgba(255, 255, 255, .05); --card-2: rgba(255, 255, 255, .035); --stroke: rgba(255, 255, 255, .08);
    --field: rgba(255, 255, 255, .06); --hover: rgba(255, 255, 255, .06); --nav-sel: rgba(255, 255, 255, .07);
  }
  .g, .ib, .tools button { font-family: "Segoe Fluent Icons", "Segoe MDL2 Assets"; }
  nav { padding: 14px 10px; display: flex; flex-direction: column; gap: 2px; }
  .brand { display: flex; align-items: center; gap: 10px; padding: 4px 12px 18px; font-size: 13px; }
  .brand img { width: 18px; height: 18px; }
  .nav { display: flex; align-items: center; gap: 14px; text-align: left; border: 0; background: none; color: inherit; font: inherit; padding: 9px 12px; border-radius: 5px; position: relative; cursor: default; }
  .nav:hover { background: var(--hover); }
  .nav.sel { background: var(--nav-sel); }
  .nav.sel::before { content: ''; position: absolute; left: 0; top: 10px; bottom: 10px; width: 3px; border-radius: 2px; background: var(--accent); }
  .nav .g { font-size: 16px; width: 18px; text-align: center; }
  main { overflow-y: auto; overflow-x: hidden; padding: 22px 36px 40px 28px; min-width: 0; }
  h1 { font: 600 28px/1.2 "Segoe UI Variable Display", "Segoe UI", sans-serif; margin: 6px 0 20px; }
  h2 { font-size: 14px; font-weight: 600; margin: 18px 0 8px; }
  .lead { margin: -8px 0 18px; color: var(--text-2); max-width: 720px; }
  .muted { color: var(--text-2); }
  .small { font-size: 12px; }
  .mono { font-family: "Cascadia Mono", Consolas, monospace; font-size: 12px; }
  .note { font-size: 12px; color: var(--text-2); margin: 0; padding: 8px 16px; }
  .err { color: #e0453a; }
  .ok { color: #3fae5a; }
  .card { background: var(--card); border: 1px solid var(--stroke); border-radius: 7px; margin-bottom: 10px; }
  .row { display: flex; align-items: center; gap: 14px; padding: 14px 18px; min-height: 62px; }
  .card .row + .row { border-top: 1px solid var(--stroke); }
  .row > div:first-child { flex: 1; display: flex; flex-direction: column; }
  .row small { color: var(--text-2); font-size: 12px; }
  .row.plain { padding: 16px 0; }
  .val { font-variant-numeric: tabular-nums; color: var(--text-2); min-width: 60px; text-align: right; }
  input[type='range'] { width: 220px; accent-color: var(--accent); }
  input.sw { appearance: none; width: 40px; height: 20px; border-radius: 10px; border: 1px solid var(--text-2); position: relative; margin: 0; flex: none; }
  input.sw::after { content: ''; position: absolute; width: 12px; height: 12px; border-radius: 50%; background: var(--text-2); top: 3px; left: 3px; transition: left .15s cubic-bezier(.2, .8, .2, 1); }
  input.sw:checked { background: var(--accent); border-color: var(--accent); }
  input.sw:checked::after { left: 23px; background: #fff; }
  .win.dark input.sw:checked::after { background: #000; }
  input:not([type]), input[type='password'], input[type='number'], select, textarea {
    font: inherit; color: inherit; background: var(--field); border: 1px solid var(--stroke); border-bottom-color: var(--text-2);
    border-radius: 4px; padding: 6px 10px; width: 100%; user-select: text;
  }
  input:focus, select:focus, textarea:focus { outline: none; border-bottom: 2px solid var(--accent); }
  select option { background: Canvas; color: CanvasText; }
  textarea { resize: vertical; }
  .btn { font: inherit; color: inherit; background: var(--card); border: 1px solid var(--stroke); border-radius: 4px; padding: 5px 14px; min-height: 32px; white-space: nowrap; }
  .btn:hover:not(:disabled) { background: var(--hover); }
  .btn:disabled { opacity: .45; }
  .btn.accent { background: var(--accent); color: #fff; border-color: transparent; }
  .win.dark .btn.accent { color: #000; }
  .btn.accent:hover:not(:disabled) { filter: brightness(1.08); background: var(--accent); }
  .btn.danger { color: #e0453a; }
  .btn.subtle { background: none; border: 0; text-align: left; font-family: inherit; margin-top: 6px; }
  .link { background: none; border: 0; color: var(--accent); font: inherit; padding: 0 4px; text-decoration: underline; }
  .ib { background: none; border: 0; color: inherit; width: 28px; height: 28px; border-radius: 4px; font-size: 12px; }
  .ib:hover:not(:disabled) { background: var(--hover); }
  .ib:disabled { opacity: .3; }
  .check { display: flex; align-items: center; gap: 8px; }
  .spacer { flex: 1; }

  /* look */
  .look { display: grid; grid-template-columns: minmax(0, 1fr) minmax(220px, 280px); gap: 28px; }
  @media (max-width: 960px) { .look { grid-template-columns: minmax(0, 1fr); } .preview-wrap { padding-top: 0; max-width: 340px; } }
  .styles { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
  .pick { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 12px 6px; background: var(--card); border: 1px solid var(--stroke); border-radius: 7px; color: inherit; font: inherit; }
  .pick .swatch { width: 46px; height: 46px; display: grid; place-items: center; background: var(--hover); border: 1px solid var(--stroke); font-size: 16px; }
  .pick.sel, .theme.sel { outline: 2px solid var(--accent); outline-offset: -1px; }
  .themes { display: grid; grid-template-columns: repeat(auto-fill, minmax(104px, 1fr)); gap: 8px; }
  .theme { display: flex; align-items: center; gap: 8px; padding: 8px; background: var(--card); border: 1px solid var(--stroke); border-radius: 7px; color: inherit; font: inherit; font-size: 13px; }
  .chip { width: 24px; height: 24px; border-radius: 50%; display: grid; place-items: center; border: 1px solid var(--stroke); flex: none; }
  .chip i { width: 10px; height: 10px; border-radius: 50%; }
  .preview-wrap { display: flex; flex-direction: column; gap: 8px; padding-top: 40px; }
  .preview { color: var(--text); font-family: var(--font); border-radius: 8px; padding: 10px; border: var(--root-border-w) solid var(--root-border); box-shadow: 0 8px 28px rgba(0, 0, 0, .3); }
  .preview.s-mono { border-radius: 0; }
  .preview.s-mono .pv-tile { outline: 1px dashed var(--text-3); outline-offset: -3px; }
  .pv-search { background: var(--field); border-radius: 5px; padding: 6px 10px; font-size: 12px; color: var(--text-3); margin-bottom: 8px; }
  .pv-h { font-size: 12px; font-weight: 600; margin: 4px 4px 6px; }
  .pv-tiles { display: grid; grid-template-columns: repeat(4, 1fr); gap: 2px; }
  .pv-tile { display: flex; flex-direction: column; align-items: center; gap: 4px; padding: 8px 2px; border-radius: var(--tile-radius); background: var(--tile-rest); border: var(--tile-border-w) solid var(--tile-border); font-size: 10.5px; color: var(--text-2); }
  .pv-tile span { max-width: 62px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pv-tile img { width: 28px; height: 28px; }
  .pv-glyph { font-family: "Segoe Fluent Icons"; width: 28px; height: 28px; display: grid; place-items: center; border-radius: var(--glyph-radius); background: var(--glyph-bg); color: var(--accent); }

  /* hot corners */
  .diagram { position: relative; margin: 8px 0 16px; }
  .mon { position: absolute; background: var(--card); border: 1px solid var(--stroke); border-radius: 6px; }
  .mon.primary { border-color: color-mix(in srgb, var(--accent) 60%, transparent); }
  .mon-label { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center; font-size: 12px; padding: 18px; color: var(--text-2); }
  .mon-label b { font-size: 22px; color: var(--text); font-weight: 600; }
  .mon-label small { font-size: 11px; opacity: .8; }
  .corner { position: absolute; width: 22px; height: 22px; border: 2px solid var(--text-2); background: transparent; padding: 0; opacity: .55; }
  .corner:hover { opacity: 1; }
  .corner.on { background: var(--accent); border-color: var(--accent); opacity: 1; }
  .c-TopLeft { left: 5px; top: 5px; border-radius: 6px 2px 2px 2px; }
  .c-TopRight { right: 5px; top: 5px; border-radius: 2px 6px 2px 2px; }
  .c-BottomLeft { left: 5px; bottom: 5px; border-radius: 2px 2px 2px 6px; }
  .c-BottomRight { right: 5px; bottom: 5px; border-radius: 2px 2px 6px 2px; }
  .spots { margin: 0 0 16px; padding-left: 18px; color: var(--text-2); font-size: 13px; }

  /* tiles */
  .tiles { display: grid; grid-template-columns: minmax(220px, 300px) minmax(0, 1fr); gap: 16px; align-items: start; }
  .tree { background: var(--card); border: 1px solid var(--stroke); border-radius: 7px; padding: 6px; max-height: calc(100vh - 160px); overflow-y: auto; }
  .pin { font-size: 12px; margin-right: 8px; color: var(--accent); }
  .grp + .grp { margin-top: 6px; }
  .grp-h { display: flex; align-items: center; padding: 4px 4px 4px 8px; font-weight: 600; min-height: 34px; }
  .grp-title { flex: 1; }
  .grp-name { flex: 1; }
  .tools { display: flex; opacity: 0; }
  .grp-h:hover .tools, .item:hover .tools, .item.sel .tools { opacity: 1; }
  .item { display: flex; align-items: center; border-radius: 4px; }
  .item:hover { background: var(--hover); }
  .item.sel { background: var(--nav-sel); }
  .item-main { flex: 1; display: flex; align-items: center; gap: 10px; background: none; border: 0; color: inherit; font: inherit; padding: 5px 8px 5px 16px; text-align: left; min-width: 0; }
  .item-main img, .item-main .g { width: 20px; height: 20px; flex: none; font-size: 15px; display: grid; place-items: center; }
  .nm { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .empty { font-size: 12px; color: var(--text-2); padding: 4px 16px 6px; }
  .editor { background: var(--card); border: 1px solid var(--stroke); border-radius: 7px; padding: 18px 20px; min-height: 300px; }
  .blank { display: flex; flex-direction: column; align-items: flex-start; gap: 10px; }
  .blank p { margin: 0; }
  .ed-head { display: flex; align-items: center; gap: 14px; margin-bottom: 14px; }
  .ed-head h2 { margin: 0; font-size: 18px; }
  .big-icon { width: 52px; height: 52px; display: grid; place-items: center; border-radius: 10px; background: var(--hover); }
  .big-icon img { width: 36px; height: 36px; }
  .big-icon .g { font-size: 24px; color: var(--accent); }
  .form { display: flex; flex-direction: column; gap: 12px; }
  .card.form { padding: 16px 18px; }
  .form label:not(.check), .field { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  .with { display: flex; gap: 6px; align-items: center; }
  .capture { cursor: default; }
  .actions { display: flex; gap: 8px; margin-top: 16px; align-items: center; }

  /* stream deck */
  .bar { display: flex; align-items: center; gap: 16px; margin-bottom: 10px; }
  .card.sd { padding: 4px 8px 8px; }
  .card.sd h2 { margin: 10px 10px 6px; }
  .sd-row { display: flex; align-items: center; gap: 10px; padding: 5px 10px; border-radius: 4px; }
  .sd-row:hover { background: var(--hover); }
  .sd-row.off { opacity: .55; }
  .sd-row img, .sd-row .ph { width: 28px; height: 28px; border-radius: 4px; flex: none; display: grid; place-items: center; }
  .sd-t { display: flex; flex-direction: column; min-width: 0; }
  .sd-t small { color: var(--text-2); font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* about */
  .about { display: flex; align-items: center; gap: 16px; padding: 16px 18px; }
  .about img { width: 48px; height: 48px; }
  .about h2 { margin: 0; font-size: 18px; }
  .notes { white-space: pre-wrap; font: 12px/1.5 "Segoe UI", sans-serif; margin: 0; padding: 0 18px 14px; color: var(--text-2); }
  details.card { padding: 12px 18px; }
  details summary { cursor: default; }
</style>
