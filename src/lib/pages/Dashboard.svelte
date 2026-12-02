<script lang="ts" module>
  // Los filtros se conservan al cambiar de sección durante la sesión.
  const keep = { group: "all", member: "", type: "", due: "" };
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import { flip } from "svelte/animate";
  import { slide } from "svelte/transition";
  import { api } from "../api";
  import { app, openCommission, run, bump, toast, go } from "../state.svelte";
  import { agent, ask } from "../agent.svelte";
  import { ms } from "../prefs.svelte";
  import { dateTime, date } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import AgentBar from "../components/AgentBar.svelte";
  import CommissionCard from "../components/CommissionCard.svelte";

  let s: any = $state(null);
  let since: string | null = null;
  let all = $state(false);
  let done = $state<Set<string>>(new Set());
  let group = $state(keep.group);
  let member = $state(keep.member);
  let type = $state(keep.type);
  let due = $state(keep.due);
  let entering = $state(true);

  // «Qué ha cambiado»: se compara con la última vez que se abrió el Resumen en este equipo.
  onMount(() => {
    try { since = localStorage.getItem("mc.lastSeen"); } catch {}
    const t = setTimeout(() => { try { localStorage.setItem("mc.lastSeen", new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 19)); } catch {} }, 4000);
    return () => clearTimeout(t);
  });
  $effect(() => {
    app.version;
    api.call("summary", { since }).then((r) => {
      s = r;
      done = new Set();
      // La entrada escalonada solo ocurre al llegar a la sección, no al filtrar ni al actualizar.
      setTimeout(() => (entering = false), 500);
    }).catch((e) => toast(String(e), "error"));
  });
  $effect(() => {
    Object.assign(keep, { group, member, type, due });
  });

  const GROUPS: [string, string][] = [["all", "Todos"], ["pending", "Pendientes"], ["progress", "En proceso"], ["changes", "Cambios solicitados"], ["waiting", "Esperando respuesta"], ["late", "Atrasados"], ["paused", "Pausados"], ["done", "Terminados"]];
  const MAIN = ["all", "progress", "pending", "late"];
  const LABEL = Object.fromEntries(GROUPS);
  let more = $state(false);
  const sub = $derived(!!(member || type || due));
  const list = $derived((s?.commissions ?? []) as any[]);
  const members = $derived([...new Set(list.map((c) => c.member?.name).filter(Boolean))].sort() as string[]);
  const types = $derived([...new Set(list.map((c) => c.type).filter(Boolean))].sort() as string[]);
  const byDue = (c: any) =>
    !due || (due === "none" ? !c.due : c.days_left != null && (due === "past" ? c.days_left < 0 : c.days_left >= 0 && c.days_left <= Number(due)));
  // Filtrado local e instantáneo: no hay consultas ni llamadas a la IA.
  const base = $derived(list.filter((c) => (!member || c.member?.name === member) && (!type || c.type === type) && byDue(c)));
  const counts = $derived(Object.fromEntries(GROUPS.map(([k]) => [k, k === "all" ? base.length : base.filter((c) => c.groups.includes(k)).length])));
  const shown = $derived(base.filter((c) => group === "all" || c.groups.includes(group)).sort((a, b) => Number(b.open) - Number(a.open) || (a.due ?? "9999").localeCompare(b.due ?? "9999") || a.id - b.id));
  const filtered = $derived(!!(member || type || due || group !== "all"));
  function clear() {
    group = "all";
    member = type = due = "";
  }

  const key = (cid: any, it: any) => `${cid}:${it.kind}:${it.id ?? it.text}`;
  async function act(cid: number | null, it: any) {
    const r = await (async () => {
      switch (it.kind) {
        case "task": return run(api.save("tasks", { id: it.id, done: true }), "Tarea terminada");
        case "payment": return run(api.save("payments", { id: it.id, confirmed: true }), "Pago marcado como recibido");
        case "approval": return run(api.call("agent_approve", { ids: [it.id] }), "Cambio aplicado");
        case "ticket": return run(api.call("discord_ticket_action", { ticketId: it.id, action: "resume" }), "Reanudando el análisis");
        case "reply": return run(api.call("open_url", { url: it.url }));
        default: return cid ? openCommission(cid) : undefined;
      }
    })();
    if (r !== undefined && ["task", "payment", "approval"].includes(it.kind)) {
      done = new Set([...done, key(cid, it)]);
      setTimeout(bump, 280);
    }
  }
  async function reject(cid: number | null, it: any) {
    if ((await run(api.call("agent_reject", { ids: [it.id] }), "Propuesta descartada")) !== undefined) {
      done = new Set([...done, key(cid, it)]);
      setTimeout(bump, 280);
    }
  }
  const ACTION: Record<string, string> = { task: "Terminar", payment: "Lo recibí", approval: "Aprobar", reply: "Abrir Discord", ticket: "Reanudar", ask: "Ver", change: "Revisar", late: "Abrir" };
  const ICON: Record<string, string> = { task: "play", payment: "wallet", approval: "sparkles", reply: "send", ticket: "refresh", ask: "alert", change: "edit", late: "clock" };

  const focus = $derived(((s?.focus ?? []) as any[]).filter((f) => !done.has(key(f.commission_id, f.item))));
  const rest = $derived(((s?.todo ?? []) as any[]).map((g) => ({ ...g, items: g.items.filter((it: any) => !done.has(key(g.commission_id, it))) })).filter((g) => g.items.length));
  const todayLabel = new Intl.DateTimeFormat("es-MX", { weekday: "long", day: "numeric", month: "long" }).format(new Date());
  const nd = $derived(s?.next_due);
  const ndWhen = $derived(!nd ? "" : nd.days_left === 0 ? "Hoy" : nd.days_left === 1 ? "Mañana" : `${nd.days_left} días`);
  const EXAMPLES = ["¿Qué debemos entregar primero?", "Agenda una nueva comisión", "Resume los cambios del cliente"];
</script>

{#snippet row(cid: number | null, title: string | null, it: any)}
  <div class="item" out:slide={{ duration: ms(220) }}>
    <span class="ic {it.kind}"><Icon name={ICON[it.kind] ?? "dot"} size={15} /></span>
    <button class="tx" onclick={() => cid && openCommission(cid)} disabled={!cid}>
      <span class="t" title={it.text}>{it.text}</span>
      <span class="sub">{[title, it.kind === "task" ? it.member : null, it.kind === "reply" && it.since ? `escribió el ${dateTime(it.since)}` : null, it.kind === "task" && it.when !== "hoy" ? `programada ${it.when}` : null, it.kind === "task" && it.bucket === "blocked" ? "bloqueada" : null].filter(Boolean).join(", ")}</span>
    </button>
    {#if it.kind === "approval"}<button class="btn sm ghost" onclick={() => reject(cid, it)}>Descartar</button>{/if}
    <button class="btn sm" class:primary={it.kind === "approval"} onclick={() => act(cid, it)}>{ACTION[it.kind] ?? "Abrir"}</button>
  </div>
{/snippet}

<header class="head">
  <h1>{todayLabel.charAt(0).toUpperCase() + todayLabel.slice(1)}</h1>
  {#if s}<p class="muted">{app.settings.owner_name ? `${app.settings.owner_name}. ` : ""}{focus.length ? `${focus.length === 1 ? "Un proyecto pide" : `${focus.length} proyectos piden`} atención hoy.` : "No hay nada que deba hacerse hoy."}</p>{/if}
</header>

{#if s}
  <div class="brief">
    <section class="today" aria-label="Qué hacer hoy">
      <h2>Qué hacer hoy</h2>
      {#if !all}
        {#each focus.slice(0, 3) as f (key(f.commission_id, f.item))}
          {@render row(f.commission_id, f.commission_id ? f.title : null, f.item)}
        {:else}
          <p class="calm"><Icon name="check" size={18} />Todo al día. Lo programado para más adelante está en el Calendario.</p>
        {/each}
      {:else}
        <div class="full">
          {#each rest as g (g.commission_id ?? g.title)}
            {#each g.items as it (key(g.commission_id, it))}{@render row(g.commission_id, g.title, it)}{/each}
          {/each}
        </div>
      {/if}
      <footer>
        <span class="muted small">
          {s.tasks.now} {s.tasks.now === 1 ? "tarea para ahora" : "tareas para ahora"}, {s.tasks.later} más adelante, {s.tasks.blocked} {s.tasks.blocked === 1 ? "bloqueada" : "bloqueadas"} y {s.tasks.done} {s.tasks.done === 1 ? "terminada" : "terminadas"}.
        </span>
        {#if rest.length > focus.slice(0, 3).length || all}<button class="lnk" onclick={() => (all = !all)}>{all ? "Ver solo lo de hoy" : "Ver todo lo pendiente"}</button>{/if}
      </footer>
    </section>

    <div class="figures">
      <button class="next-due" disabled={!nd} onclick={() => nd && openCommission(nd.id)}>
        <span class="label">Próxima entrega</span>
        {#if nd}
          <span class="big">{ndWhen}</span>
          <span class="ellipsis name">{nd.title}</span>
          <span class="muted small">{date(nd.due)}</span>
        {:else}
          <span class="big dim">Sin fecha</span>
          <span class="muted small">Ninguna entrega confirmada por delante.</span>
        {/if}
      </button>
      <button class="fig" onclick={() => { clear(); }}><span class="big">{s.active}</span><span class="label">{s.active === 1 ? "comisión activa" : "comisiones activas"}</span></button>
      <button class="fig" class:alarm={s.urgent > 0} disabled={!s.urgent} onclick={() => (all = true)}><span class="big">{s.urgent}</span><span class="label">{s.urgent === 1 ? "asunto urgente" : "asuntos urgentes"}</span></button>
    </div>
  </div>

  <div class="agent">
    <AgentBar placeholder="Dile a Gemini qué ha pasado o qué necesitas" />
    <div class="examples">
      {#each EXAMPLES as e}<button class="ex press" disabled={agent.running} onclick={() => ask(e)}>{e}</button>{/each}
    </div>
  </div>

  <div class="filters">
    <div class="chips" role="tablist" aria-label="Estado de las comisiones">
      {#each MAIN as k}
        <button role="tab" aria-selected={group === k} class:on={group === k} onclick={() => (group = k)}>{LABEL[k]}<b>{counts[k]}</b></button>
      {/each}
      <select class="select sm state" class:used={!MAIN.includes(group)} aria-label="Otros estados" value={MAIN.includes(group) ? "" : group} onchange={(e) => { const v = e.currentTarget.value; if (v) group = v; }}>
        <option value="">Más…</option>
        {#each GROUPS.filter(([k]) => !MAIN.includes(k)) as [k, l]}<option value={k}>{l} ({counts[k]})</option>{/each}
      </select>
    </div>
    <div class="selects">
      <button class="more" class:used={sub} onclick={() => (more = !more)} aria-expanded={more || sub}>Filtros{#if sub} · {[member, type, due].filter(Boolean).length}{/if}</button>
      {#if more || sub}
        <select class="select sm" class:used={member} bind:value={member} aria-label="Integrante responsable"><option value="">Integrante</option>{#each members as m}<option value={m}>{m}</option>{/each}</select>
        <select class="select sm" class:used={type} bind:value={type} aria-label="Tipo de comisión"><option value="">Tipo</option>{#each types as t}<option value={t}>{t}</option>{/each}</select>
        <select class="select sm" class:used={due} bind:value={due} aria-label="Fecha de entrega"><option value="">Fecha</option><option value="past">Fecha pasada</option><option value="7">En 7 días</option><option value="30">En 30 días</option><option value="none">Sin fecha</option></select>
      {/if}
      {#if filtered}<button class="more" onclick={clear}>Quitar</button>{/if}
    </div>
  </div>

  <div class="grid-c">
    {#each shown as c, i (c.id)}
      <div class="slot" class:enter={entering} style="animation-delay: {Math.min(i, 7) * (34 - Math.min(i, 7) * 2)}ms" animate:flip={{ duration: ms(260) }}>
        <CommissionCard {c} />
      </div>
    {/each}
  </div>
  {#if !shown.length}
    <div class="empty">
      <Icon name="film" size={30} />
      {#if filtered}<span>Ninguna comisión coincide con estos filtros.</span><button class="btn" onclick={clear}>Quitar filtros</button>
      {:else}<span>Aún no hay comisiones. Llegarán solas desde los tickets de Discord, o crea la primera con Ctrl+N.</span><button class="btn" onclick={() => go("settings", { tab: "integrations" })}>Conectar Discord</button>{/if}
    </div>
  {/if}

  {#if s.changes.length}
    <details class="changes">
      <summary>Desde tu última visita: {s.changes.length} {s.changes.length === 1 ? "cambio" : "cambios"}</summary>
      {#each s.changes as c}<p class="small"><span class="muted">{dateTime(c.at)}</span> {c.text}</p>{/each}
    </details>
  {/if}
{:else}
  <div class="grid-c">{#each [1, 2, 3, 4] as i (i)}<div class="skel"></div>{/each}</div>
{/if}

<style>
  .head { margin-bottom: 12px; }
  .head :global(h1) { font-size: 24px; }
  .head p { margin: 4px 0 0; }
  .brief { display: grid; grid-template-columns: minmax(0, 1fr) 280px; gap: 12px; align-items: stretch; }
  .today { display: flex; flex-direction: column; min-width: 0; padding: 14px 18px 10px; border-radius: 12px; background: var(--surface); border: 1px solid var(--line); }
  .today h2 { margin-bottom: 6px; }
  .full { max-height: 360px; overflow: auto; }
  .item { display: flex; align-items: center; gap: 12px; padding: 9px 0; border-bottom: 1px solid var(--line); min-width: 0; }
  .ic { width: 32px; height: 32px; flex: none; display: grid; place-items: center; border-radius: 10px; background: var(--surface-3); color: var(--text-2); }
  .ic.approval, .ic.task { color: var(--blue-2); background: var(--blue-soft); }
  .ic.payment, .ic.reply { color: var(--amber); background: var(--amber-soft); }
  .ic.late { color: var(--red); background: var(--red-soft); }
  .ic.ticket, .ic.change { color: var(--orange); background: var(--orange-soft); }
  .tx { display: flex; flex-direction: column; min-width: 0; flex: 1; padding: 0; border: 0; background: none; text-align: left; cursor: pointer; color: inherit; }
  .tx:disabled { cursor: default; }
  .t, .sub { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 12.5px; color: var(--muted); }
  .calm { display: flex; align-items: center; gap: 10px; color: var(--text-2); margin: 10px 0; }
  .calm :global(svg) { color: var(--green); flex: none; }
  .today footer { display: flex; justify-content: space-between; gap: 12px; flex-wrap: wrap; margin-top: auto; padding-top: 10px; }
  .lnk { border: 0; background: none; color: var(--blue-2); font-size: 13px; cursor: pointer; padding: 0; }

  .figures { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); grid-template-rows: 1fr auto; gap: 12px; min-width: 0; }
  .next-due, .fig { display: flex; flex-direction: column; align-items: flex-start; min-width: 0; text-align: left; color: inherit; border: 1px solid var(--line); border-radius: 12px; background: var(--surface); cursor: pointer; transition: border-color 0.15s var(--ease), transform 0.12s var(--ease); }
  .next-due:disabled, .fig:disabled { cursor: default; }
  .next-due:not(:disabled):hover, .fig:not(:disabled):hover { border-color: var(--line-strong); }
  .next-due:not(:disabled):active, .fig:not(:disabled):active { transform: scale(0.98); }
  .next-due { grid-column: 1 / -1; justify-content: center; padding: 12px 16px; }
  .next-due .name { max-width: 100%; font-weight: 600; }
  .big { font-family: var(--display); font-size: 30px; font-weight: 600; line-height: 1.1; font-variant-numeric: tabular-nums; }
  .big.dim { color: var(--muted); font-size: 22px; }
  .label { font-size: 13px; color: var(--muted); }
  .fig { padding: 10px 14px; }
  .fig .big { font-size: 24px; }
  .fig.alarm .big { color: var(--orange); }

  .agent { margin: 12px 0 4px; display: flex; flex-direction: column; }
  .examples { display: flex; gap: 6px; flex-wrap: wrap; max-height: 0; overflow: hidden; opacity: 0; transition: max-height 0.22s var(--ease), opacity 0.18s var(--ease); }
  .agent:focus-within .examples { max-height: 80px; opacity: 1; padding-top: 8px; }
  .ex { height: 28px; padding: 0 12px; border-radius: 14px; border: 1px solid var(--line-strong); background: transparent; color: var(--text-2); font-size: 12.5px; cursor: pointer; }
  .ex:hover:not(:disabled) { color: var(--text); background: var(--hover); }

  .filters { position: sticky; top: 0; z-index: 5; display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px 16px; padding: 12px 0; margin-bottom: 6px; background: var(--bg); }
  .chips { display: flex; gap: 4px; flex-wrap: wrap; min-width: 0; }
  .chips button { display: inline-flex; align-items: center; gap: 8px; height: 34px; padding: 0 13px; border: 1px solid transparent; border-radius: 17px; background: transparent; color: var(--text-2); cursor: pointer; white-space: nowrap; transition: background-color 0.18s var(--ease), color 0.18s var(--ease), transform 0.1s var(--ease); }
  .chips button:hover { background: var(--hover); color: var(--text); }
  .chips button:active { transform: scale(0.96); }
  .chips button.on { background: var(--surface-3); color: var(--text); font-weight: 600; }
  .chips b { font-weight: 600; font-size: 12.5px; opacity: 0.6; font-variant-numeric: tabular-nums; }
  .chips .state { width: 110px; height: 34px; border-radius: 17px; border-color: transparent; background-color: transparent; color: var(--text-2); }
  .chips .state.used { background-color: var(--surface-3); color: var(--text); }
  .selects { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .selects .select { width: 150px; }
  .selects .used { border-color: var(--line-strong); color: var(--text); }
  .more { height: 30px; padding: 0 10px; border: 0; border-radius: 8px; background: transparent; color: var(--muted); cursor: pointer; font-size: 13px; }
  .more:hover, .more.used { color: var(--text); background: var(--hover); }

  .grid-c { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(262px, 100%), 1fr)); gap: 16px; align-items: stretch; }
  .slot { display: flex; min-width: 0; content-visibility: auto; contain-intrinsic-size: auto 380px; }
  .slot.enter { content-visibility: visible; animation: riseIn 0.28s var(--ease) both; }
  .skel { height: 340px; border-radius: 16px; background: var(--surface); }
  .changes { margin-top: 22px; color: var(--text-2); }
  .changes summary { cursor: pointer; font-size: 13px; }
  .changes p { margin: 6px 0; }

  /* 1180 px de ventana ≈ 900 px de contenido tras la barra lateral: por debajo, el resumen se apila. */
  @media (max-width: 1180px) {
    .brief { grid-template-columns: minmax(0, 1fr); }
    .figures { grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr) minmax(0, 1fr); grid-template-rows: auto; }
    .next-due { grid-column: auto; }
  }
</style>
