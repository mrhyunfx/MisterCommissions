<script lang="ts">
  import { save as saveDialog } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../api";
  import { app, run, openCommission, toast, opts } from "../state.svelte";
  import { iso, addDays, parseDate, date, time, hours } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";

  let view = $state<"month" | "week" | "day" | "gantt">("month");
  let cursor = $state(new Date());
  let data: { items: Row[]; gantt: Row[] } = $state({ items: [], gantt: [] });
  let overview: any = $state(null);
  let eventModal = $state<Row | null>(null);
  let acc = $state({ hours: "", due: "", priority: "normal" });
  let accResult: any = $state(null);

  const range = $derived.by(() => {
    const d = new Date(cursor.getFullYear(), cursor.getMonth(), cursor.getDate());
    if (view === "day") return [d, d];
    if (view === "week") {
      const s = addDays(d, -((d.getDay() + 6) % 7));
      return [s, addDays(s, 6)];
    }
    if (view === "gantt") {
      const s = addDays(d, -((d.getDay() + 6) % 7) - 7);
      return [s, addDays(s, 7 * 9 - 1)];
    }
    const first = new Date(d.getFullYear(), d.getMonth(), 1);
    const s = addDays(first, -((first.getDay() + 6) % 7));
    return [s, addDays(s, 41)];
  });
  const days = $derived(Array.from({ length: Math.round((range[1].getTime() - range[0].getTime()) / 86400000) + 1 }, (_, i) => addDays(range[0], i)));

  $effect(() => {
    app.version;
    const [f, t] = range;
    run(api.call("calendar", { from: iso(f), to: iso(t) })).then((r) => r && (data = r));
    run(api.call("production_overview")).then((r) => r && (overview = r));
  });

  let member = $state("all");
  let picked = $state<Date | null>(null);
  const members = $derived([...new Set(data.items.filter((i) => i.member).map((i) => i.member))] as string[]);
  // Orden dentro del día: entregas, inicios, eventos, trabajo planificado y fines previstos.
  const ORDER: Record<string, number> = { due: 0, start: 1, event: 2, work: 3, projected: 4 };
  function itemsOn(d: Date) {
    const k = iso(d);
    return data.items
      .filter((i) => (i.type === "event" ? i.date === k || (i.all_day && i.date <= k && i.end?.slice(0, 10) >= k) : i.date === k))
      .filter((i) => member === "all" || i.type !== "work" || i.member === member)
      .sort((a, b) => (ORDER[a.type] ?? 9) - (ORDER[b.type] ?? 9));
  }
  const label = (i: Row) =>
    i.type === "work" ? `${i.member ? i.member + ": " : ""}${i.title}` : i.type === "projected" ? `Fin previsto (interno): ${i.title}` : i.title;
  const sub = (i: Row) =>
    i.type === "due" ? "Entrega acordada" : i.type === "start" ? "Inicio" : i.type === "work" ? `${i.commission} · ${i.hours} h en total` : i.type === "projected" ? "Sin fecha confirmada con el cliente: estimación interna" : `${opts("calendar_events", "kind").find((o) => o[0] === i.kind)?.[1]}${i.all_day ? " · todo el día" : ` · ${time(i.start)}–${time(i.end)}`}${i.recurring ? " · semanal" : ""}`;
  function shift(n: number) {
    const d = new Date(cursor);
    if (view === "month") d.setMonth(d.getMonth() + n);
    else if (view === "day") d.setDate(d.getDate() + n);
    else d.setDate(d.getDate() + 7 * n);
    cursor = d;
  }
  const title = $derived(
    view === "month"
      ? new Intl.DateTimeFormat("es-MX", { month: "long", year: "numeric" }).format(cursor)
      : view === "day"
        ? new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(cursor)
        : `${date(iso(range[0]), true)} – ${date(iso(range[1]))}`,
  );
  const todayKey = iso(new Date());
  const KIND_COLOR: Record<string, string> = { block: "var(--muted)", rest: "var(--green)", university: "var(--violet)", personal: "var(--amber)", revision: "var(--blue-2)", delivery: "var(--orange)", other: "var(--text-2)" };

  async function exportIcs() {
    const p = await saveDialog({ title: "Exportar calendario", defaultPath: "MisterCommissions.ics", filters: [{ name: "iCalendar", extensions: ["ics"] }] });
    if (p) await run(api.call("ics_export", { path: p }), "Calendario exportado");
  }
  async function accept() {
    const h = parseFloat(acc.hours);
    if (!(h > 0)) return toast("Indica las horas estimadas del nuevo trabajo", "error");
    accResult = await run(api.call("planner_accept", { hours: h, due: acc.due || null, priority: acc.priority }));
  }
  function click(i: Row) {
    if (i.type === "event") api.get("calendar_events", i.event_id).then((e) => (eventModal = e));
    else openCommission(i.commission_id);
  }

  // Gantt
  const gStart = $derived(range[0].getTime());
  const gSpan = $derived(range[1].getTime() - range[0].getTime() + 86400000);
  function pos(s: string | null) {
    const d = parseDate(s);
    if (!d) return null;
    return Math.min(100, Math.max(0, ((d.getTime() - gStart) / gSpan) * 100));
  }
</script>

<div class="page-head">
  <div><h1>{title.charAt(0).toUpperCase() + title.slice(1)}</h1><p>Trabajo planificado por integrante, entregas, revisiones, descansos y bloqueos</p></div>
  <div class="row">
    {#if members.length}<select class="select sm" style="width: auto" bind:value={member}><option value="all">Todo el equipo</option>{#each members as m}<option value={m}>{m}</option>{/each}</select>{/if}
    <div class="seg">{#each [["day", "Día"], ["week", "Semana"], ["month", "Mes"], ["gantt", "Gantt"]] as [k, l]}<button class:on={view === k} onclick={() => (view = k as any)}>{l}</button>{/each}</div>
    <button class="icon-btn" onclick={() => shift(-1)} aria-label="Anterior"><Icon name="left" /></button>
    <button class="btn sm" onclick={() => (cursor = new Date())}>Hoy</button>
    <button class="icon-btn" onclick={() => shift(1)} aria-label="Siguiente"><Icon name="right" /></button>
    <button class="btn sm" onclick={() => (eventModal = { all_day: true, kind: "block", start_at: `${iso(cursor)}T00:00` })}><Icon name="plus" size={14} />Evento o bloqueo</button>
    <button class="btn sm" onclick={exportIcs}><Icon name="download" size={14} />ICS</button>
  </div>
</div>

<div class="layout grow">
  <div class="cal card flat">
    {#if view === "month" || view === "week"}
      <div class="wd">{#each ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"] as w}<span>{w}</span>{/each}</div>
      <div class="mgrid" class:week={view === "week"}>
        {#each days as d (d.getTime())}
          {@const k = iso(d)}
          {@const list = itemsOn(d)}
          {@const max = view === "week" ? 14 : 4}
          <div class="cell" class:other={view === "month" && d.getMonth() !== cursor.getMonth()} class:today={k === todayKey} class:picked={picked && iso(picked) === k} role="button" tabindex="0" onclick={() => (picked = d)} onkeydown={(e) => e.key === "Enter" && (picked = d)}>
            <button class="dn" title="Ver el día" onclick={(e) => { e.stopPropagation(); cursor = d; view = "day"; }}>{d.getDate()}</button>
            {#each list.slice(0, max) as i}
              <button class="ev {i.type}" style="--c: {i.type === 'event' ? KIND_COLOR[i.kind] : (i.color ?? 'var(--blue)')}" onclick={(e) => { e.stopPropagation(); click(i); }} title="{label(i)} — {sub(i)}">
                {#if i.type === "due"}<Icon name="bolt" size={11} />{:else if i.type === "start"}<Icon name="play" size={10} />{/if}
                <span class="ellipsis">{i.type === "event" && !i.all_day ? `${time(i.start)} ` : ""}{label(i)}</span>
              </button>
            {/each}
            {#if list.length > max}<span class="more tiny muted">+{list.length - max} más</span>{/if}
          </div>
        {/each}
      </div>
    {:else if view === "day"}
      <div class="dayv">
        {#each itemsOn(cursor) as i}
          <button class="dayitem" onclick={() => click(i)}>
            <i style="background: {i.type === 'event' ? KIND_COLOR[i.kind] : (i.color ?? 'var(--blue)')}"></i>
            <span class="col grow" style="gap: 0"><b>{label(i)}</b><span class="small muted">{sub(i)}</span></span>
          </button>
        {:else}<div class="empty">Nada programado este día.</div>{/each}
      </div>
    {:else}
      <div class="gantt">
        <div class="gscale">{#each Array.from({ length: 9 }, (_, w) => addDays(range[0], w * 7)) as w}<span style="left: {((w.getTime() - gStart) / gSpan) * 100}%">{date(iso(w), true)}</span>{/each}
          {#if pos(todayKey) !== null}<i class="now" style="left: {pos(todayKey)}%"></i>{/if}
        </div>
        {#each data.gantt as g (g.id)}
          {@const s = pos(g.start ?? g.due)}
          {@const e = pos(g.due ?? g.start)}
          {@const pf = pos(g.projected_finish)}
          <button class="grow-row" onclick={() => openCommission(g.id)}>
            <span class="gl ellipsis small">{g.title}</span>
            <span class="gtrack">
              {#if s !== null && e !== null}<span class="bar" style="left: {s}%; width: {Math.max(1.2, e - s)}%; --c: {g.color ?? 'var(--blue)'}"><i style="width: {g.progress}%"></i></span>{/if}
              {#if pf !== null}<span class="pf" class:late={g.late} style="left: {pf}%" title="Fin proyectado {date(g.projected_finish)}"></span>{/if}
            </span>
          </button>
        {:else}<div class="empty">Sin comisiones con fechas en este rango.</div>{/each}
        <p class="tiny muted">La barra va del inicio a la entrega acordada; el rombo marca el fin proyectado según tu capacidad (rojo si llega tarde). Nada se mueve automáticamente.</p>
      </div>
    {/if}
  </div>

  <aside class="col">
    {#if picked}
      <div class="card col" style="gap: 6px">
        <div class="row between"><h3 style="margin: 0">{new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(picked)}</h3><button class="icon-btn" title="Cerrar" onclick={() => (picked = null)}><Icon name="x" size={14} /></button></div>
        {#each itemsOn(picked) as i}
          <button class="dayitem compact" onclick={() => click(i)}>
            <i style="background: {i.type === 'event' ? KIND_COLOR[i.kind] : (i.color ?? 'var(--blue)')}"></i>
            <span class="col grow" style="gap: 0; min-width: 0"><span class="small ellipsis"><b>{label(i)}</b></span><span class="tiny muted ellipsis">{sub(i)}</span></span>
          </button>
        {:else}<p class="small muted">Nada programado.</p>{/each}
      </div>
    {/if}
    <div class="card">
      <h3>¿Puedo aceptar otra comisión?</h3>
      <div class="col">
        <label class="field"><span>Horas estimadas</span><input class="input" inputmode="decimal" bind:value={acc.hours} placeholder="p. ej. 12" /></label>
        <label class="field"><span>Fecha de entrega solicitada</span><input class="input" type="date" bind:value={acc.due} /></label>
        <label class="field"><span>Prioridad</span><select class="select" bind:value={acc.priority}>{#each opts("commissions", "priority") as [k, l]}<option value={k}>{l}</option>{/each}</select></label>
        <button class="btn primary" onclick={accept}>Calcular</button>
      </div>
      {#if accResult}
        <div class="alert {accResult.feasible ? 'green' : 'red'}" style="margin-top: 10px"><span class="small">{accResult.message}</span></div>
        {#each accResult.newly_late as j}<p class="tiny muted">Se retrasaría: {j.title} (entrega {date(j.due, true)})</p>{/each}
      {/if}
    </div>
    {#if overview}
      {@const p = overview.plan}
      <div class="card small col" style="gap: 6px">
        <h3 style="margin: 0">Carga del equipo</h3>
        <span>{hours(p.commissions.reduce((n: number, c: any) => n + c.remaining_hours, 0))} de trabajo pendiente (con margen)</span>
        {#each p.members as m}
          {@const w = m.weeks?.[0]}
          <span class="row between"><span>{m.name}</span><span class="muted">{w ? `${hours(w[0])} de ${hours(w[1])} esta semana` : "—"}</span></span>
          {#if w}<span class="load"><i style="width: {Math.min(100, (w[0] / Math.max(w[1], 0.1)) * 100)}%" class:full={w[0] >= w[1] - 0.05}></i></span>{/if}
        {/each}
        {#each p.commissions.filter((c: any) => c.late) as c}<span class="row" style="align-items: flex-start"><Icon name="alert" size={14} class="warn" /><span>«{c.title}» no llega a su entrega (proyección {c.projected_finish ? date(c.projected_finish, true) : "sin capacidad"}).</span></span>{/each}
        {#each overview.proposals ?? [] as pr}<span class="tiny muted">💡 «{pr.title}»: {(pr.options ?? []).join(" · ")}</span>{/each}
        <span class="tiny muted">El plan respeta los horarios, la disponibilidad temporal y los bloqueos de cada integrante. Nada mueve las entregas acordadas.</span>
      </div>
    {/if}
  </aside>
</div>

<Modal open={eventModal !== null} title={eventModal?.id ? "Editar evento" : "Nuevo evento o bloqueo"} onclose={() => (eventModal = null)}>
  {#if eventModal}
    <EntityForm name="calendar_events" value={eventModal.id ? eventModal : {}} defaults={eventModal.id ? {} : eventModal} oncancel={() => (eventModal = null)} onsaved={() => { eventModal = null; toast("Evento guardado", "ok"); }} />
    {#if eventModal.id}
      <button class="btn danger sm" style="margin-top: 8px" onclick={async () => { await run(api.del("calendar_events", eventModal!.id), "Evento enviado a la papelera"); eventModal = null; app.version++; }}><Icon name="trash" size={14} />Eliminar</button>
    {/if}
  {/if}
</Modal>

<style>
  .load { display: block; height: 4px; border-radius: 99px; background: var(--line); overflow: hidden; }
  .load i { display: block; height: 100%; background: var(--blue); }
  .load i.full { background: var(--orange); }
  .layout { display: grid; grid-template-columns: minmax(0, 1fr) 300px; gap: 12px; min-height: 0; }
  .cal { padding: 0; overflow: auto; display: flex; flex-direction: column; }
  .wd { display: grid; grid-template-columns: repeat(7, 1fr); font-size: 11.5px; color: var(--muted); padding: 6px 0; }
  .wd span { padding-left: 8px; }
  .mgrid { flex: 1; display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); grid-auto-rows: minmax(96px, 1fr); border-top: 1px solid var(--line); border-left: 1px solid var(--line); }
  .mgrid.week { grid-auto-rows: minmax(360px, 1fr); }
  .cell { border-right: 1px solid var(--line); border-bottom: 1px solid var(--line); padding: 4px; display: flex; flex-direction: column; gap: 2px; min-width: 0; overflow: hidden; }
  .cell.other .dn { color: var(--muted); }
  .cell.other { background: rgba(127, 127, 140, 0.03); }
  .cell.today .dn { background: var(--blue); color: #fff; }
  .dn { all: unset; cursor: pointer; font-size: 12px; width: 22px; height: 22px; display: grid; place-items: center; border-radius: 50%; }
  .dn:hover { background: var(--hover); }
  .ev { display: flex; align-items: center; gap: 4px; width: 100%; height: 20px; padding: 0 6px; border: 0; border-radius: 4px; cursor: pointer; font-size: 11.5px; text-align: left; color: var(--text); background: color-mix(in srgb, var(--c) 16%, transparent); border-left: 2px solid var(--c); }
  .ev.due { font-weight: 700; }
  .ev.work { background: color-mix(in srgb, var(--c) 10%, transparent); font-size: 11px; }
  .ev.projected { border-left-style: dashed; opacity: 0.75; --c: var(--muted); }
  .cell.picked { box-shadow: inset 0 0 0 1px var(--blue); }
  .cell { cursor: pointer; }
  .more { padding-left: 6px; }
  .dayitem.compact { padding: 6px 8px; }
  .ev:hover { background: color-mix(in srgb, var(--c) 26%, transparent); }
  .dayv { padding: 12px; display: flex; flex-direction: column; gap: 6px; }
  .dayitem { display: flex; gap: 10px; align-items: center; padding: 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--surface); text-align: left; color: inherit; cursor: pointer; }
  .dayitem i { width: 4px; align-self: stretch; border-radius: 2px; }
  .gantt { padding: 12px; display: flex; flex-direction: column; gap: 4px; }
  .gscale { position: relative; height: 22px; margin-left: 190px; border-bottom: 1px solid var(--line); }
  .gscale span { position: absolute; font-size: 10.5px; color: var(--muted); }
  .now { position: absolute; top: 0; height: 100vh; width: 1px; background: var(--orange); opacity: 0.5; pointer-events: none; }
  .grow-row { display: grid; grid-template-columns: 180px 1fr; gap: 10px; align-items: center; height: 30px; border: 0; background: transparent; color: inherit; cursor: pointer; border-radius: 6px; padding: 0 4px; text-align: left; }
  .grow-row:hover { background: var(--hover); }
  .gtrack { position: relative; height: 14px; }
  .bar { position: absolute; top: 0; height: 14px; border-radius: 4px; background: color-mix(in srgb, var(--c) 30%, transparent); overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--c); opacity: 0.85; }
  .pf { position: absolute; top: 1px; width: 10px; height: 10px; transform: translateX(-5px) rotate(45deg); background: var(--green); border: 1px solid var(--bg); }
  .pf.late { background: var(--red); }
  :global(.warn) { color: var(--orange); flex: none; margin-top: 2px; }
  @media (max-width: 1100px) { .layout { grid-template-columns: 1fr; } }
</style>
