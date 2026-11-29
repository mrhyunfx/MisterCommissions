<script lang="ts">
  import { api, type Row } from "../api";
  import { app, run, openCommission, go } from "../state.svelte";
  import { openRun, md } from "../agent.svelte";
  import { dateTime } from "../fmt";
  import Icon from "../components/Icon.svelte";

  let data: any = $state(null);
  let filter = $state("active");
  let q = $state("");

  $effect(() => {
    app.version;
    const load = () => api.call("discord_tickets").then((d) => (data = d)).catch(() => {});
    load();
    const t = setInterval(load, 15000);
    return () => clearInterval(t);
  });

  const FILTERS: [string, string, (t: Row) => boolean][] = [
    ["active", "Activos", (t) => t.status === "open" && !t.finished],
    ["finished", "Finalizados", (t) => t.finished],
    ["unanswered", "Sin responder", (t) => t.unanswered],
    ["waiting", "Esperan actualización", (t) => t.status === "open" && (t.waiting_on === "team" || t.unanswered_long)],
    ["info", "Falta información", (t) => t.missing?.length > 0],
    ["processed", "Procesados", (t) => t.state === "processed"],
    ["problems", "Problemas", (t) => t.problems?.length > 0 || t.state === "error"],
    ["all", "Todos", () => true],
  ];
  const ST: Record<string, [string, string]> = {
    new: ["Nuevo", "blue"], waiting: ["Agrupando mensajes", "blue"], processing: ["Procesando…", "blue"], processed: ["Procesado", "green"],
    needs_info: ["Falta información", "amber"], error: ["Error", "red"], quota: ["En cola (cuota gratuita)", "amber"],
  };
  const STATUS: Record<string, string> = Object.fromEntries(
    (app.schema?.entities.find((e: any) => e.name === "commissions")?.cols.find((c: any) => c.name === "status")?.options ?? []).map((o: any) => [o[0] ?? o.value, o[1] ?? o.label]),
  );
  const tickets = $derived((data?.tickets ?? []) as Row[]);
  const list = $derived.by(() => {
    const f = FILTERS.find((x) => x[0] === filter)![2];
    const n = q.trim().toLowerCase();
    return tickets.filter((t) => f(t) && (!n || [t.name, t.client, t.opener, t.commission_code, t.summary].some((x) => x?.toLowerCase().includes(n))));
  });
  const count = (k: string) => tickets.filter(FILTERS.find((x) => x[0] === k)![2]).length;
  const recent = $derived(
    tickets
      .flatMap((t) => (t.changes ?? []).slice(0, 3).map((c: Row) => ({ ...c, name: t.name })))
      .sort((a, b) => (a.at < b.at ? 1 : -1))
      .slice(0, 8),
  );
</script>

<div class="page-head">
  <div><h1>Discord</h1><p>Tickets de MisterCrew organizados por el agente: cliente, comisión, lo que falta y quién debe responder.</p></div>
  <div class="row">
    <input class="input sm" style="width: 200px" placeholder="Buscar ticket o cliente" bind:value={q} />
    <button class="btn sm" onclick={() => run(api.call("discord_sync", { ticketId: null }), "Sincronización solicitada")}><Icon name="refresh" size={13} />Sincronizar</button>
    <button class="btn sm ghost" onclick={() => go("settings", { tab: "integrations" })}><Icon name="settings" size={13} />Configurar</button>
  </div>
</div>

<div class="seg wrap" style="margin-bottom: 12px">
  {#each FILTERS as [k, l]}<button class:on={filter === k} onclick={() => (filter = k)}>{l} <span class="tiny muted">{count(k)}</span></button>{/each}
</div>

{#if recent.length}
  <div class="card recent small">
    <b>Cambios recientes</b>
    {#each recent as c}<span><span class="muted tiny">{dateTime(c.at)}</span> #{c.name}: {c.text}</span>{/each}
  </div>
{/if}

<div class="list">
  {#each list as t (t.id)}
    <article class="card item">
      <div class="row between wrap">
        <span class="row small wrap">
          <b>#{t.name}</b>
          {#if t.status !== "open"}<span class="chip">{t.status === "deleted" ? "Eliminado" : "Cerrado"}</span>{/if}
          {#if t.channel_status}<span class="chip {t.finished ? 'green' : t.channel_status === 'in_progress' ? 'orange' : ''}">{STATUS[t.channel_status] ?? t.channel_status}</span>{/if}
          <span class="chip {ST[t.state]?.[1] ?? ''}">{ST[t.state]?.[0] ?? t.state}</span>
          {#if t.unanswered}<span class="chip {t.unanswered_long ? 'red' : 'amber'}">Sin responder</span>{/if}
          {#if t.waiting_on === "client"}<span class="chip">Esperando al cliente</span>{/if}
          <span class="muted">{t.client ?? t.opener ?? "cliente sin identificar"}</span>
          <span class="tiny muted">{t.messages} mensajes · {dateTime(t.last_client_at ?? t.updated_at)}</span>
        </span>
        <span class="row" style="gap: 4px">
          {#if t.commission_id}<button class="btn sm ghost" onclick={() => openCommission(t.commission_id)}><Icon name="briefcase" size={13} />{t.commission_code}</button>{/if}
          {#if t.run_id}<button class="btn sm ghost" onclick={() => openRun(t.run_id)}><Icon name="sparkles" size={13} />Acciones</button>{/if}
          <button class="icon-btn" title="Procesar ahora" onclick={() => run(api.call("discord_sync", { ticketId: t.id }), "Sincronización solicitada")}><Icon name="refresh" size={14} /></button>
          <button class="btn sm" onclick={() => run(api.call("open_url", { url: t.url }))}><Icon name="external" size={13} />Abrir en Discord</button>
        </span>
      </div>
      {#if t.summary}<div class="md sum">{@html md(t.summary)}</div>{:else}<p class="small muted" style="margin: 0">Aún sin resumen{t.pending ? ` · ${t.pending} mensaje(s) en cola` : ""}.</p>{/if}
      {#if t.missing?.length}<div class="small"><b>Falta:</b> {t.missing.join(", ")}</div>{/if}
      {#if t.problems?.length}<div class="small" style="color: var(--red)"><b>Posibles problemas:</b> {t.problems.join(", ")}</div>{/if}
    </article>
  {:else}
    <div class="empty"><Icon name="inbox" size={28} /><span>{data?.guild ? "No hay tickets en esta vista." : "Configura el bot de Discord en Configuración › Discord y servidor."}</span></div>
  {/each}
</div>

<style>
  .list { display: flex; flex-direction: column; gap: 10px; }
  .item { display: flex; flex-direction: column; gap: 8px; }
  .sum { padding: 10px 12px; border-radius: 8px; background: var(--surface-2); }
  .recent { display: flex; flex-direction: column; gap: 3px; margin-bottom: 12px; }
</style>
