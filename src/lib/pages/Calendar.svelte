<script lang="ts" module>
  const keep = { view: "month" as "month" | "week" | "gantt", cursor: new Date(), status: "", member: "", work: false };
</script>

<script lang="ts">
  import { save as saveDialog, ask } from "@tauri-apps/plugin-dialog";
  import { fly } from "svelte/transition";
  import { api, type Row } from "../api";
  import { app, run, bump, openCommission, toast, opts, optLabel } from "../state.svelte";
  import { iso, addDays, parseDate, date, time, hours, daysUntil, relDays } from "../fmt";
  import { ms } from "../prefs.svelte";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";

  let view = $state(keep.view);
  let cursor = $state(keep.cursor);
  let status = $state(keep.status);
  let member = $state(keep.member);
  let work = $state(keep.work);
  let picked = $state(iso(new Date()));
  let dir = $state(0);
  let data: { items: Row[]; gantt: Row[] } = $state({ items: [], gantt: [] });
  let upcoming: Row[] = $state([]);
  let overview: any = $state(null);
  let form = $state<{ entity: "calendar_events" | "reminders"; value: Row } | null>(null);
  let acc = $state({ hours: "", due: "", priority: "normal" });
  let accResult: any = $state(null);
  $effect(() => {
    Object.assign(keep, { view, cursor, status, member, work });
  });

  const monday = (d: Date) => addDays(d, -((d.getDay() + 6) % 7));
  const range = $derived.by(() => {
    const d = new Date(cursor.getFullYear(), cursor.getMonth(), cursor.getDate());
    if (view === "week") return [monday(d), addDays(monday(d), 6)];
    if (view === "gantt") return [addDays(monday(d), -7), addDays(monday(d), 7 * 8 - 1)];
    const s = monday(new Date(d.getFullYear(), d.getMonth(), 1));
    const weeks = Math.ceil((((new Date(d.getFullYear(), d.getMonth(), 1).getDay() + 6) % 7) + new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate()) / 7);
    return [s, addDays(s, weeks * 7 - 1)];
  });
  const days = $derived(Array.from({ length: Math.round((range[1].getTime() - range[0].getTime()) / 86400000) + 1 }, (_, i) => addDays(range[0], i)));

  let seq = 0;
  $effect(() => {
    app.version;
    const [f, t] = range;
    const n = ++seq;
    // Si se cambia de mes rápido, solo se aplica la última respuesta.
    run(api.call("calendar", { from: iso(f), to: iso(t) })).then((r) => r && n === seq && (data = r));
  });
  $effect(() => {
    app.version;
    api.call("summary", { since: null }).then((s: any) => (upcoming = s.upcoming)).catch(() => {});
    api.call("production_overview").then((r) => (overview = r)).catch(() => {});
  });

  const STATUS_GROUPS: [string, string, string[]][] = [
    ["pending", "Pendientes", ["received", "pending_confirmation", "awaiting_payment", "queued"]],
    ["progress", "En proceso", ["in_progress", "in_review"]],
    ["changes", "Cambios solicitados", ["changes_requested"]],
    ["paused", "Pausados", ["paused"]],
    ["done", "Terminadas", ["finished", "delivered"]],
  ];
  const members = $derived([...new Set((overview?.plan.members ?? []).map((m: any) => m.name).concat(data.items.map((i) => i.member).filter(Boolean)))] as string[]);

  const COLOR: Record<string, string> = {
    received: "var(--amber)", pending_confirmation: "var(--amber)", awaiting_payment: "var(--amber)", queued: "var(--muted)", in_progress: "var(--blue-2)", in_review: "var(--violet)",
    changes_requested: "var(--orange)", paused: "var(--muted)", finished: "var(--green)", delivered: "var(--teal)", cancelled: "var(--muted)",
  };
  const KIND: Record<string, string> = { block: "var(--muted)", rest: "var(--green)", university: "var(--violet)", personal: "var(--amber)", revision: "var(--teal)", delivery: "var(--orange)", other: "var(--text-2)" };
  const colorOf = (i: Row) => (i.type === "event" ? KIND[i.kind] : i.type === "reminder" ? "var(--amber)" : i.type === "projected" ? "var(--muted)" : (COLOR[i.status] ?? "var(--blue-2)"));
  const ICON: Record<string, string> = { due: "bolt", start: "play", task: "check", reminder: "bell", event: "calendar", work: "clock", projected: "clock" };
  const ORDER: Record<string, number> = { due: 0, reminder: 1, event: 2, task: 3, start: 4, projected: 5, work: 6 };

  // Filtrado local: un cambio de filtro no vuelve a consultar nada.
  const filtered = $derived(
    data.items.filter(
      (i) => (!status || STATUS_GROUPS.find((g) => g[0] === status)?.[2].includes(i.status)) && (!member || i.member === member),
    ),
  );
  const byDay = $derived.by(() => {
    const map: Record<string, Row[]> = {};
    for (const i of filtered) {
      let d = i.date;
      const end = i.type === "event" && i.all_day ? (i.end?.slice(0, 10) ?? d) : d;
      for (let guard = 0; d <= end && guard < 62; guard++) {
        (map[d] ??= []).push(i);
        d = iso(addDays(parseDate(d)!, 1));
      }
    }
    for (const l of Object.values(map)) l.sort((a, b) => (ORDER[a.type] ?? 9) - (ORDER[b.type] ?? 9) || String(a.start ?? "").localeCompare(String(b.start ?? "")));
    return map;
  });
  const cellItems = (k: string) => (byDay[k] ?? []).filter((i) => work || view === "week" || i.type !== "work");

  // En el mes la celda es estrecha: solo el título; la hora aparece en la semana y al elegir el día.
  const label = (i: Row) => (view === "week" && (i.type === "reminder" || (i.type === "event" && !i.all_day)) ? `${time(i.start)} ${i.title}` : i.title);
  const sub = (i: Row) =>
    i.type === "due" ? "Entrega acordada" : i.type === "start" ? "Inicio" : i.type === "task" ? `Tarea con fecha${i.commission ? ` de ${i.commission}` : ""}`
    : i.type === "work" ? `Trabajo planificado de ${i.commission}, ${hours(i.hours)}` : i.type === "projected" ? "Fin estimado, sin fecha confirmada"
    : i.type === "reminder" ? `Recordatorio a las ${time(i.start)}` : `${optLabel("calendar_events", "kind", i.kind)}${i.all_day ? "" : `, ${time(i.start)} a ${time(i.end)}`}${i.recurring ? ", cada semana" : ""}`;

  const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
  const title = $derived(
    view === "month" ? cap(new Intl.DateTimeFormat("es-MX", { month: "long", year: "numeric" }).format(cursor)) : `${date(iso(range[0]), true)} a ${date(iso(range[1]))}`,
  );
  const longDay = (k: string) => cap(new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(parseDate(k)!));
  const todayKey = iso(new Date());

  function shift(n: number) {
    dir = n;
    const d = new Date(cursor);
    if (view === "month") d.setMonth(d.getMonth() + n, 1);
    else d.setDate(d.getDate() + 7 * n);
    cursor = d;
  }
  function goToday() {
    dir = 0;
    cursor = new Date();
    picked = todayKey;
  }

  async function edit(i: Row) {
    if (i.type === "event") {
      const value = await run(api.get("calendar_events", i.event_id));
      if (value) form = { entity: "calendar_events", value };
    } else if (i.type === "reminder") {
      const value = await run(api.get("reminders", i.id));
      if (value) form = { entity: "reminders", value };
    } else openCommission(i.commission_id, i.type === "task" || i.type === "work" ? "tasks" : "summary");
  }
  const newEvent = (kind = "other") => (form = { entity: "calendar_events", value: { all_day: true, kind, start_at: `${picked}T00:00` } });
  const newReminder = () => (form = { entity: "reminders", value: { due_at: `${picked}T09:00` } });
  async function remove() {
    if (!form?.value.id) return;
    if (!(await ask(`¿Enviar «${form.value.title}» a la papelera?`, { title: "Eliminar", kind: "warning" }))) return;
    if ((await run(api.del(form.entity, form.value.id), "Enviado a la papelera")) !== undefined) {
      form = null;
      bump();
    }
  }

  // ---------- Arrastrar para cambiar de fecha ----------
  const movable = (i: Row) => ["due", "start", "task", "reminder", "event"].includes(i.type);
  let drag = $state<{ item: Row; from: string; x: number; y: number; over: string | null } | null>(null);
  let dragged = false;

  function down(e: PointerEvent, item: Row, from: string) {
    if (e.button !== 0 || !movable(item)) return;
    const x0 = e.clientX;
    const y0 = e.clientY;
    dragged = false;
    const move = (ev: PointerEvent) => {
      if (!drag && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 6) return;
      dragged = true;
      const over = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[data-day]")?.dataset.day ?? null;
      drag = { item, from, x: ev.clientX, y: ev.clientY, over };
    };
    const end = (ev: PointerEvent | KeyboardEvent) => {
      if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      window.removeEventListener("keydown", end);
      const d = drag;
      drag = null;
      if (ev.type === "pointerup" && d?.over && d.over !== d.from) drop(d.item, d.from, d.over);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
    window.addEventListener("keydown", end);
  }

  async function drop(i: Row, from: string, to: string) {
    const agreed = i.type === "due" || (i.type === "event" && i.kind === "delivery" && i.commission_id);
    if (agreed) {
      const ok = await ask(`«${i.title}» tiene una fecha de entrega acordada con el cliente: ${date(from)}.\n\n¿Cambiarla al ${date(to)}?`, { title: "Cambiar fecha de entrega", kind: "warning" });
      if (!ok) return;
    } else if (i.recurring && !(await ask(`«${i.title}» se repite cada semana. Se moverá toda la serie.`, { title: "Mover evento semanal" }))) return;
    const id = i.type === "due" || i.type === "start" ? i.commission_id : i.type === "event" ? i.event_id : i.id;
    if ((await run(api.call("calendar_move", { kind: i.type, id, from, to }), `Movido al ${date(to, true)}`)) !== undefined) {
      picked = to;
      bump();
    }
  }
  const click = (i: Row) => {
    if (!dragged) edit(i);
    dragged = false;
  };

  async function exportIcs() {
    const p = await saveDialog({ title: "Exportar calendario", defaultPath: "MisterCommissions.ics", filters: [{ name: "iCalendar", extensions: ["ics"] }] });
    if (p) await run(api.call("ics_export", { path: p }), "Calendario exportado");
  }
  async function accept() {
    const h = parseFloat(acc.hours);
    if (!(h > 0)) return toast("Indica las horas estimadas del nuevo trabajo", "error");
    accResult = await run(api.call("planner_accept", { hours: h, due: acc.due || null, priority: acc.priority }));
  }

  // Cronograma
  const gStart = $derived(range[0].getTime());
  const gSpan = $derived(range[1].getTime() - range[0].getTime() + 86400000);
  function pos(s: string | null) {
    const d = parseDate(s);
    return d ? Math.min(100, Math.max(0, ((d.getTime() - gStart) / gSpan) * 100)) : null;
  }
</script>

<header class="head">
  <h1>{title}</h1>
  <div class="nav">
    <button class="icon-btn" onclick={() => shift(-1)} aria-label="Anterior"><Icon name="left" /></button>
    <button class="btn sm" onclick={goToday}>Hoy</button>
    <button class="icon-btn" onclick={() => shift(1)} aria-label="Siguiente"><Icon name="right" /></button>
  </div>
  <span class="grow"></span>
  <div class="seg">{#each [["month", "Mes"], ["week", "Semana"], ["gantt", "Cronograma"]] as [k, l]}<button class:on={view === k} onclick={() => { dir = 0; view = k as any; }}>{l}</button>{/each}</div>
  <button class="btn sm" onclick={newReminder}><Icon name="bell" size={14} />Recordatorio</button>
  <button class="btn sm primary" onclick={() => newEvent()}><Icon name="plus" size={14} />Evento</button>
</header>

<div class="filters">
  <select class="select sm" bind:value={status} aria-label="Filtrar por estado"><option value="">Todos los estados</option>{#each STATUS_GROUPS as [k, l]}<option value={k}>{l}</option>{/each}</select>
  <select class="select sm" bind:value={member} aria-label="Filtrar por integrante"><option value="">Todo el equipo</option>{#each members as m}<option value={m}>{m}</option>{/each}</select>
  {#if view === "month"}<label class="check small"><input type="checkbox" class="toggle" bind:checked={work} />Mostrar trabajo planificado</label>{/if}
  <span class="grow"></span>
  <span class="legend"><span><i style="background: var(--blue-2)"></i>En proceso</span><span><i style="background: var(--orange)"></i>Cambios</span><span><i style="background: var(--teal)"></i>Revisión</span><span><i style="background: var(--amber)"></i>Recordatorio o pendiente</span></span>
</div>

<div class="layout" class:wide={view === "gantt"}>
  <div class="cal">
    {#if view !== "gantt"}
      <div class="wd">{#each ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"] as w}<span>{w}</span>{/each}</div>
      {#key `${view}${iso(range[0])}`}
        <div class="mgrid" class:week={view === "week"} in:fly={{ x: ms(dir * 26), duration: ms(220), opacity: 0 }}>
          {#each days as d (iso(d))}
            {@const k = iso(d)}
            {@const list = cellItems(k)}
            {@const max = view === "week" ? 14 : 3}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="cell" data-day={k} class:other={view === "month" && d.getMonth() !== cursor.getMonth()} class:today={k === todayKey} class:picked={picked === k} class:over={drag?.over === k}
              onclick={() => (picked = k)} ondblclick={() => { picked = k; newEvent(); }}>
              <button class="dn" onclick={() => (picked = k)} aria-label="{longDay(k)}, {list.length} actividades" aria-pressed={picked === k}>{d.getDate()}</button>
              {#each list.slice(0, max) as i}
                <button class="ev {i.type}" class:done={i.done} class:movable={movable(i)} class:lifted={drag?.item === i} style="--c: {colorOf(i)}" onpointerdown={(e) => down(e, i, k)}
                  onclick={(e) => { e.stopPropagation(); click(i); }} title="{i.title}. {sub(i)}">
                  {#if i.type === "due" || i.type === "reminder"}<Icon name={ICON[i.type]} size={11} />{/if}
                  <span class="ellipsis">{label(i)}</span>
                </button>
              {/each}
              {#if list.length > max}<span class="more">{list.length - max} más</span>{/if}
            </div>
          {/each}
        </div>
      {/key}
    {:else}
      <div class="gantt">
        <div class="gscale">{#each Array.from({ length: 9 }, (_, w) => addDays(range[0], w * 7)) as w}<span style="left: {((w.getTime() - gStart) / gSpan) * 100}%">{date(iso(w), true)}</span>{/each}
          {#if pos(todayKey) !== null}<i class="now" style="left: {pos(todayKey)}%"></i>{/if}
        </div>
        {#each data.gantt as g (g.id)}
          {@const a = pos(g.start ?? g.due)}
          {@const b = pos(g.due ?? g.start)}
          {@const pf = pos(g.projected_finish)}
          <button class="grow-row" onclick={() => openCommission(g.id)}>
            <span class="gl ellipsis small">{g.title}</span>
            <span class="gtrack">
              {#if a !== null && b !== null}<span class="bar" style="left: {a}%; width: {Math.max(1.2, b - a)}%; --c: {g.color ?? 'var(--blue)'}"><i style="width: {g.progress}%"></i></span>{/if}
              {#if pf !== null}<span class="pf" class:late={g.late} style="left: {pf}%" title="Fin proyectado {date(g.projected_finish)}"></span>{/if}
            </span>
          </button>
        {:else}<div class="empty">Sin comisiones con fechas en este rango.</div>{/each}
        <p class="tiny muted">La barra va del inicio a la entrega acordada; el rombo marca el fin proyectado (rojo si llega tarde). Nada se mueve solo.</p>
      </div>
    {/if}
  </div>

  <aside class="side">
    {#if view !== "gantt"}
      <section class="day">
        <h2>{longDay(picked)}</h2>
        {#key picked}
          <div class="fade-in">
            {#each byDay[picked] ?? [] as i}
              <button class="di" class:done={i.done} style="--c: {colorOf(i)}" onclick={() => edit(i)}>
                <span class="ic"><Icon name={ICON[i.type]} size={14} /></span>
                <span class="tx"><span class="t">{i.title}</span><span class="s">{sub(i)}{i.member ? `, ${i.member}` : ""}</span></span>
              </button>
            {:else}<p class="muted small">Nada programado. Haz doble clic en un día para crear un evento.</p>{/each}
          </div>
        {/key}
        <div class="row wrap"><button class="btn sm" onclick={() => newEvent("revision")}>Fijar revisión</button><button class="btn sm ghost" onclick={() => newEvent("block")}>Bloquear día</button></div>
      </section>
    {/if}

    <section>
      <h3>Próximas entregas</h3>
      {#each upcoming.slice(0, 5) as u (u.id)}
        <button class="up" onclick={() => openCommission(u.id)}>
          <span class="when" class:late={u.days_left < 0} class:soon={u.days_left >= 0 && u.days_left <= 3}>{relDays(daysUntil(u.due))}</span>
          <span class="ellipsis">{u.title}</span>
        </button>
      {:else}<p class="muted small">Ninguna en los próximos 14 días.</p>{/each}
    </section>

    <details class="adv">
      <summary>Capacidad del equipo</summary>
      <div class="in col">
        <label class="field"><span>Horas de un encargo nuevo</span><input class="input" inputmode="decimal" bind:value={acc.hours} placeholder="12" /></label>
        <label class="field"><span>Entrega solicitada</span><input class="input" type="date" bind:value={acc.due} /></label>
        <label class="field"><span>Prioridad</span><select class="select" bind:value={acc.priority}>{#each opts("commissions", "priority") as [k, l]}<option value={k}>{l}</option>{/each}</select></label>
        <button class="btn primary" onclick={accept}>¿Podemos aceptarlo?</button>
        {#if accResult}
          <div class="alert {accResult.feasible ? 'green' : 'red'}"><span class="small">{accResult.message}</span></div>
          {#each accResult.newly_late as j}<p class="tiny muted">Se retrasaría: {j.title}</p>{/each}
        {/if}
        {#if overview}
          {#each overview.plan.members as m}
            {@const w = m.weeks?.[0]}
            <div class="row between small"><span>{m.name}</span><span class="muted">{w ? `${hours(w[0])} de ${hours(w[1])} esta semana` : "Sin horario"}</span></div>
          {/each}
          {#each overview.plan.commissions.filter((c: any) => c.late) as c}<p class="small warn">«{c.title}» no llega a su entrega.</p>{/each}
          {#each overview.proposals ?? [] as pr}<p class="tiny muted">«{pr.title}»: {(pr.options ?? []).join("; ")}</p>{/each}
        {/if}
        <button class="btn sm" onclick={exportIcs}><Icon name="download" size={14} />Exportar calendario (ICS)</button>
      </div>
    </details>
  </aside>
</div>

{#if drag}<div class="drag-chip" style="left: {drag.x + 12}px; top: {drag.y + 8}px; --c: {colorOf(drag.item)}">{drag.item.title}{drag.over ? `, ${date(drag.over, true)}` : ""}</div>{/if}

<Modal open={form !== null} title={form?.entity === "reminders" ? (form.value.id ? "Editar recordatorio" : "Nuevo recordatorio") : form?.value.id ? "Editar evento" : "Nuevo evento"} onclose={() => (form = null)}>
  {#if form}
    <EntityForm name={form.entity} value={form.value.id ? form.value : {}} defaults={form.value.id ? {} : form.value} hide={["done"].filter(() => !form?.value.id)}
      oncancel={() => (form = null)} onsaved={() => { form = null; toast("Guardado", "ok"); }} />
    {#if form.value.id}<button class="btn danger sm" style="margin-top: 8px" onclick={remove}><Icon name="trash" size={14} />Eliminar</button>{/if}
  {/if}
</Modal>

<style>
  .head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 14px; }
  .head h1 { min-width: 260px; font-variant-numeric: tabular-nums; }
  .nav { display: flex; align-items: center; gap: 4px; }
  .filters { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 12px; }
  .filters .select { width: 200px; }
  .legend { display: flex; gap: 14px; flex-wrap: wrap; font-size: 12.5px; color: var(--muted); }
  .legend span { display: inline-flex; align-items: center; gap: 6px; }
  .legend i { width: 8px; height: 8px; border-radius: 50%; }
  .layout { display: grid; grid-template-columns: minmax(0, 1fr) 300px; gap: 16px; flex: 1; align-items: start; }
  .cal { min-width: 0; align-self: stretch; display: flex; flex-direction: column; background: var(--surface); border: 1px solid var(--line); border-radius: 18px; overflow: hidden; }
  .wd { display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); font-size: 12.5px; color: var(--muted); padding: 10px 0 8px; }
  .wd span { padding-left: 10px; }
  .mgrid { flex: 1; display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); grid-auto-rows: minmax(108px, 1fr); gap: 1px; background: var(--line); border-top: 1px solid var(--line); }
  .mgrid.week { grid-auto-rows: minmax(440px, 1fr); }
  .cell { display: flex; flex-direction: column; gap: 3px; min-width: 0; overflow: hidden; padding: 6px; background: var(--surface); cursor: pointer; transition: background-color 0.15s var(--ease); }
  .week .cell { overflow: auto; }
  .cell:hover { background: var(--surface-2); }
  .cell.other { background: var(--bg); }
  .cell.other .dn { color: var(--muted); }
  .cell.picked { background: var(--surface-2); box-shadow: inset 0 0 0 2px var(--blue); }
  .cell.over { background: var(--blue-soft); box-shadow: inset 0 0 0 2px var(--blue-2); }
  .dn { align-self: flex-start; flex: none; display: grid; place-items: center; min-width: 26px; height: 26px; padding: 0; border: 0; border-radius: 13px; background: transparent; cursor: pointer; font-family: var(--display); font-size: 15px; font-variant-numeric: tabular-nums; }
  .today .dn { background: var(--blue); color: #fff; }
  .ev { display: flex; align-items: center; gap: 5px; width: 100%; min-width: 0; height: 23px; flex: none; padding: 0 7px; border: 0; border-radius: 6px; cursor: pointer; font-size: 12.5px; text-align: left; color: var(--text);
    background: color-mix(in srgb, var(--c) 17%, transparent); touch-action: none; transition: background-color 0.15s var(--ease), opacity 0.15s; }
  .ev :global(svg) { flex: none; color: var(--c); }
  .ev::before { content: ""; width: 3px; height: 11px; border-radius: 2px; background: var(--c); flex: none; }
  .ev.due, .ev.reminder { padding-left: 6px; }
  .ev.due::before, .ev.reminder::before { display: none; }
  .ev.due { font-weight: 600; background: color-mix(in srgb, var(--c) 27%, transparent); }
  .ev.movable { cursor: grab; }
  .ev:hover { background: color-mix(in srgb, var(--c) 34%, transparent); }
  .ev.work, .ev.projected { background: transparent; color: var(--muted); }
  .ev.done, .di.done .t { text-decoration: line-through; opacity: 0.6; }
  .ev.lifted { opacity: 0.35; }
  .more { padding-left: 7px; font-size: 12px; color: var(--muted); }
  .drag-chip { position: fixed; z-index: var(--z-toast); pointer-events: none; max-width: 280px; padding: 7px 12px; border-radius: 9px; font-size: 13px; background: var(--elevated); border: 1px solid var(--c); box-shadow: var(--shadow); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  .side { display: flex; flex-direction: column; gap: 14px; min-width: 0; }
  .day > div:first-of-type { max-height: 340px; overflow: auto; }
  .side section { background: var(--surface); border: 1px solid var(--line); border-radius: 18px; padding: 16px; display: flex; flex-direction: column; gap: 8px; }
  .side :global(details.adv) { margin: 0; }
  .day h2 { font-size: 17px; }
  .di { display: flex; gap: 10px; width: 100%; padding: 8px 6px; border: 0; border-radius: 10px; background: transparent; color: inherit; text-align: left; cursor: pointer; }
  .di:hover { background: var(--hover); }
  .di .ic { width: 28px; height: 28px; flex: none; display: grid; place-items: center; border-radius: 9px; color: var(--c); background: color-mix(in srgb, var(--c) 17%, transparent); }
  .tx { display: flex; flex-direction: column; min-width: 0; }
  .t, .s { overflow-wrap: anywhere; }
  .s { font-size: 12.5px; color: var(--muted); }
  .up { display: grid; grid-template-columns: 92px minmax(0, 1fr); gap: 8px; width: 100%; padding: 5px 0; border: 0; background: none; color: inherit; text-align: left; cursor: pointer; }
  .when { font-size: 13px; color: var(--text-2); white-space: nowrap; }
  .when.soon { color: var(--amber); }
  .when.late, .warn { color: var(--red); }

  .gantt { padding: 16px; display: flex; flex-direction: column; gap: 4px; }
  .gscale { position: relative; height: 24px; margin-left: 194px; border-bottom: 1px solid var(--line); }
  .gscale span { position: absolute; font-size: 12px; color: var(--muted); white-space: nowrap; }
  .now { position: absolute; top: 0; height: 100vh; width: 1px; background: var(--orange); opacity: 0.5; pointer-events: none; }
  .grow-row { display: grid; grid-template-columns: 180px minmax(0, 1fr); gap: 10px; align-items: center; height: 34px; border: 0; background: transparent; color: inherit; cursor: pointer; border-radius: 8px; padding: 0 4px; text-align: left; }
  .grow-row:hover { background: var(--hover); }
  .gtrack { position: relative; height: 14px; }
  .bar { position: absolute; top: 0; height: 14px; border-radius: 5px; background: color-mix(in srgb, var(--c) 30%, transparent); overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--c); }
  .pf { position: absolute; top: 2px; width: 10px; height: 10px; transform: translateX(-5px) rotate(45deg); background: var(--green); }
  .pf.late { background: var(--red); }

  .layout.wide { grid-template-columns: minmax(0, 1fr) 260px; }
  @media (max-width: 1180px) { .layout, .layout.wide { grid-template-columns: minmax(0, 1fr); } .legend { display: none; } }
</style>
