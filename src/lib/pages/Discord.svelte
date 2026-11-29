<script lang="ts">
  import { api, type Row } from "../api";
  import { app, run, openCommission, go } from "../state.svelte";
  import { openRun, md } from "../agent.svelte";
  import { dateTime, date } from "../fmt";
  import Icon from "../components/Icon.svelte";

  let data: any = $state(null);
  let q = $state("");
  let prod = $state("active");
  let proc = $state("all");
  let member = $state("all");
  let prio = $state("all");
  let open = $state<number | null>(null);
  let extracted: Record<number, any> = $state({});

  $effect(() => {
    app.version;
    const load = () => api.call("discord_tickets").then((d) => (data = d)).catch(() => {});
    load();
    const t = setInterval(load, 15000);
    return () => clearInterval(t);
  });

  const STATUS: Record<string, string> = Object.fromEntries(
    (app.schema?.entities.find((e: any) => e.name === "commissions")?.cols.find((c: any) => c.name === "status")?.options ?? []).map((o: any) => [o[0], o[1]]),
  );
  const PROC_TONE: Record<string, string> = {
    processed: "green", partial: "amber", quota: "amber", recoverable: "amber", intervention: "red", paused: "", waiting_client: "", ignored: "", pending: "blue",
  };
  const busy = (s: string) => ["fetching", "analyzing", "extracting", "planning", "tasks", "scheduling", "verifying"].includes(s);
  const PROD: [string, string, (t: Row) => boolean][] = [
    ["active", "Activos", (t) => t.status === "open" && !t.finished],
    ["unanswered", "Sin responder", (t) => t.unanswered],
    ["finished", "Finalizados", (t) => t.finished],
    ["attention", "Requieren atención", (t) => ["intervention", "partial", "recoverable"].includes(t.state) || t.problems?.length > 0],
    ["all", "Todos", (t) => t.status !== "ignored"],
    ["ignored", "Descartados", (t) => t.status === "ignored"],
  ];
  const tickets = $derived((data?.tickets ?? []) as Row[]);
  const members = $derived([...new Set(tickets.map((t) => t.member).filter(Boolean))] as string[]);
  const list = $derived.by(() => {
    const f = PROD.find((x) => x[0] === prod)![2];
    const n = q.trim().toLowerCase();
    return tickets.filter(
      (t) =>
        f(t) &&
        (proc === "all" || (proc === "busy" ? busy(t.state) : t.state === proc)) &&
        (member === "all" || t.member === member) &&
        (prio === "all" || t.priority === prio) &&
        (!n || [t.name, t.client, t.opener, t.commission_code, t.commission_title, t.summary].some((x) => x?.toLowerCase().includes(n))),
    );
  });
  const count = (k: string) => tickets.filter(PROD.find((x) => x[0] === k)![2]).length;
  const initials = (s: string | null) => (s ?? "?").split(/\s+/).map((w) => w[0]).join("").slice(0, 2).toUpperCase();

  async function act(t: Row, action: string, ok: string) {
    const r: any = await run(api.call("discord_ticket_action", { ticketId: t.id, action }), ok);
    if (r && action === "analysis") extracted[t.id] = r;
  }
  async function toggle(t: Row) {
    open = open === t.id ? null : t.id;
    if (open === t.id && t.has_analysis && !extracted[t.id]) extracted[t.id] = await api.call("discord_ticket_action", { ticketId: t.id, action: "analysis" }).catch(() => null);
  }
  const fact = (f: any) => (f?.value == null ? "—" : typeof f.value === "object" ? `${f.value.amount} ${f.value.currency}` : String(f.value));
  const CERT: Record<string, [string, string]> = { confirmed: ["confirmado", "green"], inferred: ["inferido", "blue"], suggested: ["sugerido", "amber"], unknown: ["desconocido", ""] };
</script>

<div class="page-head">
  <div><h1>Discord</h1><p>Tickets de MisterCrew procesados por fases: el agente extrae, Rust valida y ejecuta, y aquí ves el resultado real.</p></div>
  <div class="row">
    <input class="input sm" style="width: 220px" placeholder="Buscar ticket, cliente o comisión" bind:value={q} />
    <button class="btn sm" onclick={() => run(api.call("discord_sync", { ticketId: null }), "Sincronización solicitada")}><Icon name="refresh" size={13} />Sincronizar</button>
    <button class="btn sm ghost" onclick={() => go("settings", { tab: "integrations" })}><Icon name="settings" size={13} />Configurar</button>
  </div>
</div>

<div class="filters">
  <div class="seg wrap">{#each PROD as [k, l]}<button class:on={prod === k} onclick={() => (prod = k)}>{l} <span class="tiny muted">{count(k)}</span></button>{/each}</div>
  <select class="select sm" bind:value={proc}>
    <option value="all">Todo el procesamiento</option><option value="busy">Procesando ahora</option>
    {#each [["processed", "Procesados"], ["pending", "Pendientes"], ["quota", "En espera de cuota"], ["partial", "Parciales"], ["intervention", "Requieren intervención"], ["recoverable", "Error recuperable"], ["waiting_client", "Esperando al cliente"]] as [k, l]}<option value={k}>{l}</option>{/each}
  </select>
  <select class="select sm" bind:value={member}><option value="all">Todos los responsables</option>{#each members as m}<option value={m}>{m}</option>{/each}</select>
  <select class="select sm" bind:value={prio}><option value="all">Cualquier prioridad</option><option value="urgent">Urgente</option><option value="high">Alta</option><option value="normal">Normal</option><option value="low">Baja</option></select>
</div>

<div class="list">
  {#each list as t (t.id)}
    <article class="card tk" class:open={open === t.id}>
      <div class="top">
        {#if t.avatar}<img class="av" src={t.avatar} alt="" loading="lazy" />{:else}<span class="av ini">{initials(t.client ?? t.opener)}</span>{/if}
        <div class="who">
          <div class="row small" style="gap: 6px; flex-wrap: wrap">
            <b>{t.client ?? t.opener ?? "Cliente sin identificar"}</b>
            <span class="muted">#{t.name}</span>
            {#if t.unanswered}<span class="chip {t.unanswered_long ? 'red' : 'amber'}">Sin responder</span>{/if}
          </div>
          <div class="title">{t.commission_title ?? "Sin comisión asociada"}{#if t.category}<span class="muted small"> · {t.category}</span>{/if}</div>
        </div>
        <div class="chips">
          {#if t.commission_status}<span class="chip {t.finished ? 'green' : t.commission_status === 'in_progress' ? 'orange' : ''}" title="Estado de producción">{STATUS[t.commission_status] ?? t.commission_status}</span>{/if}
          <span class="chip {busy(t.state) ? 'blue' : PROC_TONE[t.state] ?? ''}" title={t.proc_error ?? "Estado del procesamiento"}>{#if busy(t.state)}<span class="spin"></span>{/if}{t.state_label}</span>
        </div>
      </div>

      <div class="facts small">
        <span><span class="muted">Precio</span> {t.price ? `${t.price} ${t.currency}` : "por confirmar"}</span>
        <span><span class="muted">Entrega</span> {t.commission_due ? date(t.commission_due) : "sin fecha confirmada"}</span>
        <span><span class="muted">Responsable</span> {t.member ?? "—"}</span>
        <span><span class="muted">Tareas pendientes</span> {t.open_tasks}</span>
        {#if t.materials && t.materials !== "unknown"}<span><span class="muted">Materiales</span> {({ missing: "faltan", partial: "parciales", ready: "completos" } as any)[t.materials] ?? t.materials}</span>{/if}
        <span class="muted">{t.messages} mensajes · {dateTime(t.last_client_at ?? t.updated_at)}</span>
      </div>

      {#if t.summary}<div class="md sum">{@html md(t.summary)}</div>{/if}
      {#if t.missing?.length}<div class="small"><b>Por confirmar:</b> {t.missing.join(" · ")}</div>{/if}
      {#if t.problems?.length}<div class="small warn"><b>Atención:</b> {t.problems.join(" · ")}</div>{/if}
      {#if t.state === "quota" && t.retry_at}<div class="tiny muted">Se reintenta automáticamente a las {dateTime(t.retry_at)}.</div>{/if}

      <div class="row actions">
        <button class="btn sm" onclick={() => run(api.call("open_url", { url: t.url }))}><Icon name="external" size={13} />Discord</button>
        {#if t.commission_id}<button class="btn sm ghost" onclick={() => openCommission(t.commission_id)}><Icon name="briefcase" size={13} />{t.commission_code}</button>{/if}
        {#if t.run_id}<button class="btn sm ghost" onclick={() => openRun(t.run_id)}><Icon name="list" size={13} />Acciones realizadas</button>{/if}
        <span class="grow"></span>
        {#if ["quota", "recoverable", "paused", "partial", "intervention"].includes(t.state)}<button class="btn sm" onclick={() => act(t, "resume", "Reanudando")}><Icon name="play" size={13} />Reanudar</button>{/if}
        {#if t.has_analysis}<button class="btn sm ghost" title="Aplica de nuevo lo extraído sin usar la IA; completa solo lo que falte" onclick={() => act(t, "reconcile", "Comisión reconciliada")}><Icon name="check" size={13} />Reconciliar</button>{/if}
        <button class="btn sm ghost" title="Vuelve a analizar toda la conversación (usa cuota de IA)" onclick={() => act(t, "reprocess", "Ticket en cola para reprocesar")}><Icon name="refresh" size={13} />Reprocesar</button>
        <button class="icon-btn" title={open === t.id ? "Ocultar detalles" : "Ver detalles"} onclick={() => toggle(t)}><Icon name={open === t.id ? "x" : "down"} size={14} /></button>
      </div>

      {#if open === t.id}
        <div class="detail">
          {#if extracted[t.id]}
            {@const a = extracted[t.id]}
            <div class="grid2">
              {#each [["Título", a.title], ["Precio acordado", a.agreed_price], ["Presupuesto mencionado", a.budget_mentioned], ["Anticipo", a.deposit], ["Entrega", a.due_date], ["Duración (s)", a.video_seconds], ["Estado según la conversación", a.production_status]] as [l, f]}
                <div class="kv"><span class="muted">{l}</span><span>{fact(f)} {#if f?.certainty && f.certainty !== "unknown"}<span class="chip {CERT[f.certainty]?.[1]}">{CERT[f.certainty]?.[0]}</span>{/if}{#if f?.evidence?.length}<span class="tiny muted"> {f.evidence.join(", ")}</span>{/if}</span></div>
              {/each}
            </div>
            {#if a.requirements?.length}<div class="small"><b>Requisitos</b>{#each a.requirements as r}<div>• {r.text} <span class="chip {CERT[r.certainty]?.[1]}">{CERT[r.certainty]?.[0]}</span></div>{/each}</div>{/if}
            {#if a.payments?.length}<div class="small"><b>Pagos mencionados</b>{#each a.payments as p}<div>• {p.amount} {p.currency} · {({ claimed_by_client: "declarado por el cliente (sin verificar)", confirmed_by_team: "confirmado en el chat por el equipo (sin verificar en la app)", requested_by_team: "solicitado" } as any)[p.status]} <span class="tiny muted">{p.evidence.join(", ")}</span></div>{/each}</div>{/if}
            {#if a.agreements?.length}<div class="small"><b>Acuerdos</b>{#each a.agreements as g}<div class:old={!g.current}>• {g.text} <span class="tiny muted">{g.evidence.join(", ")}</span></div>{/each}</div>{/if}
            {#if a.references?.length}<div class="small"><b>Referencias</b>{#each a.references as r}<div>• {#if r.url}<button class="lnk" onclick={() => run(api.call("open_url", { url: r.url }))}>{r.url}</button>{/if} {r.note}</div>{/each}</div>{/if}
            {#if a.conflicts?.length}<div class="small warn"><b>Conflictos</b>{#each a.conflicts as c}<div>• {c}</div>{/each}</div>{/if}
            <p class="tiny muted" style="margin: 0">Los ids m:… son los mensajes de Discord que sustentan cada dato.</p>
          {:else}
            <p class="small muted">Aún no hay información extraída para este ticket.</p>
          {/if}
          {#if t.changes?.length}
            <details><summary class="small">Historial de cambios ({t.changes.length})</summary>{#each t.changes as c}<div class="tiny"><span class="muted">{dateTime(c.at)}</span> {c.text}</div>{/each}</details>
          {/if}
        </div>
      {/if}
    </article>
  {:else}
    <div class="empty"><Icon name="inbox" size={28} /><span>{data?.guild ? "No hay tickets en esta vista." : "Configura el bot de Discord en Configuración › Discord y servidor."}</span></div>
  {/each}
</div>

<style>
  .filters { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-bottom: 12px; }
  .filters .select { width: auto; }
  .list { display: grid; grid-template-columns: repeat(auto-fill, minmax(440px, 1fr)); gap: 10px; }
  .tk { display: flex; flex-direction: column; gap: 8px; transition: border-color 0.15s; }
  .tk.open { grid-column: 1 / -1; }
  .top { display: flex; gap: 10px; align-items: flex-start; }
  .av { width: 34px; height: 34px; border-radius: 50%; flex: none; object-fit: cover; }
  .ini { display: grid; place-items: center; background: var(--blue-soft); color: var(--blue-2); font-weight: 700; font-size: 12px; }
  .who { flex: 1; min-width: 0; }
  .title { font-weight: 600; font-size: 14px; line-height: 1.3; }
  .chips { display: flex; gap: 4px; flex-wrap: wrap; justify-content: flex-end; }
  .facts { display: flex; flex-wrap: wrap; gap: 4px 14px; }
  .sum { padding: 8px 10px; border-radius: 8px; background: var(--surface-2); font-size: 12.5px; }
  .warn { color: var(--amber); }
  .actions { gap: 4px; flex-wrap: wrap; }
  .detail { display: flex; flex-direction: column; gap: 8px; padding-top: 8px; border-top: 1px solid var(--line); }
  .grid2 { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 4px 16px; }
  .kv { display: flex; justify-content: space-between; gap: 8px; font-size: 12.5px; }
  .old { opacity: 0.55; text-decoration: line-through; }
  .spin { display: inline-block; width: 8px; height: 8px; margin-right: 4px; border-radius: 50%; border: 2px solid currentColor; border-right-color: transparent; animation: s 0.8s linear infinite; }
  @keyframes s { to { transform: rotate(360deg); } }
  details summary { cursor: pointer; }
</style>
