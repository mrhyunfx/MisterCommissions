<script lang="ts">
  import { api, type Row } from "../api";
  import { app, openCommission, setSetting, run, opts, finLabel, bump } from "../state.svelte";
  import { money, date, daysUntil, relDays, STATUS_COLOR, FIN_COLOR, PRIORITY_COLOR } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Virtual from "../components/Virtual.svelte";

  const GROUPS: Record<string, string[] | null> = {
    active: ["queued", "in_progress", "in_review", "changes_requested"],
    pending: ["received", "pending_confirmation", "awaiting_payment"],
    finished: ["finished", "delivered"],
    paused: ["paused"],
    cancelled: ["cancelled"],
    all: null,
  };
  const GROUP_LABEL: [string, string][] = [["active", "Activas"], ["pending", "Pendientes"], ["finished", "Finalizadas"], ["paused", "Pausadas"], ["cancelled", "Canceladas"], ["all", "Todas"]];

  let group = $state<string>(app.pageArgs.group ?? "all");
  let search = $state("");
  let category = $state<string | number>("");
  let client = $state<string | number>("");
  let order = $state("due_date");
  let desc = $state(false);
  let rows: Row[] = $state([]);
  let total = $state(0);
  let clients: Row[] = $state([]);
  let loading = false;
  const view = $derived(app.settings.commissions_view ?? "table");
  const statuses = $derived(opts("commissions", "status"));

  function query(offset = 0) {
    const filters: Record<string, unknown> = { archived: false };
    if (view !== "kanban" && GROUPS[group]) filters.status = GROUPS[group];
    if (category) filters.category_id = Number(category);
    if (client) filters.client_id = Number(client);
    return view === "kanban"
      ? { filters, search, order: "sort", limit: 1000 }
      : { filters, search, order, desc, limit: 200, offset };
  }

  let t: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    app.version;
    const q = query();
    clearTimeout(t);
    t = setTimeout(async () => {
      const p = await run(api.list("commissions", q));
      if (p) { rows = p.rows; total = p.total; }
    }, search ? 160 : 0);
  });
  $effect(() => { api.list("clients", { limit: 1000 }).then((p) => (clients = p.rows)); });

  async function more() {
    if (loading || rows.length >= total || view === "kanban") return;
    loading = true;
    const p = await run(api.list("commissions", query(rows.length)));
    if (p) rows = [...rows, ...p.rows];
    loading = false;
  }

  function sortBy(c: string) {
    if (order === c) desc = !desc;
    else { order = c; desc = false; }
  }

  // ---- Kanban ----
  let dragId: number | null = null;
  let overCol = $state<string | null>(null);
  function colRows(s: string) {
    return rows.filter((r) => r.status === s).sort((a, b) => Number(a.sort) - Number(b.sort) || a.id - b.id);
  }
  async function drop(status: string, before?: Row) {
    overCol = null;
    const id = dragId;
    dragId = null;
    if (id === null) return;
    const list = colRows(status).filter((r) => r.id !== id);
    let sort: number;
    if (before) {
      const i = list.findIndex((r) => r.id === before.id);
      const prev = list[i - 1];
      sort = prev ? (Number(prev.sort) + Number(before.sort)) / 2 : Number(before.sort) - 1;
    } else sort = Number(list.at(-1)?.sort ?? 0) + 1;
    const r = rows.find((x) => x.id === id);
    if (!r) return;
    const old = { status: r.status, sort: r.sort };
    r.status = status;
    r.sort = sort;
    try {
      const saved = await api.save("commissions", { id, status, sort });
      Object.assign(r, saved);
    } catch (e) {
      Object.assign(r, old);
      run(Promise.reject(e));
    }
  }

  async function duplicate(id: number, e: Event) {
    e.stopPropagation();
    const nid = await run(api.call<number>("commission_duplicate", { id }), "Comisión duplicada");
    if (nid) { bump(); openCommission(nid); }
  }
</script>

<div class="page-head">
  <div>
    <h1>Comisiones</h1>
    <p>{total} {total === 1 ? "comisión" : "comisiones"}{view !== "kanban" && GROUPS[group] ? ` · ${GROUP_LABEL.find((g) => g[0] === group)?.[1].toLowerCase()}` : ""}</p>
  </div>
  <div class="seg">
    <button class:on={view === "table"} onclick={() => setSetting("commissions_view", "table")} title="Tabla"><Icon name="list" />Tabla</button>
    <button class:on={view === "cards"} onclick={() => setSetting("commissions_view", "cards")} title="Tarjetas"><Icon name="cards" />Tarjetas</button>
    <button class:on={view === "kanban"} onclick={() => setSetting("commissions_view", "kanban")} title="Kanban"><Icon name="kanban" />Kanban</button>
  </div>
</div>

<div class="toolbar">
  <div class="search"><Icon name="search" /><input class="input" placeholder="Buscar por nombre, folio, descripción…" bind:value={search} /></div>
  {#if view !== "kanban"}
    <div class="seg">{#each GROUP_LABEL as [k, l]}<button class:on={group === k} onclick={() => (group = k)}>{l}</button>{/each}</div>
  {/if}
  <select class="select sm" style="width: 180px" bind:value={category}>
    <option value="">Todas las categorías</option>
    {#each app.categories as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
  </select>
  <select class="select sm" style="width: 170px" bind:value={client}>
    <option value="">Todos los clientes</option>
    {#each clients as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
  </select>
</div>

{#if view === "table"}
  <div class="table grow" style="--cols: 96px minmax(200px, 2.2fr) minmax(120px, 1fr) 150px 140px 110px 90px 110px 110px">
    <div class="thead" style="grid-template-columns: var(--cols)">
      <button onclick={() => sortBy("code")}>Folio</button>
      <button onclick={() => sortBy("title")}>Proyecto</button>
      <span>Categoría</span>
      <button onclick={() => sortBy("status")}>Producción</button>
      <span>Pago</span>
      <button onclick={() => sortBy("due_date")}>Entrega{order === "due_date" ? (desc ? " ↓" : " ↑") : ""}</button>
      <button onclick={() => sortBy("progress")}>Progreso</button>
      <button class="right" onclick={() => sortBy("price")}>Precio</button>
      <span class="right">Saldo</span>
    </div>
    <Virtual items={rows} onend={more}>
      {#snippet row(r: Row)}
        {@const dd = daysUntil(r.due_date)}
        {@const late = dd !== null && dd < 0 && !["finished", "delivered", "cancelled"].includes(r.status)}
        <div class="trow" class:sel={app.drawer?.id === r.id} style="grid-template-columns: var(--cols)" role="button" tabindex="0" onclick={() => openCommission(r.id)} onkeydown={(e) => e.key === "Enter" && openCommission(r.id)}>
          <span class="mono muted">{r.code}</span>
          <span class="col" style="gap: 0"><b class="ellipsis">{r.title}</b><span class="tiny muted ellipsis">{r.client_name ?? "Sin cliente"}{r.priority !== "normal" ? ` · ${opts("commissions", "priority").find((o) => o[0] === r.priority)?.[1]}` : ""}</span></span>
          <span class="row ellipsis small"><i class="sw" style="background: {r.category_color ?? 'var(--muted)'}"></i><span class="ellipsis">{r.category_name ?? "—"}</span></span>
          <span><span class="chip {STATUS_COLOR[r.status]}"><span class="dot"></span>{statuses.find((s) => s[0] === r.status)?.[1]}</span></span>
          <span><span class="chip {FIN_COLOR[r.fin.status]}">{finLabel(r.fin.status)}</span></span>
          <span class="small" class:late>{date(r.due_date, true)}{#if dd !== null && !["finished", "delivered", "cancelled"].includes(r.status)}<span class="tiny muted"> · {relDays(dd)}</span>{/if}</span>
          <span class="col" style="gap: 3px"><span class="tiny muted">{r.progress}%</span><div class="progress"><i style="width: {r.progress}%"></i></div></span>
          <span class="right num small">{money(r.price, r.currency)}</span>
          <span class="right num small" class:due={r.fin.balance !== "0.00"}>{money(r.fin.balance)}</span>
        </div>
      {/snippet}
      {#snippet empty()}<div class="empty"><Icon name="briefcase" size={28} /><span>No hay comisiones con estos filtros.</span></div>{/snippet}
    </Virtual>
  </div>
{:else if view === "cards"}
  <div class="cards">
    {#each rows as r (r.id)}
      {@const dd = daysUntil(r.due_date)}
      <div class="card ccard" role="button" tabindex="0" onclick={() => openCommission(r.id)} onkeydown={(e) => e.key === "Enter" && openCommission(r.id)}>
        <div class="row between"><span class="mono tiny muted">{r.code}</span><span class="chip {STATUS_COLOR[r.status]}"><span class="dot"></span>{statuses.find((s) => s[0] === r.status)?.[1]}</span></div>
        <b class="title">{r.title}</b>
        <span class="small muted ellipsis">{r.client_name ?? "Sin cliente"} · {r.category_name ?? "Sin categoría"}</span>
        <div class="progress"><i style="width: {r.progress}%"></i></div>
        <div class="row between small">
          <span class:late={dd !== null && dd < 0 && !["finished", "delivered", "cancelled"].includes(r.status)}>{r.due_date ? `${date(r.due_date, true)} · ${relDays(dd)}` : "Sin fecha"}</span>
          <span class="chip {FIN_COLOR[r.fin.status]}">{finLabel(r.fin.status)}</span>
        </div>
        <div class="row between small"><span class="num">{money(r.price, r.currency)}</span><button class="icon-btn" title="Duplicar" onclick={(e) => duplicate(r.id, e)}><Icon name="copy" size={14} /></button></div>
      </div>
    {:else}
      <div class="empty"><Icon name="briefcase" size={28} /><span>No hay comisiones con estos filtros.</span></div>
    {/each}
    {#if rows.length < total}<button class="btn" onclick={more}>Cargar más</button>{/if}
  </div>
{:else}
  <div class="kanban">
    {#each statuses as [s, label] (s)}
      {@const list = colRows(s)}
      <div class="kcol" class:over={overCol === s} role="list" ondragover={(e) => { e.preventDefault(); overCol = s; }} ondragleave={() => (overCol = null)} ondrop={(e) => { e.preventDefault(); drop(s); }}>
        <div class="khead"><span class="chip {STATUS_COLOR[s]}"><span class="dot"></span>{label}</span><span class="tiny muted">{list.length}</span></div>
        {#each list as r (r.id)}
          <div
            class="kcard" draggable="true" role="button"
            ondragstart={(e) => { dragId = r.id; e.dataTransfer?.setData("text/plain", String(r.id)); }}
            ondrop={(e) => { e.preventDefault(); e.stopPropagation(); drop(s, r); }}
            onclick={() => openCommission(r.id)} onkeydown={(e) => e.key === "Enter" && openCommission(r.id)} tabindex="0"
          >
            <span class="row between"><span class="tiny muted mono">{r.code}</span>{#if r.priority === "urgent" || r.priority === "high"}<span class="chip {PRIORITY_COLOR[r.priority]}">{r.priority === "urgent" ? "Urgente" : "Alta"}</span>{/if}</span>
            <b class="small">{r.title}</b>
            <span class="tiny muted ellipsis">{r.client_name ?? "Sin cliente"}</span>
            <div class="progress"><i style="width: {r.progress}%"></i></div>
            <span class="row between tiny"><span class="muted">{r.due_date ? date(r.due_date, true) : "Sin fecha"}</span><span class="chip {FIN_COLOR[r.fin.status]}">{finLabel(r.fin.status)}</span></span>
          </div>
        {/each}
      </div>
    {/each}
  </div>
{/if}

<style>
  .search { position: relative; flex: 1; min-width: 220px; max-width: 360px; }
  .search :global(svg) { position: absolute; left: 10px; top: 8px; color: var(--muted); }
  .search .input { padding-left: 32px; }
  .sw { width: 8px; height: 8px; border-radius: 2px; flex: none; }
  .late { color: var(--red); }
  .due { color: var(--orange); }
  .cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); gap: 12px; align-content: start; }
  .ccard { display: flex; flex-direction: column; gap: 8px; cursor: pointer; transition: border-color 0.15s; }
  .ccard:hover { border-color: var(--line-strong); }
  .title { font-size: 14px; }
  .kanban { flex: 1; min-height: 0; display: flex; gap: 10px; overflow-x: auto; padding-bottom: 8px; }
  .kcol { flex: 0 0 248px; display: flex; flex-direction: column; gap: 8px; padding: 8px; border-radius: var(--radius); background: var(--surface); border: 1px solid var(--line); overflow-y: auto; transition: border-color 0.15s, background 0.15s; }
  .kcol.over { border-color: var(--blue); background: var(--blue-soft); }
  .khead { display: flex; justify-content: space-between; align-items: center; padding: 2px 2px 4px; position: sticky; top: -8px; background: inherit; }
  .kcard { display: flex; flex-direction: column; gap: 6px; padding: 10px; border-radius: 8px; background: var(--surface-2); border: 1px solid var(--line); cursor: grab; }
  .kcard:hover { border-color: var(--line-strong); }
  .kcard:active { cursor: grabbing; }
</style>
