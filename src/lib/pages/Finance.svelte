<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../api";
  import { app, run, bump, opts, openCommission, toast } from "../state.svelte";
  import { money, date, iso, today } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";
  import Virtual from "../components/Virtual.svelte";
  import BarChart from "../components/BarChart.svelte";

  const now = new Date();
  const PRESETS: [string, string, () => [string, string]][] = [
    ["month", "Este mes", () => [iso(new Date(now.getFullYear(), now.getMonth(), 1)), today()]],
    ["last", "Mes anterior", () => [iso(new Date(now.getFullYear(), now.getMonth() - 1, 1)), iso(new Date(now.getFullYear(), now.getMonth(), 0))]],
    ["quarter", "Últimos 3 meses", () => [iso(new Date(now.getFullYear(), now.getMonth() - 2, 1)), today()]],
    ["year", "Este año", () => [iso(new Date(now.getFullYear(), 0, 1)), today()]],
    ["all", "Todo", () => ["2000-01-01", today()]],
  ];
  let preset = $state("year");
  let from = $state(PRESETS[3][2]()[0]);
  let to = $state(PRESETS[3][2]()[1]);
  let tab = $state<"payments" | "refunds" | "expenses">(app.pageArgs.create === "payments" ? "payments" : "payments");
  let stats: any = $state(null);
  let rows: Row[] = $state([]);
  // svelte-ignore state_referenced_locally
  let modal = $state<Row | null>(app.pageArgs.create ? {} : null);

  function setPreset(k: string) {
    preset = k;
    [from, to] = PRESETS.find((p) => p[0] === k)![2]();
  }
  $effect(() => {
    app.version;
    app.settings.display_currency;
    const period = preset === "all" ? "year" : preset === "year" || preset === "quarter" ? "month" : "day";
    run(api.call("finance_stats", { from, to, period })).then((r) => r && (stats = r));
  });
  $effect(() => {
    app.version;
    api.list(tab, { filters: { date: { gte: from, lte: to } }, limit: 2000 }).then((p) => (rows = p.rows));
  });

  async function remove(r: Row) {
    if (await ask("¿Enviar este registro a la papelera?", { title: "Confirmar", kind: "warning" })) {
      if ((await run(api.del(tab, r.id), "Enviado a la papelera")) !== undefined) bump();
    }
  }
  const method = (m: string) => opts("payments", "method").find((o) => o[0] === m)?.[1] ?? m;
  const ccy = $derived(stats?.currency ?? "MXN");
  const keys = $derived(stats ? stats.series.map((s: any) => s.key) : []);
  const TITLES = { payments: "pago", refunds: "reembolso", expenses: "gasto" };
</script>

<div class="page-head">
  <div><h1>Finanzas</h1><p>Ingresos brutos y netos, comisiones, reembolsos, gastos y ganancias · en {ccy}, con el tipo de cambio de cada transacción</p></div>
  <div class="row">
    <div class="seg">{#each PRESETS as [k, l]}<button class:on={preset === k} onclick={() => setPreset(k)}>{l}</button>{/each}</div>
    <input class="input sm" type="date" bind:value={from} onchange={() => (preset = "")} style="width: 140px" />
    <input class="input sm" type="date" bind:value={to} onchange={() => (preset = "")} style="width: 140px" />
  </div>
</div>

{#if stats}
  <div class="grid g4">
    <div class="card kpi"><span class="label">Ingresos brutos</span><span class="value">{money(stats.gross, ccy)}</span><span class="sub">{stats.payments} pagos confirmados</span></div>
    <div class="card kpi"><span class="label">Ingresos netos</span><span class="value">{money(stats.net, ccy)}</span><span class="sub">Comisiones de plataforma {money(stats.fees, ccy)}</span></div>
    <div class="card kpi"><span class="label">Reembolsos y gastos</span><span class="value">{money(String((parseFloat(stats.refunds) + parseFloat(stats.expenses)).toFixed(2)), ccy)}</span><span class="sub">Reembolsos {money(stats.refunds)} · gastos {money(stats.expenses)}</span></div>
    <div class="card kpi"><span class="label">Ganancia</span><span class="value" style="color: var(--green)">{money(stats.profit, ccy)}</span><span class="sub">Estimado sin confirmar: {money(stats.estimated_unconfirmed, ccy)}</span></div>
  </div>
  <div class="grid" style="grid-template-columns: minmax(0, 2fr) minmax(240px, 1fr); margin-top: 12px">
    <div class="card"><h3>Evolución</h3>{#if keys.length}<BarChart {keys} series={stats.series} currency={ccy} />{:else}<p class="muted small">Sin pagos confirmados en el periodo.</p>{/if}</div>
    <div class="card">
      <h3>Por método</h3>
      {#each stats.by_method as m}<div class="kv"><span>{method(m.key)}</span><b class="num">{money(m.value, ccy)}</b></div>{:else}<p class="muted small">—</p>{/each}
      <h3 style="margin-top: 14px">Por categoría</h3>
      {#each stats.by_category as m}<div class="kv"><span class="ellipsis">{m.key}</span><b class="num">{money(m.value, ccy)}</b></div>{:else}<p class="muted small">—</p>{/each}
    </div>
  </div>
{/if}

<div class="row between" style="margin: 18px 0 10px">
  <div class="tabs" style="margin: 0; border: 0">
    <button class="tab" class:on={tab === "payments"} onclick={() => (tab = "payments")}>Pagos</button>
    <button class="tab" class:on={tab === "refunds"} onclick={() => (tab = "refunds")}>Reembolsos</button>
    <button class="tab" class:on={tab === "expenses"} onclick={() => (tab = "expenses")}>Gastos</button>
  </div>
  <button class="btn primary sm" onclick={() => (modal = {})}><Icon name="plus" size={14} />Registrar {TITLES[tab]}</button>
</div>

<div class="table grow" style="min-height: 280px">
  <div class="thead" style="grid-template-columns: 100px 1.6fr 1fr 120px 120px 110px 70px">
    <span>Fecha</span><span>{tab === "expenses" ? "Descripción" : "Comisión"}</span><span>{tab === "payments" ? "Método · tipo" : tab === "expenses" ? "Categoría" : "Notas"}</span>
    <span class="right">{tab === "payments" ? "Bruto" : "Cantidad"}</span><span class="right">{tab === "payments" ? "Neto" : "TC"}</span><span class="right">Estado</span><span></span>
  </div>
  <Virtual items={rows}>
    {#snippet row(r: Row)}
      <div class="trow" style="grid-template-columns: 100px 1.6fr 1fr 120px 120px 110px 70px" role="button" tabindex="0" onclick={() => (modal = r)} onkeydown={(e) => e.key === "Enter" && (modal = r)}>
        <span class="small">{date(r.date, true)}</span>
        {#if tab === "expenses"}<span class="ellipsis">{r.description}</span>
        {:else}<button class="lnk ellipsis" onclick={(e) => { e.stopPropagation(); openCommission(r.commission_id, "money"); }}>{r.commission_code} · {r.commission_title}</button>{/if}
        <span class="small muted ellipsis">{tab === "payments" ? `${method(r.method)} · ${opts("payments", "kind").find((o) => o[0] === r.kind)?.[1]}` : tab === "expenses" ? r.category ?? "—" : r.notes ?? ""}</span>
        <span class="right num small">{money(r.gross ?? r.amount, r.currency)}</span>
        <span class="right num small">{tab === "payments" ? money(r.net, r.currency) : r.fx_rate ?? "—"}</span>
        <span class="right">{#if tab === "payments"}<span class="chip {r.confirmed ? 'green' : 'amber'}">{r.confirmed ? "Confirmado" : "Estimado"}</span>{/if}</span>
        <span class="right"><button class="icon-btn danger" title="Papelera" onclick={(e) => { e.stopPropagation(); remove(r); }}><Icon name="trash" size={14} /></button></span>
      </div>
    {/snippet}
    {#snippet empty()}<div class="empty small">Sin registros en el periodo.</div>{/snippet}
  </Virtual>
</div>

<Modal open={modal !== null} title={modal?.id ? `Editar ${TITLES[tab]}` : `Registrar ${TITLES[tab]}`} width={700} onclose={() => (modal = null)}>
  {#if modal}
    <EntityForm name={tab} value={modal} defaults={{ date: today(), currency: app.settings.default_currency, method: "paypal", kind: "payment", confirmed: true }}
      refFilter={{ payment_id: (p, f) => p.commission_id == f.commission_id }} oncancel={() => (modal = null)} onsaved={() => { modal = null; toast("Guardado", "ok"); }} />
  {/if}
</Modal>

<style>
  .kv { display: flex; justify-content: space-between; gap: 10px; padding: 5px 0; border-bottom: 1px solid var(--line); font-size: 12.5px; }
  .lnk { all: unset; cursor: pointer; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .lnk:hover { color: var(--blue-2); }
</style>
