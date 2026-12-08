<script lang="ts">
  // The flyout. Rust places the window (cloaked) and sends "open"; this page starts the open
  // animation and calls `ready` once a few frames have drawn, and only then is it uncloaked.
  // It reports its size, so the window always fits the tiles.
  import { onMount, tick } from 'svelte';
  import { flip } from 'svelte/animate';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { api, snapshot } from '$lib/api';
  import { computeLook, glyph, tooltip } from '$lib/look';
  import { PINNED, type Boot, type Config, type Group, type Item, type SystemLook } from '$lib/types';

  const TILE = 76;
  const MAX_LIST = 620;

  let cfg = $state<Config | null>(null);
  let boot = $state<Boot | null>(null);
  let sys = $state<SystemLook>({ dark: true, transparency: true, accentDark: '#99ebff', accentLight: '#005fb8' });
  let icons = $state<Record<string, string | null>>({});
  let ha = $state<Record<string, string>>({});
  let query = $state('');
  let keepOpen = $state(false);
  let fromTop = $state(false);
  let update = $state<{ version: string } | null>(null);
  let updating = $state('');
  let renaming = $state<string | null>(null);
  let renameText = $state('');
  let dropGroup = $state<string | null>(null);

  let root: HTMLDivElement;
  let list: HTMLDivElement;
  let inner: HTMLDivElement;
  let search: HTMLInputElement;
  let moreBtn: HTMLButtonElement;
  let generation = 0;

  const look = $derived(cfg ? computeLook(cfg.Settings, sys, boot?.styleOverride, boot?.themeOverride) : null);
  const cols = $derived(Math.min(10, Math.max(3, cfg?.Settings.Columns ?? 5)));
  const width = $derived(cols * TILE + 24 + 12);

  const iconKey = (it: Item) => `${it.Icon ?? ''}|${it.Kind}|${it.Target}`;
  const matches = (it: Item, q: string) => !q || it.Name.toLowerCase().includes(q) || it.Target.toLowerCase().includes(q);

  // groups as shown: filtered by the search, with a running tile index for the cascade
  const shown = $derived.by(() => {
    if (!cfg) return [];
    const q = query.trim().toLowerCase();
    let i = 0;
    return cfg.Groups.map((g) => {
      const items = g.Items.filter((it) => matches(it, q));
      const hidden = q.length > 0 && items.length === 0;
      const order = g.Collapsed || hidden ? [] : items.map(() => Math.min(24, i++));
      return { g, items, hidden, order };
    });
  });

  // ------------------------------------------------------------------ data
  async function save() {
    if (cfg) await api.save(snapshot(cfg));
  }

  async function loadIcons() {
    if (!cfg) return;
    const todo = cfg.Groups.flatMap((g) => g.Items).filter((it) => !(iconKey(it) in icons));
    await Promise.all(todo.map(async (it) => {
      const k = iconKey(it);
      icons[k] = null;
      icons[k] = await api.icon(it.Icon, it.Kind, it.Target).catch(() => null);
    }));
  }

  async function applyLook() {
    if (!look) return;
    await api.backdrop(look.dark, look.tint, look.acrylic, look.style.round);
  }

  /** Natural height: header and padding, plus the list up to its maximum. */
  function reportSize() {
    if (!root || !list || !inner) return;
    const chrome = root.offsetHeight - list.offsetHeight;
    const h = chrome + Math.min(inner.offsetHeight, MAX_LIST);
    invoke('set_size', { width, height: h });
  }

  // ------------------------------------------------------------------ open / close
  function onOpen(p: { fromTop: boolean; sticky: boolean; generation: number }) {
    generation = p.generation;
    fromTop = p.fromTop;
    renaming = null;
    if (query) query = '';
    root.classList.remove('on', 'closing');
    root.classList.toggle('top', p.fromTop);
    list.scrollTop = 0;
    void root.offsetWidth;
    // Start the animation while still cloaked and reveal only once WebView2 has drawn its first
    // frames: revealing straight away showed the empty glass for ~4 frames before any content.
    requestAnimationFrame(() => {
      root.classList.add('on');
      requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => {
        invoke('ready', { generation: p.generation });
        if (cfg?.Groups.some((g) => g.Items.some((i) => i.Kind === 'HomeAssistant'))) api.haRefresh().catch(() => {});
      })));
    });
    invoke<boolean>('keep_open').then((k) => (keepOpen = k));
  }

  function onClose(p: { instant: boolean; generation: number }) {
    keepOpen = false;
    search?.blur();
    if (p.instant) {
      root.classList.remove('on', 'closing');
      query = '';
      return;
    }
    root.classList.add('closing');
    setTimeout(() => {
      invoke('closed', { generation: p.generation });
      root.classList.remove('on', 'closing');
      query = '';
    }, 90);
  }

  function close() { invoke('close_flyout', { instant: false }); }

  // ------------------------------------------------------------------ tiles
  function groupOf(id: string): Group | undefined { return cfg?.Groups.find((g) => g.Items.some((i) => i.Id === id)); }

  function run(it: Item, admin = false) { api.run(it.Id, admin); }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      if (drag) { cancelDrag(); return; }
      if (renaming) return;
      e.preventDefault();
      close();
    }
  }

  function onSearchKey(e: KeyboardEvent) {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    const first = shown.filter((s) => !s.hidden && !s.g.Collapsed).flatMap((s) => s.items)[0];
    if (first) run(first);
  }

  function toggleKeepOpen() {
    invoke<boolean>('set_keep_open', { on: !keepOpen }).then((k) => (keepOpen = k));
  }

  function moreMenu() {
    const r = moreBtn.getBoundingClientRect();
    invoke('more_menu', { x: r.left, y: r.bottom + 2 });
  }

  function toggleGroup(g: Group) {
    if (g.Id === PINNED || renaming === g.Id) return;
    g.Collapsed = !g.Collapsed;
    save();
  }

  async function beginRename(id: string) {
    const g = cfg?.Groups.find((x) => x.Id === id);
    if (!g) return;
    renameText = g.Name;
    renaming = id;
    invoke('hold', { on: true });
    await getCurrentWindow().setFocus().catch(() => {});
    await tick();
    const box = document.querySelector<HTMLInputElement>('.rename');
    box?.focus();
    box?.select();
  }

  function endRename(commit: boolean) {
    if (!renaming) return;
    const g = cfg?.Groups.find((x) => x.Id === renaming);
    if (commit && g && renameText.trim()) { g.Name = renameText.trim(); save(); }
    renaming = null;
    invoke('hold', { on: false });
  }

  // ------------------------------------------------------------------ drag to reorder and pin
  // Pointer events, not HTML drag and drop (which WebView2 gives up when the window takes file
  // drops). The tile moves live through the list as the pointer passes over places.
  type Drag = { id: string; from: string; index: number; x0: number; y0: number; active: boolean; last: [number, number]; x: number; y: number; moved: boolean };
  let drag = $state<Drag | null>(null);
  let pressId: string | null = null;

  function down(e: PointerEvent, it: Item) {
    if (e.button !== 0) return;
    pressId = it.Id;
    const g = groupOf(it.Id)!;
    drag = { id: it.Id, from: g.Id, index: g.Items.findIndex((x) => x.Id === it.Id), x0: e.clientX, y0: e.clientY, active: false, last: [e.clientX, e.clientY], x: e.clientX, y: e.clientY, moved: false };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function move(e: PointerEvent) {
    if (!drag || !cfg) return;
    drag.x = e.clientX;
    drag.y = e.clientY;
    if (!drag.active) {
      if (query || Math.abs(e.clientX - drag.x0) < 4 && Math.abs(e.clientY - drag.y0) < 4) return;
      drag.active = true;
      pressId = null;
      invoke('hold', { on: true });
    }
    autoScroll(e.clientY);
    // A move reflows the sections, sliding other content under a pointer that hasn't moved;
    // acting on that would bounce the tile back and forth, so wait for the pointer to travel.
    if (Math.abs(e.clientX - drag.last[0]) + Math.abs(e.clientY - drag.last[1]) < 6 && drag.moved) return;
    const spot = placeAt(e.clientX, e.clientY);
    if (!spot) return;
    const from = groupOf(drag.id)!;
    const cur = from.Items.findIndex((x) => x.Id === drag!.id);
    const to = cfg.Groups.find((g) => g.Id === spot.group)!;
    if (from === to) {
      const idx = Math.min(spot.index, from.Items.length - 1);
      if (idx === cur) return;
      const [it] = from.Items.splice(cur, 1);
      from.Items.splice(idx, 0, it);
    } else {
      const [it] = from.Items.splice(cur, 1);
      to.Items.splice(Math.min(spot.index, to.Items.length), 0, it);
      if (to.Collapsed) to.Collapsed = false;
    }
    drag.last = [e.clientX, e.clientY];
    drag.moved = true;
  }

  /** Group and index under the pointer: a tile slot, a group's empty space, or its header (end). */
  function placeAt(x: number, y: number): { group: string; index: number } | null {
    const el = document.elementFromPoint(x, y) as HTMLElement | null;
    const head = el?.closest<HTMLElement>('.gh');
    if (head?.dataset.group) {
      const g = cfg!.Groups.find((g) => g.Id === head.dataset.group);
      return g ? { group: g.Id, index: groupOf(drag?.id ?? '') === g ? g.Items.length - 1 : g.Items.length } : null;
    }
    const tiles = el?.closest<HTMLElement>('.tiles');
    if (!tiles?.dataset.group) return null;
    const r = tiles.getBoundingClientRect();
    const col = Math.max(0, Math.min(cols - 1, Math.floor((x - r.left) / TILE)));
    const row = Math.max(0, Math.floor((y - r.top) / TILE));
    return { group: tiles.dataset.group, index: row * cols + col };
  }

  function autoScroll(y: number) {
    const r = list.getBoundingClientRect();
    if (y < r.top + 24 && y > r.top - 40) list.scrollTop -= 8;
    else if (y > r.bottom - 24 && y < r.bottom + 40) list.scrollTop += 8;
  }

  function up(e: PointerEvent, it: Item) {
    const d = drag;
    drag = null;
    if (!d) return;
    if (!d.active) {
      if (pressId === it.Id) run(it, e.ctrlKey && e.shiftKey);
      pressId = null;
      return;
    }
    invoke('hold', { on: false });
    const outside = e.clientX < 0 || e.clientY < 0 || e.clientX > window.innerWidth || e.clientY > window.innerHeight;
    if (outside) { revert(d); return; }
    const now = groupOf(d.id);
    const moved = now?.Items.find((x) => x.Id === d.id);
    if (now && moved) {
      if (now.Id === PINNED && d.from !== PINNED) moved.HomeGroup = d.from;
      else if (now.Id !== PINNED) delete moved.HomeGroup;
    }
    save();
  }

  function revert(d: Drag) {
    const now = groupOf(d.id);
    const origin = cfg?.Groups.find((g) => g.Id === d.from);
    if (!now || !origin) return;
    const [it] = now.Items.splice(now.Items.findIndex((x) => x.Id === d.id), 1);
    origin.Items.splice(Math.min(d.index, origin.Items.length), 0, it);
  }

  function cancelDrag() {
    if (drag?.active) { invoke('hold', { on: false }); revert(drag); }
    drag = null;
  }

  const dragItem = $derived(drag?.active ? cfg?.Groups.flatMap((g) => g.Items).find((i) => i.Id === drag!.id) : undefined);

  // ------------------------------------------------------------------ files dropped from Explorer
  async function dropFiles(paths: string[], x: number, y: number) {
    if (!cfg || !paths.length) return;
    const spot = placeAt(x, y);
    const g = cfg.Groups.find((g) => g.Id === spot?.group) ?? cfg.Groups.find((g) => g.Id !== PINNED) ?? cfg.Groups[0];
    const added = await api.itemsFromPaths(paths);
    g.Items.splice(Math.min(spot?.index ?? g.Items.length, g.Items.length), 0, ...added);
    await save();
    loadIcons();
  }

  // ------------------------------------------------------------------ start
  onMount(() => {
    const unlisten: Promise<() => void>[] = [];
    const on = <T,>(ev: string, f: (p: T) => void) => unlisten.push(listen<T>(ev, (e) => f(e.payload)));
    on('open', onOpen);
    on('close', onClose);
    on('focus-search', () => setTimeout(() => search?.focus(), 0));
    on<Config>('config', (c) => { if (!drag?.active) { cfg = c; loadIcons(); } });
    on<Record<string, string>>('ha', (m) => (ha = { ...ha, ...m }));
    on<{ version: string } | null>('update', (u) => (update = u));
    on<{ done: number; total: number | null }>('update-progress', (p) => {
      updating = p.total ? `Downloading… ${Math.round((p.done / p.total) * 100)}%` : 'Downloading…';
    });
    on<string>('rename-group', (id) => setTimeout(() => beginRename(id), 50));
    unlisten.push(getCurrentWindow().onThemeChanged(async () => { sys = await api.look(); }));
    unlisten.push(getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === 'over') {
        const s = placeAt(p.position.x / devicePixelRatio, p.position.y / devicePixelRatio);
        dropGroup = s?.group ?? null;
      } else if (p.type === 'drop') {
        dropGroup = null;
        dropFiles(p.paths, p.position.x / devicePixelRatio, p.position.y / devicePixelRatio);
      } else if (p.type === 'leave') dropGroup = null;
    }));

    // The page's elements exist only once the config and look have loaded ({#if look}).
    const ro = new ResizeObserver(() => reportSize());

    (async () => {
      [boot, sys, cfg, ha] = await Promise.all([api.boot(), api.look(), api.config(), api.haCached()]);
      await applyLook();
      // Real icons before the first open, but never wait long for a slow one.
      await Promise.race([loadIcons(), new Promise((r) => setTimeout(r, 1500))]);
      await tick();
      ro.observe(root);
      ro.observe(inner);
      reportSize();
      invoke('loaded');
    })();
    return () => { ro.disconnect(); unlisten.forEach((u) => u.then((f) => f())); };
  });

  $effect(() => { if (look) applyLook(); });
  $effect(() => { void width; void cols; void cfg?.Settings.ShowLabels; tick().then(reportSize); });
</script>

<svelte:window onkeydown={onKey} oncontextmenu={(e) => e.preventDefault()} />

{#if look}
  <div class="page" class:top={fromTop} style={Object.entries(look.vars).map(([k, v]) => `${k}:${v}`).join(';')}>
    <div
      class="root s-{look.style.name.toLowerCase()}"
      class:dark={look.dark}
      class:nolabels={!cfg?.Settings.ShowLabels}
      class:dragging={drag?.active}
      bind:this={root}
      style="width:{width}px"
    >
      <header class="head">
        <input class="search" bind:this={search} bind:value={query} onkeydown={onSearchKey}
          placeholder="Search apps and actions" spellcheck="false" autocomplete="off" />
        <button class="ib" title="Add item" onclick={() => api.settings('add:')}>&#xE710;</button>
        <button class="ib" class:on={keepOpen} title="Keep open (so you can drag files in from Explorer)" onclick={toggleKeepOpen}>{keepOpen ? '' : ''}</button>
        <button class="ib" title="More" bind:this={moreBtn} onclick={moreMenu}>&#xE712;</button>
      </header>
      {#if update}
        <button class="update" onclick={() => { updating = 'Starting…'; invoke('update_install').catch((e) => (updating = String(e))); }}>
          <span class="ug">&#xE896;</span>
          <span>{updating || `Version ${update.version} is ready`}</span>
          {#if !updating}<span class="ua">Update</span>{/if}
        </button>
      {/if}

      <div class="list" bind:this={list} style="max-height:{MAX_LIST}px">
        <div bind:this={inner}>
          {#each shown as s (s.g.Id)}
            {#if !s.hidden}
              <section class="group" class:drop={dropGroup === s.g.Id}>
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div class="gh" data-group={s.g.Id} onclick={() => toggleGroup(s.g)}
                  oncontextmenu={(e) => { e.preventDefault(); invoke('group_menu', { id: s.g.Id }); }}>
                  {#if s.g.Id === PINNED}<span class="pin">&#xE718;</span>{:else}<span class="chev" class:shut={s.g.Collapsed}>&#xE70D;</span>{/if}
                  {#if renaming === s.g.Id}
                    <input class="rename" bind:value={renameText} onclick={(e) => e.stopPropagation()}
                      onkeydown={(e) => { if (e.key === 'Enter') endRename(true); else if (e.key === 'Escape') { e.stopPropagation(); endRename(false); } }}
                      onblur={() => endRename(true)} />
                  {:else}
                    <span class="gn">{s.g.Name}</span>
                  {/if}
                  <span class="n">{s.g.Items.length}</span>
                </div>
                {#if !s.g.Collapsed}
                  <div class="tiles" data-group={s.g.Id} style="grid-template-columns:repeat({cols},{TILE}px)">
                    {#if s.g.Id === PINNED && s.g.Items.length === 0}
                      <div class="hint">Drag an item here to pin it</div>
                    {/if}
                    {#each s.items as it, k (it.Id)}
                      {@const src = icons[iconKey(it)]}
                      {@const st = it.Kind === 'HomeAssistant' ? ha[it.Target] : undefined}
                      <div class="tile" class:dragged={drag?.active && drag.id === it.Id} style="--i:{s.order[k] ?? 0}"
                        title={tooltip(it, st)} role="button" tabindex="-1" animate:flip={{ duration: 180 }}
                        onpointerdown={(e) => down(e, it)} onpointermove={move} onpointerup={(e) => up(e, it)}
                        onlostpointercapture={() => { if (drag && !drag.active) drag = null; }}
                        oncontextmenu={(e) => { e.preventDefault(); e.stopPropagation(); invoke('tile_menu', { id: it.Id }); }}>
                        <span class="ic">
                          {#if src}<img src={src} alt="" draggable="false" />{:else}<span class="glyph">{glyph(it)}</span>{/if}
                          {#if it.Kind === 'HomeAssistant'}<span class="dot" data-s={st ?? 'unknown'}></span>{/if}
                        </span>
                        <span class="lb">{it.Name}</span>
                      </div>
                    {/each}
                  </div>
                {/if}
              </section>
            {/if}
          {/each}
        </div>
      </div>
    </div>
    {#if dragItem && drag}
      {@const src = icons[iconKey(dragItem)]}
      <div class="ghost" style="left:{drag.x - 16}px;top:{drag.y - 16}px">
        {#if src}<img src={src} alt="" />{:else}<span class="glyph">{glyph(dragItem)}</span>{/if}
      </div>
    {/if}
  </div>
{/if}

<style>
  :global(html), :global(body) {
    margin: 0; height: 100%; background: transparent; overflow: hidden;
    user-select: none; cursor: default; -webkit-font-smoothing: antialiased;
  }
  :global(*) { box-sizing: border-box; }
  .page {
    --decel: cubic-bezier(.1, .9, .2, 1);
    height: 100%; display: flex; flex-direction: column; justify-content: flex-end;
    color: var(--text); font: 12px var(--font);
  }
  .page.top { justify-content: flex-start; }
  .root {
    display: flex; flex-direction: column; max-height: 100vh; min-height: 0;
    padding: 12px 12px 8px; background: var(--fallback);
    border: var(--root-border-w) solid var(--root-border);
    opacity: 0; transform-origin: 50% 100%;
  }
  .page.top .root { transform-origin: 50% 0; }
  .s-mono { border-radius: 0; }

  /* open: each style has its own motion (WPF AnimateIn) */
  .root:global(.on) { opacity: 1; }
  .s-fluent:global(.on) { animation: fade .14s linear backwards, rise .3s var(--decel) backwards; }
  .page.top .s-fluent:global(.on) { animation: fade .14s linear backwards, fall .3s var(--decel) backwards; }
  .s-glass:global(.on) { animation: fade .12s linear backwards, grow .42s cubic-bezier(.3, 1.4, .6, 1) backwards; }
  .s-material:global(.on) { animation: fade .09s linear backwards, unfold .38s cubic-bezier(.3, 1.7, .55, 1) backwards; }
  .s-mono:global(.on) { animation: steps4 .2s step-end backwards; }
  .root:global(.on.closing) { opacity: 0; transform: translateY(6px); transition: opacity .09s linear, transform .09s linear; animation: none; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { transform: translateY(10px); } }
  @keyframes fall { from { transform: translateY(-10px); } }
  @keyframes grow { from { transform: scale(.9); } }
  @keyframes unfold { from { transform: scaleY(.55); } }
  @keyframes steps4 { 0% { opacity: 0; } 25% { opacity: .34; } 50% { opacity: .67; } 75%, 100% { opacity: 1; } }

  /* header */
  .head { display: flex; align-items: center; margin-bottom: 8px; flex: none; }
  .search {
    flex: 1; min-width: 0; height: 32px; padding: 0 10px; border: 0; border-bottom: 1px solid var(--stroke);
    border-radius: 5px; background: var(--field); color: var(--text); font: 13px var(--font); outline: none;
  }
  .s-mono .search, .s-mono .ib { border-radius: 0; }
  .search::placeholder { color: var(--text-3); }
  .search:focus { border-bottom: 2px solid var(--accent); }
  .search::selection { background: var(--accent); }
  .ib {
    width: 32px; height: 32px; border: 0; border-radius: 5px; background: transparent; color: var(--text-2);
    font: 14px "Segoe Fluent Icons", "Segoe MDL2 Assets"; flex: none;
  }
  .ib:first-of-type { margin-left: 6px; }
  .ib:hover { background: var(--tile-hover); color: var(--text); }
  .ib:active { background: var(--press); }
  .ib.on { color: var(--accent); }

  .update {
    display: flex; align-items: center; gap: 8px; margin: -2px 0 8px; padding: 7px 10px; border: 0; border-radius: 5px;
    background: var(--glyph-bg); color: var(--text); font: 12px var(--font); text-align: left; flex: none;
  }
  .update:hover { background: var(--tile-hover); }
  .ug { font: 14px "Segoe Fluent Icons"; color: var(--accent); }
  .ua { margin-left: auto; color: var(--accent); font-weight: 600; }

  /* groups */
  .list { overflow-y: auto; overflow-x: hidden; min-height: 0; scrollbar-gutter: stable; margin-right: -12px; padding-right: 0; }
  .list::-webkit-scrollbar { width: 12px; }
  .list::-webkit-scrollbar-thumb { background: var(--stroke); border-radius: 6px; border: 4px solid transparent; background-clip: padding-box; }
  .group { margin-bottom: 4px; border-radius: 6px; }
  .group.drop { background: var(--press); outline: 1px dashed var(--accent); }
  .gh { display: flex; align-items: center; padding: 4px 4px 3px; border-radius: 4px; color: var(--text-2); font-weight: 600; }
  .gh:hover { background: var(--press); }
  .chev { font: 9px "Segoe Fluent Icons"; color: var(--text-3); margin: 1px 8px 0 2px; transition: transform .15s; }
  .chev.shut { transform: rotate(-90deg); }
  .pin { font: 11px "Segoe Fluent Icons"; color: var(--accent); margin: 1px 6px 0 0; }
  .gn { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .n { margin-left: auto; margin-right: 4px; padding-left: 8px; font-weight: 400; font-size: 11px; color: var(--text-3); }
  .rename {
    flex: 1; min-width: 0; font: 600 12px var(--font); padding: 0 2px; color: var(--text); background: var(--field);
    border: 1px solid var(--accent); border-radius: 3px; outline: none; user-select: text;
  }
  .tiles { display: grid; min-height: 12px; }
  .hint { grid-column: 1 / -1; color: var(--text-3); font-size: 11px; margin: 10px 8px 12px; font-weight: 400; }

  /* tiles */
  .tile {
    position: relative; height: 76px; margin: 2px; border-radius: var(--tile-radius);
    background: var(--tile-rest); border: var(--tile-border-w) solid var(--tile-border);
    display: grid; grid-template-rows: 1fr auto; justify-items: center; align-items: center;
    transition: background .12s, transform .25s var(--decel); touch-action: none;
  }
  .s-mono .tile::before { content: ''; position: absolute; inset: 0; border: 1px dashed var(--text-3); pointer-events: none; }
  .tile:hover { background: var(--tile-hover); }
  .tile:active { transform: scale(.92); transition: transform .08s; }
  .tile.dragged { opacity: .35; background: var(--tile-hover); }
  .root.dragging .tile:hover:not(.dragged) { background: var(--tile-rest); }
  .ic { position: relative; width: 32px; height: 32px; display: grid; place-items: center; transition: transform .18s var(--decel); }
  .tile:hover .ic { transform: scale(1.12); }
  .root.dragging .tile .ic { transform: none; }
  .ic img, .ghost img { width: 32px; height: 32px; pointer-events: none; }
  .glyph {
    width: 32px; height: 32px; border-radius: var(--glyph-radius); background: var(--glyph-bg); color: var(--accent);
    font: 16px "Segoe Fluent Icons", "Segoe MDL2 Assets"; display: grid; place-items: center;
  }
  .dot { position: absolute; right: -3px; bottom: -3px; width: 10px; height: 10px; border-radius: 50%; border: 2px solid var(--dot-ring); background: #f59e0b; }
  .dot[data-s='on'] { background: #22c55e; }
  .dot[data-s='off'] { background: #8b8b8b; }
  .lb { max-width: 68px; margin: 0 4px 7px; font-size: 11px; color: var(--text-2); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tile:hover .lb { color: var(--text); }
  .nolabels .lb { display: none; }
  .nolabels .tile { grid-template-rows: 1fr; }

  /* tiles cascade in, held at 0 until their turn */
  .root:global(.on) .tile { animation: tileIn .18s var(--decel) backwards; animation-delay: calc(var(--i) * 8ms); }
  .s-mono:global(.on) .tile { animation: tileIn .001s step-end backwards; animation-delay: calc(var(--i) * 14ms); }
  @keyframes tileIn { from { opacity: 0; } }

  .ghost { position: fixed; width: 32px; height: 32px; pointer-events: none; opacity: .9; filter: drop-shadow(0 4px 8px rgba(0,0,0,.35)); }
</style>
