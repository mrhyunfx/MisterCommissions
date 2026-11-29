<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../api";
  import { app, run, bump, openCommission, opts, toast } from "../state.svelte";
  import { money, date, SEGMENT_COLOR, STATUS_COLOR } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";
  import Virtual from "../components/Virtual.svelte";

  let search = $state("");
  let segment = $state("");
  let rows: Row[] = $state([]);
  let selected: Row | null = $state(null);
  let history: Row[] = $state([]);
  let editing = $state<Row | null>(null);
  let dupes: Row[] = $state([]);
  let draft = $state({ name: "", discord: "", email: "", vgen: "" });

  let t: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    app.version;
    const q = { search, limit: 2000 };
    clearTimeout(t);
    t = setTimeout(async () => {
      const p = await run(api.list("clients", q));
      if (p) {
        rows = p.rows;
        const want = selected?.id ?? app.pageArgs.open;
        if (want) select(rows.find((r) => r.id === want) ?? null);
      }
    }, search ? 150 : 0);
  });

  const shown = $derived(segment ? rows.filter((r) => r.stats.segment === segment) : rows);

  async function select(r: Row | null) {
    selected = r;
    history = r ? (await api.list("commissions", { filters: { client_id: r.id }, order: "requested_at", desc: true, limit: 500 })).rows : [];
  }

  // Detección de duplicados mientras se escribe un cliente nuevo.
  let dt: ReturnType<typeof setTimeout> | undefined;
  function checkDupes() {
    clearTimeout(dt);
    dt = setTimeout(async () => {
      dupes = await api.call("client_duplicates", { id: editing?.id ?? null, ...draft });
    }, 200);
  }

  async function trash(r: Row) {
    if (await ask(`¿Enviar a «${r.name}» a la papelera? Sus comisiones se conservan.`, { title: "Confirmar", kind: "warning" })) {
      if ((await run(api.del("clients", r.id), "Cliente enviado a la papelera")) !== undefined) { selected = null; bump(); }
    }
  }
  const counts = $derived(Object.fromEntries(["nuevo", "recurrente", "frecuente", "inactivo"].map((s) => [s, rows.filter((r) => r.stats.segment === s).length])));
  const statusLabel = (s: string) => opts("commissions", "status").find((o) => o[0] === s)?.[1] ?? s;
</script>

<div class="page-head">
  <div><h1>Clientes</h1><p>{rows.length} clientes · un cliente puede tener varias comisiones a la vez</p></div>
  <button class="btn primary" onclick={() => { editing = {}; dupes = []; draft = { name: "", discord: "", email: "", vgen: "" }; }}><Icon name="plus" size={14} />Nuevo cliente</button>
</div>

<div class="toolbar">
  <input class="input" style="max-width: 320px" placeholder="Buscar por nombre, Discord, correo, VGen…" bind:value={search} />
  <div class="seg">
    <button class:on={segment === ""} onclick={() => (segment = "")}>Todos</button>
    {#each ["nuevo", "recurrente", "frecuente", "inactivo"] as s}<button class:on={segment === s} onclick={() => (segment = s)}>{s[0].toUpperCase() + s.slice(1)} <span class="muted tiny">{counts[s]}</span></button>{/each}
  </div>
</div>

<div class="split grow" class:has={!!selected} style="--ccols: minmax(220px, 1.6fr) minmax(140px, 1fr) 70px 80px 150px 110px 120px">
  <div class="table">
    <div class="thead" style="grid-template-columns: var(--ccols)"><span>Cliente</span><span>Contacto</span><span class="right">Activas</span><span class="right">Finalizadas</span><span class="right">Pagado y verificado</span><span class="right">Saldo</span><span>Última interacción</span></div>
    <Virtual items={shown}>
      {#snippet row(r: Row)}
        <div class="trow" class:sel={selected?.id === r.id} style="grid-template-columns: var(--ccols)" role="button" tabindex="0" onclick={() => select(r)} onkeydown={(e) => e.key === "Enter" && select(r)}>
          <span class="row" style="min-width: 0">
            {#if r.avatar?.startsWith("http")}<img class="av" src={r.avatar} alt="" loading="lazy" referrerpolicy="no-referrer" />{:else}<span class="av">{r.name.slice(0, 1).toUpperCase()}</span>{/if}
            <span class="col" style="gap: 0; min-width: 0"><b class="ellipsis">{r.name}</b><span><span class="chip {SEGMENT_COLOR[r.stats.segment]}">{r.stats.segment}</span>{#if r.stats.active}<span class="tiny muted"> · {r.stats.active} activas</span>{/if}</span></span>
          </span>
          <span class="small muted ellipsis">{r.discord ?? r.email ?? r.vgen ?? "—"}</span>
          <span class="right num">{r.stats.active}</span>
          <span class="right num">{r.stats.finished}</span>
          <span class="right num small">{money(r.stats.total_paid, r.stats.currency)}{#if r.stats.unverified_payments}<span class="tiny warn" title="Pagos declarados sin verificar"> +{r.stats.unverified_payments}?</span>{/if}</span>
          <span class="right num small" class:due={r.stats.balance !== "0.00"}>{money(r.stats.balance)}</span>
          <span class="small muted">{r.stats.last_contact ? date(r.stats.last_contact, true) : r.stats.last_order ? date(r.stats.last_order, true) : "—"}</span>
        </div>
      {/snippet}
      {#snippet empty()}<div class="empty"><Icon name="users" size={28} /><span>Sin clientes todavía.</span></div>{/snippet}
    </Virtual>
  </div>

  {#if selected}
    <aside class="card detail fade-in">
      <div class="row between">
        <span class="row" style="min-width: 0">
          {#if selected.avatar?.startsWith("http")}<img class="av big" src={selected.avatar} alt="" referrerpolicy="no-referrer" />{/if}
          <h2 class="ellipsis">{selected.name}</h2>
        </span>
        <div class="row" style="gap: 0">
          <button class="icon-btn" title="Editar" onclick={() => { editing = selected; dupes = []; draft = { name: selected!.name, discord: selected!.discord ?? "", email: selected!.email ?? "", vgen: selected!.vgen ?? "" }; }}><Icon name="edit" /></button>
          <button class="icon-btn" title="Cerrar" onclick={() => (selected = null)}><Icon name="x" /></button>
          <button class="icon-btn danger" title="Papelera" onclick={() => trash(selected!)}><Icon name="trash" /></button>
        </div>
      </div>
      <div class="grid g2 small" style="margin: 10px 0">
        <span><span class="muted">Discord</span><br />{selected.discord ?? "—"}</span>
        <span><span class="muted">Correo</span><br />{selected.email ?? "—"}</span>
        <span><span class="muted">VGen</span><br />{selected.vgen ?? "—"}</span>
        <span><span class="muted">País / zona</span><br />{selected.country ?? "—"} {selected.timezone ? `· ${selected.timezone}` : ""}</span>
        <span><span class="muted">Moneda / método</span><br />{selected.currency ?? "—"} · {opts("clients", "payment_method").find((o) => o[0] === selected!.payment_method)?.[1] ?? "—"}</span>
        <span><span class="muted">Primer pedido</span><br />{date(selected.stats.first_order)}</span>
        <span><span class="muted">Total pagado</span><br /><b>{money(selected.stats.total_paid, selected.stats.currency)}</b></span>
        <span><span class="muted">Saldo pendiente</span><br /><b>{money(selected.stats.balance, selected.stats.currency)}</b></span>
        <span><span class="muted">Comisiones</span><br />{selected.stats.active} activas · {selected.stats.finished} finalizadas</span>
        <span><span class="muted">Última interacción</span><br />{selected.stats.last_contact ? date(selected.stats.last_contact) : "—"}</span>
      </div>
      {#if selected.socials.length}<div class="row wrap">{#each selected.socials as s}<button class="chip" onclick={() => s.startsWith("http") && run(api.call("open_url", { url: s }))}>{s}</button>{/each}</div>{/if}
      {#if selected.notes}<p class="small notes">{selected.notes}</p>{/if}
      <h3 style="margin-top: 14px">Historial de comisiones</h3>
      {#each history as h (h.id)}
        <button class="line" onclick={() => openCommission(h.id)}>
          <span class="col grow" style="gap: 0; min-width: 0"><span class="ellipsis">{h.title}</span><span class="tiny muted">{h.code} · {date(h.requested_at, true)}</span></span>
          <span class="chip {STATUS_COLOR[h.status]}">{statusLabel(h.status)}</span>
          <span class="num small">{money(h.price, h.currency)}</span>
        </button>
      {:else}<p class="small muted">Sin comisiones.</p>{/each}
    </aside>
  {/if}
</div>

<Modal open={editing !== null} title={editing?.id ? "Editar cliente" : "Nuevo cliente"} width={680} onclose={() => (editing = null)}>
  {#if editing}
    <div oninput={(e) => { const t = e.target as HTMLInputElement; const lbl = t.closest("label")?.querySelector("span")?.textContent ?? ""; if (lbl.startsWith("Nombre")) draft.name = t.value; else if (lbl.startsWith("Discord")) draft.discord = t.value; else if (lbl.startsWith("Correo")) draft.email = t.value; else if (lbl.startsWith("Usuario de VGen")) draft.vgen = t.value; else return; checkDupes(); }} role="presentation">
      {#if dupes.length}
        <div class="alert" style="margin-bottom: 12px">
          <Icon name="alert" />
          <div class="col" style="gap: 4px">
            <span class="small">Posible cliente duplicado:</span>
            {#each dupes as d (d.id)}
              <button class="btn sm" onclick={() => { const r = rows.find((x) => x.id === d.id); editing = null; if (r) select(r); toast("Usa el cliente existente para no duplicar su información"); }}>{d.name} · coincide {d.reasons.join(", ")}</button>
            {/each}
          </div>
        </div>
      {/if}
      <EntityForm name="clients" value={editing} oncancel={() => (editing = null)} onsaved={(r) => { editing = null; toast("Cliente guardado", "ok"); select(r); }} />
    </div>
  {/if}
</Modal>

<style>
  .split { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; min-height: 0; }
  .split.has { grid-template-columns: minmax(0, 1fr) 420px; }
  .av.big { width: 38px; height: 38px; }
  .warn { color: var(--amber); }
  .split > .table { min-height: 0; }
  .detail { overflow: auto; }
  .av { width: 30px; height: 30px; border-radius: 50%; flex: none; display: grid; place-items: center; background: var(--surface-3); font-weight: 700; object-fit: cover; }
  .due { color: var(--orange); }
  .notes { white-space: pre-wrap; padding: 10px; border-radius: 8px; background: var(--surface-2); }
  .line { display: flex; align-items: center; gap: 8px; width: 100%; padding: 7px 6px; border: 0; background: transparent; border-radius: 6px; cursor: pointer; text-align: left; color: inherit; }
  .line:hover { background: var(--hover); }
  @media (max-width: 1200px) { .split, .split.has { grid-template-columns: 1fr; } }
</style>
