<script lang="ts">
  import { api } from "../api";
  import { app, openCommission, go, run, bump, toast } from "../state.svelte";
  import { agent, md } from "../agent.svelte";
  import { money, date, relDays, hours, parseDate, daysUntil, dateTime } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import BarChart from "../components/BarChart.svelte";
  import AgentBar from "../components/AgentBar.svelte";

  let period = $state("month");
  let d: any = $state(null);
  let brief: any = $state(null);
  let weekly: any = $state(null);
  let briefBusy = $state(false);
  let showMetrics = $state(false);

  async function loadBrief(force = false) {
    briefBusy = true;
    const r = await run(api.call<any>("brief_get", { kind: "daily", force }));
    if (r) {
      brief = r;
      if (r.error && force) toast(r.error, "error");
    }
    briefBusy = false;
  }
  async function loadWeekly(force = false) {
    const r = await run(api.call<any>("brief_get", { kind: "weekly", force }));
    if (r) weekly = r;
  }

  $effect(() => {
    app.version;
    app.settings.display_currency;
    loadBrief();
    run(api.call("dashboard", { period })).then((r) => r && (d = r));
    if (new Date().getDay() === 1 && !weekly) loadWeekly();
  });

  async function done(taskId: number) {
    if (taskId < 0) return openCommission(-taskId, "tasks");
    await run(api.save("tasks", { id: taskId, done: true }), "Tarea completada");
    bump();
  }

  const ccy = $derived(d?.currency ?? "MXN");
  const MONTHS = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
  function keyLabel(k: string) {
    if (period === "month") return MONTHS[+k.slice(5, 7) - 1];
    if (period === "year") return k;
    const x = parseDate(k);
    return x ? `${x.getDate()}/${x.getMonth() + 1}` : k;
  }
  const b = $derived(brief?.data);
  const hello = $derived(app.settings.owner_name ? `Hola, ${app.settings.owner_name}` : "Hoy");
  const SEV: Record<string, string> = { high: "red", medium: "amber", low: "" };
</script>

<div class="page-head">
  <div>
    <h1>{hello}</h1>
    <p>{new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(new Date())}{b ? ` · ${b.members.reduce((s: number, m: any) => s + m.available_hours_today, 0)} h disponibles hoy en el equipo` : ""}</p>
  </div>
  <button class="btn sm" onclick={() => go("inbox")}><Icon name="inbox" size={14} />Inbox{agent.status?.inbox_open ? ` · ${agent.status.inbox_open}` : ""}</button>
</div>

<AgentBar big placeholder="¿Qué hacemos? «Ya terminé de animar el cabello de Clematis» · «Esta semana solo puedo una hora al día» · «¿Cuánto me falta por cobrar?»" />

{#if b}
  {#if b.next_action}
    <button class="card next" onclick={() => { const p = b.problems.find((x: any) => x.message === b.next_action); if (p) openCommission(p.commission_id); else if (b.members[0]?.tasks_today[0]) openCommission(b.members[0].tasks_today[0].commission_id); }}>
      <Icon name="bolt" size={18} />
      <span class="col" style="gap: 0; text-align: left"><span class="tiny muted">Siguiente acción recomendada</span><b>{b.next_action}</b></span>
    </button>
  {/if}

  <div class="grid main">
    <section class="card">
      <h3>Qué tenemos que hacer hoy</h3>
      <div class="members">
        {#each b.members as m (m.id)}
          <div class="member">
            <div class="row between"><b>{m.name}</b><span class="tiny muted">{m.available_hours_today} h disponibles</span></div>
            {#each m.tasks_today as t (t.task_id)}
              <div class="task">
                <button class="ck" title={t.task_id > 0 ? "Marcar como hecha" : "Abrir"} aria-label="Completar" onclick={() => done(t.task_id)}></button>
                <button class="lnk grow" onclick={() => openCommission(t.commission_id, "tasks")}><span class="small">{t.title}</span><span class="tiny muted ellipsis">{t.commission}</span></button>
                <span class="tiny muted num">{t.hours} h</span>
              </div>
            {:else}
              <p class="small muted">{m.available_hours_today > 0 ? "Sin tareas planificadas para hoy." : "Día libre."}</p>
            {/each}
          </div>
        {/each}
      </div>
    </section>

    <section class="card">
      <div class="row between"><h3 style="margin: 0">Resumen de producción</h3>
        <button class="icon-btn" title="Regenerar con IA" disabled={briefBusy} onclick={() => loadBrief(true)}><Icon name="refresh" size={14} /></button></div>
      {#if brief.text}
        <div class="md" style="margin-top: 8px">{@html md(brief.text)}</div>
        <p class="tiny muted">{brief.cached ? "Sin cambios desde" : "Generado"} {brief.at ? dateTime(brief.at) : ""}</p>
      {:else}
        <ul class="plain small">
          {#each b.upcoming.slice(0, 4) as u}<li>{u.title}: {u.remaining_hours} h restantes, {u.late ? "no llega" : `termina ~${date(u.projected_finish, true)}`}</li>{/each}
          <li>{b.counts.active ?? 0} activas · {b.counts.pending ?? 0} pendientes · {b.counts.finished ?? 0} terminadas</li>
        </ul>
        {#if agent.status?.has_key}<button class="btn sm" disabled={briefBusy} onclick={() => loadBrief(true)}><Icon name="sparkles" size={13} />{briefBusy ? "Redactando…" : "Resumir con IA"}</button>{/if}
      {/if}
    </section>
  </div>

  <div class="grid g3" style="margin-top: 12px">
    <section class="card">
      <h3>Próximas entregas</h3>
      {#each b.upcoming as u (u.id)}
        <button class="line" onclick={() => openCommission(u.id)}>
          <span class="col grow" style="gap: 0; min-width: 0"><span class="ellipsis">{u.title}</span><span class="tiny muted">{u.remaining_hours} h de trabajo · termina ~{u.projected_finish ? date(u.projected_finish, true) : "—"}</span></span>
          <span class="chip" class:red={u.late} class:amber={!u.late && (daysUntil(u.due) ?? 9) <= 2}>{relDays(daysUntil(u.due))}</span>
        </button>
      {:else}<p class="small muted">Nada en los próximos 10 días.</p>{/each}
    </section>

    <section class="card">
      <h3>Problemas detectados</h3>
      {#each b.problems.slice(0, 8) as p}
        <button class="line" onclick={() => openCommission(p.commission_id)}>
          <span class="dot {SEV[p.severity]}"></span><span class="small grow">{p.message}</span>
        </button>
      {:else}<p class="small muted">Todo en orden.</p>{/each}
      {#if b.problems.length > 8}<p class="tiny muted">y {b.problems.length - 8} más</p>{/if}
    </section>

    <section class="card">
      <h3>Estado financiero</h3>
      <div class="kv"><span>Este mes (neto)</span><b class="num">{money(b.finance.month_net, b.finance.currency)}</b></div>
      <div class="kv"><span>Este año (neto)</span><b class="num">{money(b.finance.year_net, b.finance.currency)}</b></div>
      <div class="kv"><span>Por cobrar</span><b class="num" style="color: var(--orange)">{money(b.finance.to_collect, b.finance.currency)}</b></div>
      <div class="kv"><span>Pagos declarados sin verificar</span><b class="num">{money(b.finance.unverified, b.finance.currency)}</b></div>
      <button class="btn sm ghost" style="margin-top: 6px" onclick={() => go("finance")}>Ver finanzas</button>
      {#if b.reminders.length}
        <h3 style="margin-top: 12px">Recordatorios</h3>
        {#each b.reminders as r (r.id)}
          <div class="line static"><Icon name="clock" size={13} /><span class="small grow">{r.title}</span><button class="icon-btn" title="Hecho" onclick={async () => { await run(api.save("reminders", { id: r.id, done: true })); bump(); }}><Icon name="check" size={13} /></button></div>
        {/each}
      {/if}
    </section>
  </div>

  <section class="card" style="margin-top: 12px">
    <div class="row between"><h3 style="margin: 0">Resumen semanal</h3>
      <button class="btn sm" onclick={() => loadWeekly(true)}><Icon name="sparkles" size={13} />{weekly ? "Actualizar" : "Generar"}</button></div>
    {#if weekly}
      {#if weekly.text}<div class="md" style="margin-top: 8px">{@html md(weekly.text)}</div>{/if}
      <div class="row wrap small" style="margin-top: 8px; gap: 16px">
        <span>{weekly.data.completed.length} completados</span><span>{weekly.data.open_projects} abiertos · progreso medio {weekly.data.avg_progress}%</span>
        <span>Ingresos {money(weekly.data.income.net, weekly.data.income.currency)}</span><span>Capacidad libre 2 semanas: {hours(weekly.data.capacity_free_hours_next_2_weeks)}</span>
      </div>
    {:else}<p class="small muted">Proyectos completados, horas, ingresos, pagos pendientes y capacidad para aceptar comisiones.</p>{/if}
  </section>
{/if}

<button class="btn ghost sm" style="margin: 14px 0 8px; align-self: flex-start" onclick={() => (showMetrics = !showMetrics)}><Icon name={showMetrics ? "down" : "right"} size={13} />Métricas</button>
{#if showMetrics && d}
  <div class="grid g4">
    {#each [["day", "Hoy"], ["week", "Esta semana"], ["month", "Este mes"], ["year", "Este año"]] as [k, l]}
      <div class="card kpi"><span class="label">Ingresos netos · {l}</span><span class="value">{money(d.income[k].net, ccy)}</span><span class="sub">Bruto {money(d.income[k].gross, ccy)}</span></div>
    {/each}
  </div>
  <div class="card" style="margin-top: 12px">
    <div class="row between" style="margin-bottom: 8px"><h3 style="margin: 0">Ingresos recibidos</h3>
      <div class="seg">{#each [["day", "Día"], ["week", "Semana"], ["month", "Mes"], ["year", "Año"]] as [k, l]}<button class:on={period === k} onclick={() => (period = k)}>{l}</button>{/each}</div></div>
    <BarChart keys={d.chart.keys} series={d.chart.series} currency={ccy} labelOf={keyLabel} />
    <div class="row small" style="margin-top: 8px; gap: 18px"><span>Neto del periodo <b>{money(d.chart.net, ccy)}</b></span><span class="muted">Comisiones de plataformas {money(d.chart.fees, ccy)} · horas: {hours(d.hours.week)} semana, {hours(d.hours.month)} mes</span></div>
  </div>
{/if}

<style>
  .next { display: flex; align-items: center; gap: 12px; width: 100%; margin-top: 12px; padding: 12px 14px; border-color: rgba(255, 122, 26, 0.35); background: var(--orange-soft); color: inherit; font: inherit; cursor: pointer; }
  .next :global(svg) { color: var(--orange); flex: none; }
  .main { grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr); margin-top: 12px; }
  .members { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 14px; }
  .member { display: flex; flex-direction: column; gap: 4px; }
  .task { display: flex; align-items: center; gap: 8px; padding: 4px 0; border-bottom: 1px solid var(--line); }
  .ck { width: 16px; height: 16px; border-radius: 50%; border: 1.5px solid var(--line-strong); background: transparent; cursor: pointer; flex: none; transition: background 0.15s, border-color 0.15s; }
  .ck:hover { border-color: var(--green); background: var(--green-soft); }
  .lnk { all: unset; cursor: pointer; display: flex; flex-direction: column; min-width: 0; }
  .line { display: flex; align-items: center; gap: 8px; width: 100%; padding: 7px 6px; margin: 0 -6px; border: 0; background: transparent; border-radius: 6px; cursor: pointer; text-align: left; color: inherit; }
  .line:hover { background: var(--hover); }
  .line.static { cursor: default; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--muted); flex: none; }
  .dot.red { background: var(--red); }
  .dot.amber { background: var(--amber); }
  .kv { display: flex; justify-content: space-between; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--line); font-size: 12.5px; }
  .plain { margin: 8px 0; padding-left: 18px; }
  @media (max-width: 1100px) { .main { grid-template-columns: 1fr; } }
</style>
