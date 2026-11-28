<script lang="ts">
  import { api } from "../api";
  import { app, openCommission, go, run } from "../state.svelte";
  import { money, date, relDays, hours, parseDate } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import BarChart from "../components/BarChart.svelte";

  let period = $state("month");
  let d: any = $state(null);

  $effect(() => {
    app.version;
    app.settings.display_currency;
    run(api.call("dashboard", { period })).then((r) => r && (d = r));
  });

  const ccy = $derived(d?.currency ?? "MXN");
  const MONTHS = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
  function keyLabel(k: string) {
    if (period === "month") return MONTHS[+k.slice(5, 7) - 1];
    if (period === "year") return k;
    const x = parseDate(k);
    return x ? `${x.getDate()}/${x.getMonth() + 1}` : k;
  }
  const load = $derived(d ? Math.min(100, (d.planner.plan.total_remaining / Math.max(1, d.planner.plan.weekly_capacity)) * 25) : 0);
  const hello = $derived(app.settings.owner_name ? `Hola, ${app.settings.owner_name}` : "Resumen");
</script>

<div class="page-head">
  <div>
    <h1>{hello}</h1>
    <p>{new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(new Date())}</p>
  </div>
  <div class="seg">
    {#each [["day", "Día"], ["week", "Semana"], ["month", "Mes"], ["year", "Año"]] as [k, l]}
      <button class:on={period === k} onclick={() => (period = k)}>{l}</button>
    {/each}
  </div>
</div>

{#if d}
  <div class="grid g4">
    <button class="card kpi click" onclick={() => go("commissions", { group: "active" })}><span class="label">Comisiones activas</span><span class="value">{d.counts.active ?? 0}</span><span class="sub">{d.counts.paused ?? 0} en pausa</span></button>
    <button class="card kpi click" onclick={() => go("commissions", { group: "pending" })}><span class="label">Pendientes</span><span class="value">{d.counts.pending ?? 0}</span><span class="sub">por confirmar o en espera de pago</span></button>
    <button class="card kpi click" onclick={() => go("commissions", { group: "finished" })}><span class="label">Finalizadas</span><span class="value">{d.counts.finished ?? 0}</span><span class="sub">{d.counts.cancelled ?? 0} canceladas</span></button>
    <button class="card kpi click" onclick={() => go("clients")}><span class="label">Clientes activos</span><span class="value">{d.active_clients}</span><span class="sub">con proyectos abiertos</span></button>
  </div>

  <div class="grid g4" style="margin-top: 12px">
    {#each [["day", "Hoy"], ["week", "Esta semana"], ["month", "Este mes"], ["year", "Este año"]] as [k, l]}
      <div class="card kpi">
        <span class="label">Ingresos netos · {l}</span>
        <span class="value">{money(d.income[k].net, ccy)}</span>
        <span class="sub">Bruto {money(d.income[k].gross, ccy)}</span>
      </div>
    {/each}
  </div>

  <div class="main-grid">
    <div class="card">
      <div class="row between" style="margin-bottom: 8px">
        <h3 style="margin: 0">Ingresos recibidos</h3>
        <span class="small muted">Neto (sólido) y bruto · tipo de cambio histórico de cada pago</span>
      </div>
      <BarChart keys={d.chart.keys} series={d.chart.series} currency={ccy} labelOf={keyLabel} />
      <div class="row small" style="margin-top: 8px; gap: 18px">
        <span>Neto del periodo <b>{money(d.chart.net, ccy)}</b></span>
        <span class="muted">Comisiones de plataformas {money(d.chart.fees, ccy)}</span>
      </div>
    </div>
    <div class="col">
      <div class="card kpi">
        <span class="label">Pendiente de cobrar</span>
        <span class="value" style="color: var(--orange)">{money(d.pending_collect, ccy)}</span>
        <span class="sub">Proyectado de comisiones abiertas: {money(d.projected_open, ccy)}{d.rate ? ` · TC ${d.rate}` : ""}</span>
      </div>
      <div class="card">
        <h3>Carga de trabajo</h3>
        <div class="row between small"><span>{hours(d.planner.plan.total_remaining)} restantes</span><span class="muted">{hours(d.planner.plan.weekly_capacity)}/semana</span></div>
        <div class="progress orange" style="margin: 6px 0 10px"><i style="width: {load}%"></i></div>
        <div class="small col" style="gap: 4px">
          <span>≈ {d.planner.weeks_of_work ?? "∞"} semanas de trabajo</span>
          <span>Próximo espacio disponible: <b>{d.planner.plan.next_free ? date(d.planner.plan.next_free) : "sin capacidad configurada"}</b></span>
          <span class="muted">Trabajado: {hours(d.hours.week)} esta semana · {hours(d.hours.month)} este mes</span>
        </div>
        <button class="btn sm" style="margin-top: 10px" onclick={() => go("calendar")}><Icon name="calendar" size={14} />Planificar</button>
      </div>
    </div>
  </div>

  <div class="grid g3" style="margin-top: 12px">
    <div class="card">
      <h3>Entregas próximas <span class="muted light">· 14 días</span></h3>
      {#each d.upcoming as u (u.id)}
        <button class="line" onclick={() => openCommission(u.id)}>
          <span class="grow ellipsis">{u.title}<span class="muted"> · {u.client ?? "sin cliente"}</span></span>
          <span class="chip" class:amber={u.days <= 2}>{relDays(u.days)}</span>
        </button>
      {:else}<p class="muted small">Nada en las próximas dos semanas.</p>{/each}
    </div>
    <div class="card">
      <h3>Atrasadas</h3>
      {#each d.overdue as u (u.id)}
        <button class="line" onclick={() => openCommission(u.id)}>
          <span class="grow ellipsis">{u.title}</span>
          <span class="chip red">{relDays(u.days)}</span>
        </button>
      {:else}<p class="muted small">Ninguna entrega atrasada.</p>{/each}
    </div>
    <div class="card">
      <h3>Planificación</h3>
      {#each d.planner.plan.jobs.filter((j: any) => j.late) as j (j.id)}
        <button class="line" onclick={() => openCommission(j.id)}>
          <Icon name="alert" size={14} class="warn" /><span class="grow ellipsis">{j.title}</span>
          <span class="tiny muted">termina {j.projected_finish ? date(j.projected_finish, true) : "—"} · entrega {date(j.due, true)}</span>
        </button>
      {/each}
      {#each d.planner.conflicts as c}
        <div class="line static"><Icon name="calendar" size={14} /><span class="grow small">{c.message}</span></div>
      {/each}
      {#if d.planner.missing_estimate.length}
        <p class="small muted">{d.planner.missing_estimate.length} comisión(es) sin horas estimadas; añádelas para una proyección real.</p>
      {/if}
      {#if !d.planner.plan.jobs.some((j: any) => j.late) && !d.planner.conflicts.length && !d.planner.missing_estimate.length}
        <p class="muted small">Tu calendario es viable con el horario actual.</p>
      {/if}
    </div>
  </div>
{/if}

<style>
  .click { text-align: left; cursor: pointer; font: inherit; color: inherit; transition: border-color 0.15s; }
  .click:hover { border-color: var(--line-strong); }
  .main-grid { display: grid; grid-template-columns: minmax(0, 2fr) minmax(260px, 1fr); gap: 12px; margin-top: 12px; }
  .line { display: flex; align-items: center; gap: 8px; width: 100%; padding: 7px 6px; margin: 0 -6px; border: 0; background: transparent; border-radius: 6px; cursor: pointer; text-align: left; color: inherit; }
  .line:hover { background: var(--hover); }
  .line.static { cursor: default; }
  .line.static:hover { background: transparent; }
  :global(.warn) { color: var(--orange); flex: none; }
  @media (max-width: 1100px) { .main-grid { grid-template-columns: 1fr; } }
</style>
