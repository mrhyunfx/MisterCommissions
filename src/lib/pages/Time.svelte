<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, all, type Row } from "../api";
  import { app, run, bump, refreshRunning, openCommission, toast } from "../state.svelte";
  import { duration, dateTime, money, hours, iso, addDays, parseDate, isoDT } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";
  import Virtual from "../components/Virtual.svelte";

  let commissions: Row[] = $state([]);
  let tasks: Row[] = $state([]);
  let pick = $state({ commission: "" as string | number, task: "" as string | number, member: "" });
  let entries: Row[] = $state([]);
  let report: any = $state(null);
  let from = $state(iso(new Date(new Date().getFullYear(), new Date().getMonth(), 1)));
  let to = $state(iso(new Date()));
  let modal = $state<Row | null>(null);
  let recoverFor = $state<Row | null>(null);
  let recoverAt = $state("");
  let now = $state(Date.now());

  $effect(() => {
    all("commissions", { filters: { archived: false, status: { not: ["finished", "delivered", "cancelled"] } } }).then((r) => (commissions = r));
  });
  $effect(() => {
    tasks = [];
    if (pick.commission) api.list("tasks", { filters: { commission_id: Number(pick.commission), parent_id: null }, limit: 200 }).then((p) => (tasks = p.rows));
  });
  $effect(() => {
    app.version;
    api.list("time_entries", { limit: 1000, filters: { started_at: { gte: `${from}T00:00:00`, lte: `${to}T23:59:59` } } }).then((p) => (entries = p.rows));
    run(api.call("time_report", { from, to })).then((r) => r && (report = r));
  });
  $effect(() => {
    const t = setInterval(() => { if (!document.hidden && app.running.length) now = Date.now(); }, 1000);
    return () => clearInterval(t);
  });

  async function start() {
    if (!pick.commission) return toast("Elige una comisión", "error");
    const r = await run(api.call("timer_start", { commissionId: Number(pick.commission), taskId: pick.task ? Number(pick.task) : null, member: pick.member || null }), "Temporizador iniciado");
    if (r !== undefined) { await refreshRunning(); bump(); }
  }
  async function stop(id: number, at?: string) {
    if ((await run(api.call("timer_stop", { id, at: at ?? null }), "Sesión guardada")) !== undefined) { recoverFor = null; await refreshRunning(); bump(); }
  }
  async function discard(r: Row) {
    if (await ask("¿Descartar esta sesión abierta? Se enviará a la papelera.", { title: "Descartar sesión", kind: "warning" })) {
      await run(api.del("time_entries", r.id), "Sesión descartada");
      await refreshRunning();
      bump();
    }
  }
  async function saved(r: Row) {
    modal = null;
    const o: Row[] = await api.call("time_overlaps", { member: r.member, start: r.started_at, end: r.ended_at, exclude: r.id });
    if (o.length) toast(`Esta sesión se solapa con ${o.length} sesión(es): ${o.map((x) => x.commission).join(", ")}.`, "error");
    else toast("Sesión guardada", "ok");
    await refreshRunning();
  }

  const elapsed = (r: Row) => (now - (parseDate(r.started_at)?.getTime() ?? now)) / 1000;
  // Sesiones abiertas desde hace más de 12 h: casi seguro tras un cierre inesperado.
  const stale = $derived(app.running.filter((r) => elapsed(r) > 12 * 3600));
  const members = $derived([app.settings.owner_name || "Yo", ...(app.settings.team ?? [])]);
</script>

<div class="page-head">
  <div><h1>Control de tiempo</h1><p>Solo registra lo que tú inicias o escribes. Sin capturas ni seguimiento de actividad.</p></div>
  <button class="btn" onclick={() => (modal = {})}><Icon name="plus" size={14} />Sesión manual</button>
</div>

{#each stale as r (r.id)}
  <div class="alert" style="margin-bottom: 10px">
    <Icon name="alert" />
    <div class="grow small">Hay una sesión abierta desde {dateTime(r.started_at)} en «{r.commission_title}». Si la app se cerró inesperadamente, elige cómo cerrarla.</div>
    <button class="btn sm" onclick={() => { recoverFor = r; recoverAt = r.started_at.slice(0, 16); }}>Indicar hora de fin</button>
    <button class="btn sm" onclick={() => stop(r.id)}>Detener ahora</button>
    <button class="btn sm danger" onclick={() => discard(r)}>Descartar</button>
  </div>
{/each}

<div class="grid g2">
  <div class="card">
    <h3>Temporizador</h3>
    <div class="grid g2">
      <label class="field"><span>Comisión</span>
        <select class="select" bind:value={pick.commission}><option value="">—</option>{#each commissions as c (c.id)}<option value={c.id}>{c.code} · {c.title}</option>{/each}</select></label>
      <label class="field"><span>Tarea</span>
        <select class="select" bind:value={pick.task}><option value="">General</option>{#each tasks as t (t.id)}<option value={t.id}>{t.title}</option>{/each}</select></label>
      {#if (app.settings.team ?? []).length}
        <label class="field"><span>Integrante</span><select class="select" bind:value={pick.member}><option value="">{members[0]}</option>{#each app.settings.team as m}<option value={m}>{m}</option>{/each}</select></label>
      {/if}
    </div>
    <button class="btn accent" style="margin-top: 12px" onclick={start}><Icon name="play" size={14} />Iniciar</button>
    {#each app.running as r (r.id)}
      <div class="run">
        <span class="pulse"></span>
        <button class="lnk grow ellipsis" onclick={() => openCommission(r.commission_id, "time")}>{r.commission_title}{r.task_title ? ` · ${r.task_title}` : ""}{r.member ? ` · ${r.member}` : ""}</button>
        <span class="clock">{duration(elapsed(r), true)}</span>
        <button class="btn sm" onclick={() => stop(r.id)}><Icon name="stop" size={12} />Detener</button>
      </div>
    {/each}
  </div>

  <div class="card">
    <div class="row between"><h3 style="margin: 0">Informe</h3>
      <div class="row"><input class="input sm" type="date" bind:value={from} /><span class="muted">–</span><input class="input sm" type="date" bind:value={to} /></div>
    </div>
    {#if report}
      <div class="row wrap small" style="margin: 10px 0; gap: 18px">
        <span>Total <b>{duration(report.total_seconds)}</b></span>
        {#each report.members as m}<span>{m.member}: {duration(m.seconds)} · {money(m.share, report.currency)}</span>{/each}
      </div>
      <div class="rep">
        {#each report.commissions as c (c.commission_id)}
          {@const est = c.est_hours ? parseFloat(c.est_hours) : null}
          {@const real = c.total_seconds / 3600}
          <button class="rrow" onclick={() => openCommission(c.commission_id)}>
            <span class="ellipsis grow">{c.title}</span>
            <span class="small num">{duration(c.seconds)}</span>
            <span class="small muted num">{hours(real)} / {est ? hours(est) : "—"}</span>
            <span class="chip {est && real > est ? 'orange' : ''}">{money(c.hourly, report.currency)}/h</span>
          </button>
        {:else}<p class="muted small">Sin tiempo registrado en el periodo.</p>{/each}
      </div>
      <p class="tiny muted">Horas reales / estimadas. Ganancia por hora = neto cobrado ÷ horas totales. El reparto por integrante es proporcional a sus horas.</p>
    {/if}
  </div>
</div>

<h3 style="margin: 18px 0 8px">Historial</h3>
<div class="table grow" style="min-height: 260px">
  <div class="thead" style="grid-template-columns: 160px 1.5fr 1fr 110px 90px 70px"><span>Inicio</span><span>Comisión</span><span>Tarea · integrante</span><span>Fin</span><span class="right">Duración</span><span></span></div>
  <Virtual items={entries}>
    {#snippet row(e: Row)}
      <div class="trow" style="grid-template-columns: 160px 1.5fr 1fr 110px 90px 70px" role="button" tabindex="0" onclick={() => (modal = e)} onkeydown={(ev) => ev.key === "Enter" && (modal = e)}>
        <span class="small">{dateTime(e.started_at)}</span>
        <span class="ellipsis">{e.commission_title}</span>
        <span class="small muted ellipsis">{e.task_title ?? "General"}{e.member ? ` · ${e.member}` : ""}{e.manual ? " · manual" : ""}</span>
        <span class="small">{e.ended_at ? dateTime(e.ended_at) : "en curso"}</span>
        <span class="right num small">{duration(e.seconds)}</span>
        <span class="right"><button class="icon-btn danger" title="Papelera" onclick={(ev) => { ev.stopPropagation(); run(api.del("time_entries", e.id), "Sesión enviada a la papelera").then(bump); }}><Icon name="trash" size={14} /></button></span>
      </div>
    {/snippet}
    {#snippet empty()}<div class="empty small">Sin sesiones en el periodo.</div>{/snippet}
  </Virtual>
</div>

<Modal open={modal !== null} title={modal?.id ? "Editar sesión" : "Sesión manual"} onclose={() => (modal = null)}>
  {#if modal}
    <EntityForm name="time_entries" value={modal} defaults={{ manual: true, started_at: isoDT(addDays(new Date(), 0)).slice(0, 16) }} refFilter={{ task_id: (t, f) => t.commission_id == f.commission_id }} oncancel={() => (modal = null)} onsaved={saved} />
  {/if}
</Modal>

<Modal open={recoverFor !== null} title="Cerrar sesión recuperada" onclose={() => (recoverFor = null)}>
  {#if recoverFor}
    <p class="small">Inicio: {dateTime(recoverFor.started_at)}. ¿A qué hora dejaste de trabajar?</p>
    <input class="input" type="datetime-local" bind:value={recoverAt} />
    <div class="row" style="justify-content: flex-end; margin-top: 12px"><button class="btn primary" onclick={() => stop(recoverFor!.id, recoverAt)}>Guardar</button></div>
  {/if}
</Modal>

<style>
  .run { display: flex; align-items: center; gap: 10px; margin-top: 10px; padding: 10px 12px; border-radius: 8px; background: var(--orange-soft); }
  .pulse { width: 8px; height: 8px; border-radius: 50%; background: var(--orange); flex: none; }
  .clock { font-size: 20px; font-weight: 300; font-variant-numeric: tabular-nums; }
  .lnk { all: unset; cursor: pointer; }
  .rep { display: flex; flex-direction: column; max-height: 280px; overflow: auto; }
  .rrow { display: flex; align-items: center; gap: 10px; padding: 7px 4px; border: 0; border-bottom: 1px solid var(--line); background: transparent; color: inherit; cursor: pointer; text-align: left; }
  .rrow:hover { background: var(--hover); }
</style>
