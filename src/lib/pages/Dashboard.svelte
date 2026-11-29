<script lang="ts">
  import { onMount } from "svelte";
  import { slide, fade } from "svelte/transition";
  import { api } from "../api";
  import { app, openCommission, run, bump, toast } from "../state.svelte";
  import { agent, ask } from "../agent.svelte";
  import { dateTime } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import AgentBar from "../components/AgentBar.svelte";

  let s: any = $state(null);
  let showFinished = $state(false);
  let since: string | null = null;
  let done = $state<Set<string>>(new Set());

  // «Qué ha cambiado»: se compara con la última vez que se abrió el Resumen en este equipo.
  onMount(() => {
    try { since = localStorage.getItem("mc.lastSeen"); } catch {}
    const t = setTimeout(() => { try { localStorage.setItem("mc.lastSeen", new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 19)); } catch {} }, 4000);
    return () => clearTimeout(t);
  });
  $effect(() => {
    app.version;
    api.call("summary", { since }).then((r) => (s = r)).catch((e) => toast(String(e), "error"));
  });

  const key = (g: any, it: any) => `${g.commission_id}:${it.kind}:${it.id ?? it.text}`;
  async function act(g: any, it: any) {
    const k = key(g, it);
    const ok = await (async () => {
      switch (it.kind) {
        case "task": return run(api.save("tasks", { id: it.id, done: true }), "Tarea terminada");
        case "payment": return run(api.save("payments", { id: it.id, confirmed: true }), "Pago marcado como recibido");
        case "approval": return run(api.call("agent_approve", { ids: [it.id] }), "Cambio aplicado");
        case "ticket": return run(api.call("discord_ticket_action", { ticketId: it.id, action: "resume" }), "Reanudando el análisis");
        case "reply": return run(api.call("open_url", { url: it.url }));
        default: return g.commission_id ? openCommission(g.commission_id) : undefined;
      }
    })();
    if (ok !== undefined && ["task", "payment", "approval"].includes(it.kind)) {
      done = new Set([...done, k]);
      setTimeout(bump, 260);
    }
  }
  async function reject(g: any, it: any) {
    if ((await run(api.call("agent_reject", { ids: [it.id] }), "Propuesta descartada")) !== undefined) {
      done = new Set([...done, key(g, it)]);
      setTimeout(bump, 260);
    }
  }
  const ACTION: Record<string, string> = { task: "Terminar", payment: "Lo recibí", approval: "Aprobar", reply: "Abrir Discord", ticket: "Reanudar", ask: "Abrir", change: "Revisar" };
  const ICON: Record<string, string> = { task: "check", payment: "wallet", approval: "sparkles", reply: "send", ticket: "refresh", ask: "alert", change: "edit" };
  const todo = $derived((s?.todo ?? []) as any[]);
  const visible = (g: any) => g.items.filter((it: any) => !done.has(key(g, it)));
  const first = $derived(todo.find((g) => g.commission_id));
  const count = $derived(todo.reduce((n, g) => n + g.items.length, 0) - done.size);
  const list = $derived(((s?.commissions ?? []) as any[]).filter((c) => (showFinished ? !c.open : c.open)));
  const due = (d: number | null) => (d == null ? "" : d < 0 ? `atrasada ${-d} d` : d === 0 ? "hoy" : d === 1 ? "mañana" : `en ${d} días`);
  const EXAMPLES = ["¿Qué tenemos pendiente?", "¿Qué debemos entregar primero?", "Agenda una nueva comisión", "Resume los cambios del cliente"];
</script>

<div class="head">
  <h1>
    {#if !s}Cargando…{:else if count > 0}{count} {count === 1 ? "cosa por hacer" : "cosas por hacer"}.{#if first}{" "}<span class="lead">Lo primero: {first.title}.</span>{/if}{:else}Todo al día.{/if}
  </h1>
  {#if s}
    <p class="metrics">
      <span><b>{s.active}</b> comisiones activas</span>
      <span class:warn={s.attention > 0}><b>{s.attention}</b> {s.attention === 1 ? "pendiente" : "pendientes"} de atención</span>
      <span><b>{s.upcoming_week}</b> {s.upcoming_week === 1 ? "entrega" : "entregas"} esta semana</span>
    </p>
  {/if}
</div>

<div class="agent">
  <AgentBar placeholder="Pídele algo al agente: «Ya terminé la animación de Luna», «Esta semana solo puedo una hora al día»…" />
  <div class="examples">
    {#each EXAMPLES as e}<button class="ex press" disabled={agent.running} onclick={() => ask(e)}>{e}</button>{/each}
  </div>
</div>

{#if s}
  <div class="layout">
    <section class="todo">
      <h2>Qué tenemos que hacer</h2>
      {#each todo as g (g.commission_id ?? g.title)}
        {@const items = visible(g)}
        {#if items.length}
          <article class="group" transition:fade={{ duration: 180 }}>
            <button class="gh" onclick={() => g.commission_id && openCommission(g.commission_id)} disabled={!g.commission_id}>
              <span class="gt">{g.title}</span>
              {#if g.client}<span class="muted">{g.client}</span>{/if}
              <span class="grow"></span>
              {#if g.days_left != null}<span class="when" class:late={g.late || g.days_left < 0} class:soon={!g.late && g.days_left >= 0 && g.days_left <= 3}>{g.late && g.days_left >= 0 ? "no llega a tiempo" : due(g.days_left)}</span>{/if}
            </button>
            {#each items as it (key(g, it))}
              <div class="item" out:slide={{ duration: 200 }}>
                <span class="ic {it.kind}"><Icon name={ICON[it.kind] ?? "dot"} size={13} /></span>
                <span class="tx">
                  <span class="t" title={it.text}>{it.kind === "task" ? `Continuar: ${it.text}` : it.text}</span>
                  {#if it.kind === "task"}<span class="sub">{#if it.member}<i class="mdot" style="background: {it.color ?? 'var(--blue)'}"></i>{/if}{[it.member, it.when, `${it.hours} h`].filter(Boolean).join(", ")}</span>
                  {:else if it.hint}<span class="sub">{it.hint}</span>
                  {:else if it.since}<span class="sub">Escribió el {dateTime(it.since)}</span>{/if}
                </span>
                {#if it.kind === "approval"}<button class="btn sm ghost press" onclick={() => reject(g, it)}>Descartar</button>{/if}
                <button class="btn sm press" class:primary={it.kind === "approval"} onclick={() => act(g, it)}>{ACTION[it.kind] ?? "Abrir"}</button>
              </div>
            {/each}
          </article>
        {/if}
      {:else}
        <div class="empty">
          <Icon name="check" size={26} />
          <span>Nada pendiente. Cuando llegue un ticket nuevo o el agente detecte algo, aparecerá aquí.</span>
        </div>
      {/each}
    </section>

    <aside class="rail">
      <section>
        <div class="rh"><h2>{showFinished ? "Finalizadas" : "Comisiones activas"}</h2><button class="lnk" onclick={() => (showFinished = !showFinished)}>{showFinished ? "Ver activas" : "Ver finalizadas"}</button></div>
        {#each list as c (c.id)}
          <button class="row-c" onclick={() => openCommission(c.id)}>
            <span class="tx">
              <span class="t" title={c.title}>{c.title}</span>
              <span class="sub" title={c.next ?? ""}>{c.client ?? "Sin cliente"}{c.next ? `. Siguiente: ${c.next}` : ""}</span>
            </span>
            <span class="side">
              <span class="st" class:late={c.late}>{c.status_label}</span>
              {#if c.due}<span class="sub">{new Date(c.due + "T12:00:00").toLocaleDateString("es-MX", { day: "numeric", month: "short" })}</span>{/if}
            </span>
          </button>
        {:else}<p class="muted small">{showFinished ? "Aún no hay comisiones finalizadas." : "Sin comisiones activas."}</p>{/each}
      </section>

      {#if s.waiting.length}
        <section>
          <h2>Esperan respuesta</h2>
          {#each s.waiting as w}
            <button class="row-c" onclick={() => run(api.call("open_url", { url: w.url }))}>
              {#if w.avatar}<img class="av" src={w.avatar} alt="" loading="lazy" />{:else}<span class="av">{w.client.slice(0, 1).toUpperCase()}</span>{/if}
              <span class="tx"><span class="t">{w.client}</span><span class="sub">desde el {dateTime(w.since)}</span></span>
              <Icon name="external" size={13} />
            </button>
          {/each}
        </section>
      {/if}

      {#if s.upcoming.length}
        <section>
          <h2>Próximas entregas</h2>
          {#each s.upcoming as u (u.id)}
            <button class="row-c" onclick={() => openCommission(u.id)}>
              <span class="tx"><span class="t" title={u.title}>{u.title}</span></span>
              <span class="when" class:late={u.late || u.days_left < 0} class:soon={u.days_left >= 0 && u.days_left <= 3}>{u.label}</span>
            </button>
          {/each}
        </section>
      {/if}

      {#if s.changes.length}
        <details class="changes" open>
          <summary><h2>Desde tu última visita</h2></summary>
          {#each s.changes as c}<p class="small"><span class="muted">{dateTime(c.at)}</span> {c.text}</p>{/each}
        </details>
      {/if}
    </aside>
  </div>
{/if}

<style>
  .head { display: flex; flex-direction: column; gap: 6px; margin-bottom: 14px; }
  h1 { font-size: 26px; font-weight: 600; letter-spacing: -0.02em; line-height: 1.2; max-width: 70ch; }
  .lead { color: var(--text-2); font-weight: 400; }
  .metrics { display: flex; gap: 22px; margin: 0; color: var(--text-2); flex-wrap: wrap; }
  .metrics b { color: var(--text); font-weight: 600; }
  .metrics .warn b { color: var(--amber); }
  .agent { display: flex; flex-direction: column; gap: 8px; margin-bottom: 20px; }
  .examples { display: flex; gap: 6px; flex-wrap: wrap; }
  .ex { height: 26px; padding: 0 10px; border-radius: 999px; border: 1px solid var(--line); background: transparent; color: var(--text-2); font-size: 12px; cursor: pointer; transition: color 0.15s var(--ease), border-color 0.15s var(--ease); }
  .ex:hover:not(:disabled) { color: var(--text); border-color: var(--line-strong); }
  .layout { display: grid; grid-template-columns: minmax(0, 1fr) minmax(280px, 360px); gap: 28px; align-items: start; min-height: 0; }
  h2 { font-size: 13px; font-weight: 600; color: var(--text-2); margin: 0 0 8px; }
  .todo { display: flex; flex-direction: column; gap: 12px; min-width: 0; }
  .group { border: 1px solid var(--line); border-radius: 12px; background: var(--surface); overflow: hidden; }
  .gh { display: flex; align-items: baseline; gap: 10px; width: 100%; padding: 12px 14px 8px; border: 0; background: transparent; color: inherit; text-align: left; cursor: pointer; min-width: 0; }
  .gh:disabled { cursor: default; }
  .gh:hover:not(:disabled) .gt { color: var(--blue-2); }
  .gt { font-size: 15px; font-weight: 600; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; transition: color 0.15s var(--ease); }
  .gh .muted { white-space: nowrap; flex: none; }
  .when { font-size: 12px; color: var(--text-2); white-space: nowrap; flex: none; }
  .when.soon { color: var(--amber); }
  .when.late { color: var(--red); }
  .item { display: flex; align-items: center; gap: 12px; padding: 9px 14px; border-top: 1px solid var(--line); min-width: 0; }
  .ic { width: 26px; height: 26px; flex: none; display: grid; place-items: center; border-radius: 8px; background: var(--surface-2); color: var(--text-2); }
  .ic.approval { color: var(--blue-2); background: var(--blue-soft); }
  .ic.payment, .ic.reply { color: var(--amber); background: var(--amber-soft); }
  .ic.ticket { color: var(--red); background: var(--red-soft); }
  .tx { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 12px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; display: inline-flex; align-items: center; gap: 5px; }
  .mdot { display: inline-block; width: 7px; height: 7px; border-radius: 50%; }
  .item .btn { flex: none; }
  .rail { display: flex; flex-direction: column; gap: 22px; min-width: 0; position: sticky; top: 0; }
  .rh { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; }
  .lnk { border: 0; background: none; color: var(--blue-2); font-size: 12px; cursor: pointer; padding: 0; }
  .row-c { display: flex; align-items: center; gap: 10px; width: 100%; padding: 8px 8px; margin: 0 -8px; border: 0; border-radius: 8px; background: transparent; color: inherit; text-align: left; cursor: pointer; min-width: 0; transition: background 0.15s var(--ease); }
  .row-c:hover { background: var(--hover); }
  .row-c .side { display: flex; flex-direction: column; align-items: flex-end; flex: none; }
  .st { font-size: 12px; color: var(--text-2); white-space: nowrap; }
  .st.late { color: var(--red); }
  .av { width: 26px; height: 26px; border-radius: 50%; flex: none; display: grid; place-items: center; background: var(--surface-3); font-size: 12px; font-weight: 600; object-fit: cover; }
  .changes summary { list-style: none; cursor: pointer; }
  .changes p { margin: 4px 0; }
  @media (max-width: 1100px) { .layout { grid-template-columns: 1fr; } .rail { position: static; } }
</style>
