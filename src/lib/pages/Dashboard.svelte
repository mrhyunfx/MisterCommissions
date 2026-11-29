<script lang="ts">
  import { api } from "../api";
  import { app, openCommission, go, run, bump, toast } from "../state.svelte";
  import { agent, md } from "../agent.svelte";
  import { money, date, relDays, hours, parseDate, daysUntil, dateTime } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import BarChart from "../components/BarChart.svelte";
  import AgentBar from "../components/AgentBar.svelte";

  let period = $state("month");
  let w: any = $state(null);
  let d: any = $state(null);
  let q: any = $state(null);
  let brief: any = $state(null);
  let briefBusy = $state(false);
  let showMetrics = $state(false);

  // Todo sale de SQL/Rust (workspace, dashboard, ai_quota): funciona aunque la cuota de IA esté agotada.
  $effect(() => {
    app.version;
    app.settings.display_currency;
    run(api.call("workspace")).then((r) => r && (w = r));
    run(api.call("dashboard", { period })).then((r) => r && (d = r));
    api.call("ai_quota").then((r) => (q = r)).catch(() => {});
  });

  async function aiSummary() {
    briefBusy = true;
    const r = await run(api.call<any>("brief_get", { kind: "daily", force: true }));
    if (r) {
      brief = r;
      if (r.error) toast(r.error, "error");
    }
    briefBusy = false;
  }
  async function done(taskId: number) {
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
  const hello = $derived(app.settings.owner_name ? `Hola, ${app.settings.owner_name}` : "Centro de trabajo");
  const PRIO: Record<string, string> = { urgent: "red", high: "orange", normal: "", low: "" };
  const STATUS: Record<string, string> = Object.fromEntries(
    (app.schema?.entities.find((e: any) => e.name === "commissions")?.cols.find((c: any) => c.name === "status")?.options ?? []).map((o: any) => [o[0], o[1]]),
  );
  const ENT: Record<string, string> = { commissions: "Comisión", clients: "Cliente", tasks: "Tarea", payments: "Pago", members: "Integrante", inbox: "Bandeja", reminders: "Recordatorio", availability: "Disponibilidad", categories: "Categoría" };
  const ACT: Record<string, string> = { create: "creado", update: "actualizado", delete: "a la papelera", restore: "restaurado", purge: "eliminado", ai_import: "importado con IA" };
  const upcoming7 = $derived((w?.upcoming ?? []).filter((u: any) => (daysUntil(u.due) ?? 99) <= 7).length);
  const qTone = $derived(!q || ["unavailable", "paused", "exhausted"].includes(q.status) ? "" : q.pct_available > 50 ? "green" : q.pct_available >= 20 ? "amber" : "red");
</script>

<div class="page-head">
  <div>
    <h1>{hello}</h1>
    <p>{new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(new Date())}{w ? ` · ${w.members.reduce((s: number, m: any) => s + m.available_hours_today, 0)} h disponibles hoy` : ""}</p>
  </div>
  <button class="btn sm" onclick={() => go("inbox")}><Icon name="inbox" size={14} />Atención{agent.status?.inbox_open ? ` · ${agent.status.inbox_open}` : ""}</button>
</div>

<AgentBar placeholder="«¿Qué tenemos que hacer hoy?» · «Ya terminé la animación de Luna» · «Esta semana solo puedo una hora al día»" />

{#if w}
  {#if w.next_action}
    <div class="next"><Icon name="bolt" size={15} /><span class="tiny muted">Siguiente acción</span><b class="small">{w.next_action}</b></div>
  {/if}

  <div class="kpis">
    <button class="kpi" onclick={() => go("commissions")}><span>Activas</span><b>{w.counts.active ?? 0}</b></button>
    <button class="kpi" onclick={() => go("commissions")}><span>Finalizadas</span><b>{w.counts.finished ?? 0}</b></button>
    <button class="kpi" onclick={() => go("calendar")}><span>Entregas · 7 días</span><b>{upcoming7}</b></button>
    <button class="kpi" onclick={() => go("finance")}><span>Ingresos del mes</span><b class="num">{money(w.finance.month_net, w.finance.currency)}</b></button>
    <button class="kpi" onclick={() => go("finance")}><span>Por cobrar</span><b class="num">{money(w.finance.to_collect, w.finance.currency)}</b></button>
    <button class="kpi" class:warn={w.unverified_payments > 0} onclick={() => go("inbox")}><span>Pagos sin verificar</span><b>{w.unverified_payments}</b></button>
    <button class="kpi" class:warn={w.unanswered_total > 0} onclick={() => go("discord")}><span>Sin responder</span><b>{w.unanswered_total}</b></button>
    <div class="kpi"><span>✦ Gemini</span><b class={qTone}>{q ? (q.status === "ok" ? `${q.pct_available} %` : q.status === "exhausted" ? "agotada" : "pausa") : "—"}</b></div>
  </div>

  <div class="grid top">
    {#each w.members as m (m.id)}
      <section class="card member">
        <div class="row between">
          <b class="row" style="gap: 6px"><span class="sw" style="background: {m.color ?? 'var(--blue)'}"></span>{m.name}</b>
          <span class="tiny muted">hoy {m.available_hours_today} h{m.week ? ` · semana ${hours(m.week[0])} de ${hours(m.week[1])}` : ""}</span>
        </div>
        {#if m.week}<div class="load"><span style="width: {Math.min(100, (m.week[0] / Math.max(m.week[1], 0.1)) * 100)}%"></span></div>{/if}
        <div class="tasks">
          {#each m.next as t (t.task_id)}
            <div class="task">
              <button class="ck" title="Marcar como hecha" aria-label="Completar" onclick={() => done(t.task_id)}></button>
              <button class="lnk grow" onclick={() => openCommission(t.commission_id, "tasks")}>
                <span class="small">{t.title}</span>
                <span class="tiny muted">{t.commission}</span>
              </button>
              {#if PRIO[t.priority]}<span class="dot {PRIO[t.priority]}" title="Prioridad {t.priority}"></span>{/if}
              <span class="tiny muted num">{t.hours} h</span>
              <span class="chip tiny">{t.start === w.date ? "hoy" : date(t.start, true)}</span>
            </div>
          {:else}
            <p class="small muted">{m.available_hours_today > 0 ? "Sin tareas planificadas esta semana." : "Día libre."}</p>
          {/each}
        </div>
      </section>
    {/each}
    <section class="card side">
      <h3>Proyectos en riesgo</h3>
      {#each w.at_risk as c (c.id)}
        <button class="line" onclick={() => openCommission(c.id)}><span class="dot red"></span><span class="small grow ellipsis">{c.title}</span><span class="tiny muted">{c.late ? "no llega" : `${c.slack_days} d de margen`}</span></button>
      {:else}<p class="small muted">Ninguno.</p>{/each}
      <h3 style="margin-top: 10px">Clientes esperando respuesta</h3>
      {#each w.unanswered as t (t.id)}
        <button class="line" onclick={() => run(api.call("open_url", { url: t.url }))}><Icon name="send" size={12} /><span class="small grow ellipsis">{t.client ?? `#${t.name}`}</span><span class="tiny muted">{dateTime(t.since)}</span></button>
      {:else}<p class="small muted">Nadie esperando.</p>{/each}
    </section>
  </div>

  <div class="grid bottom">
    <section class="card">
      <h3>Producción</h3>
      {#each w.production as c (c.id)}
        <button class="prod" onclick={() => openCommission(c.id)}>
          <span class="col grow" style="gap: 2px; min-width: 0">
            <span class="row small" style="gap: 6px"><span class="ellipsis">{c.title}</span>{#if c.status}<span class="chip tiny">{STATUS[c.status] ?? c.status}</span>{/if}</span>
            <span class="bar"><span style="width: {c.progress ?? 0}%" class:late={c.late}></span></span>
          </span>
          <span class="tiny muted right">{c.progress ?? 0}% tareas<br />{c.remaining_hours} h · {c.due ? relDays(daysUntil(c.due)) : "sin fecha"}</span>
        </button>
      {:else}<p class="small muted">Sin trabajo abierto.</p>{/each}
    </section>
    <section class="card">
      <h3>Actividad reciente</h3>
      {#each w.activity as a}
        <div class="act tiny"><span class="muted">{dateTime(a.at)}</span><span>{ENT[a.entity] ?? a.entity} {a.entity_id ?? ""} · {ACT[a.action] ?? a.action}</span></div>
      {:else}<p class="small muted">Sin actividad.</p>{/each}
    </section>
    <section class="card">
      <h3>Hoy en finanzas y recordatorios</h3>
      <div class="kv"><span>Neto del año</span><b class="num">{money(w.finance.year_net, w.finance.currency)}</b></div>
      <div class="kv"><span>Declarado sin verificar</span><b class="num">{money(w.finance.unverified, w.finance.currency)}</b></div>
      {#each w.reminders as r (r.id)}
        <div class="line static"><Icon name="clock" size={13} /><span class="small grow">{r.title}</span><button class="icon-btn" title="Hecho" onclick={async () => { await run(api.save("reminders", { id: r.id, done: true })); bump(); }}><Icon name="check" size={13} /></button></div>
      {/each}
      <button class="btn sm ghost" style="margin-top: 6px" disabled={briefBusy || !agent.status?.has_key} onclick={aiSummary}><Icon name="sparkles" size={13} />{briefBusy ? "Redactando…" : "Resumen redactado por IA"}</button>
      {#if brief?.text}<div class="md small" style="margin-top: 6px">{@html md(brief.text)}</div>{/if}
    </section>
  </div>
{/if}

<button class="btn ghost sm" style="margin: 12px 0 6px; align-self: flex-start" onclick={() => (showMetrics = !showMetrics)}><Icon name={showMetrics ? "down" : "right"} size={13} />Métricas de ingresos</button>
{#if showMetrics && d}
  <div class="card">
    <div class="row between" style="margin-bottom: 8px"><h3 style="margin: 0">Ingresos recibidos</h3>
      <div class="seg">{#each [["day", "Día"], ["week", "Semana"], ["month", "Mes"], ["year", "Año"]] as [k, l]}<button class:on={period === k} onclick={() => (period = k)}>{l}</button>{/each}</div></div>
    <BarChart keys={d.chart.keys} series={d.chart.series} currency={ccy} labelOf={keyLabel} />
    <div class="row small" style="margin-top: 8px; gap: 18px"><span>Neto del periodo <b>{money(d.chart.net, ccy)}</b></span><span class="muted">Comisiones de plataformas {money(d.chart.fees, ccy)} · horas: {hours(d.hours.week)} semana, {hours(d.hours.month)} mes</span></div>
  </div>
{/if}

<style>
  .next { display: flex; align-items: center; gap: 8px; margin-top: 10px; padding: 8px 12px; border-radius: 10px; border: 1px solid rgba(255, 122, 26, 0.3); background: var(--orange-soft); }
  .next :global(svg) { color: var(--orange); flex: none; }
  .kpis { display: grid; grid-template-columns: repeat(8, minmax(0, 1fr)); gap: 8px; margin-top: 10px; }
  .kpi { display: flex; flex-direction: column; gap: 2px; padding: 9px 11px; border-radius: 10px; border: 1px solid var(--line); background: var(--surface); color: inherit; font: inherit; text-align: left; cursor: pointer; transition: border-color 0.15s; animation: rise 0.25s ease-out both; }
  .kpi:hover { border-color: rgba(91, 140, 255, 0.35); }
  .kpi span { font-size: 11px; color: var(--text-2); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .kpi b { font-size: 17px; font-weight: 700; }
  .kpi.warn b { color: var(--amber); }
  .kpi b.green { color: var(--green); }
  .kpi b.amber { color: var(--amber); }
  .kpi b.red { color: var(--red); }
  .top { grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) minmax(260px, 0.8fr); margin-top: 10px; }
  .bottom { grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr) minmax(0, 1fr); margin-top: 10px; }
  .card { animation: rise 0.3s ease-out both; }
  @keyframes rise { from { opacity: 0; transform: translateY(4px); } to { opacity: 1; transform: none; } }
  h3 { margin: 0 0 6px; font-size: 13px; }
  .member { display: flex; flex-direction: column; gap: 6px; }
  .sw { width: 9px; height: 9px; border-radius: 50%; }
  .load, .bar { display: block; height: 4px; border-radius: 99px; background: var(--line); overflow: hidden; }
  .load span, .bar span { display: block; height: 100%; background: var(--blue); border-radius: 99px; transition: width 0.4s ease; }
  .bar span.late { background: var(--red); }
  .tasks { display: flex; flex-direction: column; max-height: 300px; overflow: auto; }
  .task { display: flex; align-items: center; gap: 8px; padding: 5px 0; border-bottom: 1px solid var(--line); }
  .ck { width: 15px; height: 15px; border-radius: 50%; border: 1.5px solid var(--line-strong); background: transparent; cursor: pointer; flex: none; transition: background 0.15s, border-color 0.15s; }
  .ck:hover { border-color: var(--green); background: var(--green-soft); }
  .lnk { all: unset; cursor: pointer; display: flex; flex-direction: column; min-width: 0; }
  .line, .prod { display: flex; align-items: center; gap: 8px; width: 100%; padding: 6px; margin: 0 -6px; border: 0; background: transparent; border-radius: 6px; cursor: pointer; text-align: left; color: inherit; font: inherit; }
  .line:hover, .prod:hover { background: var(--hover); }
  .line.static { cursor: default; }
  .right { text-align: right; flex: none; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--muted); flex: none; }
  .dot.red { background: var(--red); }
  .dot.orange { background: var(--orange); }
  .task .num, .task .chip { white-space: nowrap; flex: none; }
  .act { display: flex; gap: 8px; padding: 3px 0; border-bottom: 1px solid var(--line); }
  .kv { display: flex; justify-content: space-between; gap: 10px; padding: 5px 0; border-bottom: 1px solid var(--line); font-size: 12.5px; }
  @media (max-width: 1250px) { .kpis { grid-template-columns: repeat(4, minmax(0, 1fr)); } .top, .bottom { grid-template-columns: 1fr 1fr; } }
</style>
