<script lang="ts">
  import { agent, approve, reject, undo, TOOL_LABEL, WRITE_TOOLS, md } from "../agent.svelte";
  import { openCommission, go } from "../state.svelte";
  import { dateTime } from "../fmt";
  import Icon from "./Icon.svelte";

  const run = $derived(agent.open?.run);
  const actions = $derived(agent.open?.actions ?? []);
  const writes = $derived(actions.filter((a: any) => WRITE_TOOLS.has(a.tool)));
  const reads = $derived(actions.filter((a: any) => !WRITE_TOOLS.has(a.tool)));
  const proposed = $derived(writes.filter((a: any) => a.status === "proposed"));
  const undoable = $derived(writes.filter((a: any) => a.status === "executed"));
  const S: Record<string, [string, string]> = {
    executed: ["Hecho", "green"], proposed: ["Pendiente de aprobación", "amber"], rejected: ["Descartado", ""],
    undone: ["Deshecho", ""], failed: ["Falló", "red"], running: ["En curso", "blue"],
  };

  function brief(a: any): string {
    const x = a.args ?? {};
    const r = a.result ?? {};
    const bits = [x.title ?? r.title, x.name, x.summary, x.query, x.date, x.due_at, x.status && `estado: ${x.status}`, x.price && `precio: ${x.price}`, x.due_date && `entrega: ${x.due_date}`,
      x.hours_per_day !== undefined && x.hours_per_day !== null ? `${x.hours_per_day} h/día ${x.start_date}→${x.end_date}` : null, x.amount && `${x.amount} ${x.currency}`, x.target_date && `antes del ${x.target_date}`,
      r.existed ? "ya existía (no se duplicó)" : null, r.error].filter(Boolean);
    return bits.join(" · ");
  }
  const cid = (a: any) => a.result?.commission_id ?? a.args?.commission_id;
</script>

{#if agent.open && run}
  <section class="ap">
    <header>
      <div class="row between">
        <span class="row"><Icon name="sparkles" /><b>Agente</b><span class="tiny muted">{dateTime(run.created_at)} · {run.source}</span></span>
        <button class="icon-btn" onclick={() => (agent.open = null)} aria-label="Cerrar"><Icon name="x" /></button>
      </div>
      <p class="input">{run.input}</p>
    </header>
    <div class="body">
      {#if run.error}<div class="alert red small">{run.error}</div>{/if}
      {#if run.summary}<div class="md">{@html md(run.summary)}</div>{/if}
      {#each agent.open.check?.warnings ?? [] as w}<div class="alert small" style="margin-top: 8px"><Icon name="alert" size={14} />{w}</div>{/each}

      {#if proposed.length}
        <div class="block">
          <div class="row between"><h3>Requiere tu aprobación</h3>
            {#if proposed.length > 1}<button class="btn primary sm" onclick={() => approve(proposed.map((a: any) => a.id))}>Aprobar todo ({proposed.length})</button>{/if}</div>
          {#each proposed as a (a.id)}
            <div class="act">
              <div class="grow"><b class="small">{TOOL_LABEL[a.tool] ?? a.tool}</b><div class="tiny muted">{a.reason ?? ""}{a.reason ? " · " : ""}{brief(a)}</div></div>
              <button class="btn sm primary" onclick={() => approve([a.id])}>Aprobar</button>
              <button class="btn sm ghost" onclick={() => reject([a.id])}>Descartar</button>
            </div>
          {/each}
        </div>
      {/if}

      {#if writes.length}
        <div class="block">
          <div class="row between"><h3>Cambios realizados</h3>
            {#if undoable.length}<button class="btn sm" onclick={() => undo(undoable.map((a: any) => a.id))}><Icon name="undo" size={13} />Deshacer todo</button>{/if}</div>
          {#each writes.filter((a: any) => a.status !== "proposed") as a (a.id)}
            <div class="act">
              <span class="chip {S[a.status]?.[1] ?? ''}">{S[a.status]?.[0] ?? a.status}</span>
              <div class="grow" style="min-width: 0"><span class="small">{TOOL_LABEL[a.tool] ?? a.tool}</span><div class="tiny muted ellipsis" title={brief(a)}>{brief(a)}</div></div>
              {#if cid(a)}<button class="icon-btn" title="Abrir comisión" onclick={() => openCommission(cid(a))}><Icon name="external" size={14} /></button>{/if}
              {#if a.status === "executed"}<button class="icon-btn" title="Deshacer" onclick={() => undo([a.id])}><Icon name="undo" size={14} /></button>{/if}
            </div>
          {/each}
        </div>
      {/if}
      {#if reads.length}<p class="tiny muted" style="margin-top: 10px">Consultas: {reads.map((a: any) => TOOL_LABEL[a.tool] ?? a.tool).join(", ")}</p>{/if}
      <p class="tiny muted">{run.turns} paso(s) · {run.prompt_tokens + run.completion_tokens} tokens · ${run.cost ?? "0"} USD · modo {run.mode === "automatic" ? "automático" : run.mode === "assisted" ? "asistido" : "supervisado"}</p>
      <button class="btn sm ghost" onclick={() => { agent.open = null; go("assistant"); }}>Ver historial del agente</button>
    </div>
  </section>
{/if}

<style>
  .ap { position: fixed; right: 16px; top: 58px; z-index: var(--z-popover); width: min(520px, calc(100vw - 40px)); max-height: calc(100vh - 76px); display: flex; flex-direction: column; background: var(--surface); border-radius: 14px; box-shadow: var(--shadow); animation: pop 0.2s var(--ease); }
  header { padding: 12px 14px 8px; border-bottom: 1px solid var(--line); }
  .input { margin: 6px 0 0; font-size: 12.5px; color: var(--text-2); max-height: 64px; overflow: auto; white-space: pre-wrap; }
  .body { padding: 12px 14px 14px; overflow: auto; }
  .block { margin-top: 14px; }
  .block h3 { margin: 0 0 6px; }
  .act { display: flex; align-items: center; gap: 8px; padding: 6px 0; border-bottom: 1px solid var(--line); }
  :global(.md) { font-size: 13px; line-height: 1.5; }
  :global(.md .mh) { font-weight: 700; margin: 6px 0 2px; }
  :global(.md .ml) { position: relative; }
  :global(.md .ml)::before { content: "•"; position: absolute; margin-left: -12px; color: var(--muted); }
  :global(.md .mt) { display: grid; grid-auto-flow: column; grid-auto-columns: 1fr; gap: 8px; font-size: 12px; padding: 3px 0; border-bottom: 1px solid var(--line); }
  :global(.md .sp) { height: 6px; }
  :global(.md code) { font-family: var(--mono); font-size: 11.5px; }
  @keyframes pop { from { opacity: 0; transform: translateY(-6px); } }
</style>
