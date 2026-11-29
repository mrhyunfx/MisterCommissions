<script lang="ts">
  import { api } from "../api";
  import { app, run, go } from "../state.svelte";
  import { dateTime } from "../fmt";
  import Icon from "./Icon.svelte";

  let q: any = $state(null);
  let dc: any = $state(null);
  let open = $state<null | "ai" | "discord">(null);
  let pos = $state({ top: 0, right: 0 });

  // Solo lee contadores ya registrados: nunca hace una llamada a Gemini para refrescar el indicador.
  async function load() {
    [q, dc] = await Promise.all([api.call("ai_quota").catch(() => null), api.call("discord_status").catch(() => null)]);
  }
  $effect(() => {
    app.version;
    load();
    const t = setInterval(() => !document.hidden && load(), 30000);
    return () => clearInterval(t);
  });

  function toggle(which: "ai" | "discord", e: MouseEvent) {
    if (open === which) return (open = null);
    // Se ancla al botón y se mantiene dentro de la ventana (también con escalado DPI o ventanas pequeñas).
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    pos = { top: r.bottom + 8, right: Math.max(12, window.innerWidth - r.right) };
    open = which;
  }

  const aiTone = $derived(!q || q.status !== "ok" ? "off" : q.pct_available > 50 ? "ok" : q.pct_available >= 20 ? "mid" : "low");
  const aiText = $derived(!q ? "IA" : q.status === "unavailable" ? "IA sin configurar" : q.status === "paused" ? "IA en pausa" : q.status === "exhausted" ? "IA sin cuota hoy" : `IA ${q.pct_available} %`);
  const dcState = $derived(dc?.bot?.state ?? "off");
  const dcTone = $derived(dcState === "connected" ? "ok" : dcState === "error" ? "low" : ["connecting", "reconnecting", "restarting"].includes(dcState) ? "mid" : "off");
  const dcText = $derived(({ connected: "Discord conectado", error: "Discord con error", connecting: "Conectando a Discord", reconnecting: "Reconectando a Discord" } as Record<string, string>)[dcState] ?? "Discord apagado");
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (open = null)} onresize={() => (open = null)} />

<div class="pills">
  <button class="pill press" onclick={(e) => toggle("discord", e)} title={dcText}><span class="dot {dcTone}"></span>Discord</button>
  <button class="pill press" onclick={(e) => toggle("ai", e)} title="Disponibilidad de la IA hoy"><span class="dot {aiTone}"></span>{aiText}</button>
</div>

{#if open}
  <div class="backdrop" role="presentation" onclick={() => (open = null)}></div>
  <div class="popover panel" style="top: {pos.top}px; right: {pos.right}px" role="dialog" aria-label={open === "ai" ? "Disponibilidad de la IA" : "Estado de Discord"}>
    {#if open === "ai" && q}
      <b>Gemini {q.status === "ok" ? "disponible" : aiText.replace("IA ", "").toLowerCase()}</b>
      <div class="bar"><span class={aiTone} style="width: {q.pct_available}%"></span></div>
      <p class="small">Quedan <b>{q.remaining}</b> de {q.internal.rpd} solicitudes hoy. {q.queue_tickets ? `${q.queue_tickets} tickets esperan su turno.` : "No hay nada en cola."}</p>
      {#if q.status === "exhausted" || q.remaining === 0}<p class="small muted">Se restablece hacia el {dateTime(q.next_reset)}. Los tickets se siguen guardando y se procesan solos después.</p>{/if}
      {#if q.status === "paused"}<p class="small muted">Acepta la política de datos en Configuración para que el agente empiece a trabajar.</p>{/if}
      {#if q.status === "unavailable"}<p class="small muted">Añade la API key gratuita en Configuración. Todo lo demás funciona sin IA.</p>{/if}
      <p class="small muted">Vuestras instrucciones tienen reservado el {q.internal.reserve_pct} % del día; el resto lo usan los tickets.</p>
      <details>
        <summary class="small muted">Detalles técnicos</summary>
        <div class="tech tiny muted">
          <span>Modelo {q.model}{q.free_only ? ", solo gratuito" : ""}</span>
          <span>{q.last_minute}/{q.internal.rpm} solicitudes en el último minuto</span>
          <span>Tokens hoy: {q.tokens_in.toLocaleString("es-MX")} de entrada y {q.tokens_out.toLocaleString("es-MX")} de salida</span>
          <span>{q.failed_today} solicitudes fallidas hoy</span>
          <span>{q.official_note}</span>
        </div>
      </details>
      <div class="row">
        <button class="btn sm" onclick={() => run(api.call("open_url", { url: "https://aistudio.google.com/usage" }))}><Icon name="external" size={13} />Google AI Studio</button>
        <button class="btn sm ghost" onclick={() => { open = null; go("settings", { tab: "ai" }); }}>Configurar</button>
      </div>
    {:else if open === "discord"}
      <b>{dcText}</b>
      {#if dc?.bot?.guild_name}<p class="small">Servidor {dc.bot.guild_name}{dc.bot.user ? `, bot ${dc.bot.user}` : ""}.</p>{/if}
      {#if dc?.bot?.error}<p class="small warn">{dc.bot.error}</p>{/if}
      {#if dc}<p class="small muted">{dc.open} tickets abiertos{dc.queued ? `, ${dc.queued} con mensajes por analizar` : ""}.</p>{/if}
      <div class="row">
        <button class="btn sm" onclick={() => { open = null; go("discord"); }}>Ver tickets</button>
        <button class="btn sm ghost" onclick={() => { open = null; go("settings", { tab: "integrations" }); }}>Configurar</button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .pills { display: flex; gap: 6px; flex: none; }
  .pill { display: inline-flex; align-items: center; gap: 7px; height: 26px; padding: 0 10px; border-radius: 999px; border: 1px solid var(--line); background: var(--surface); color: var(--text-2); font-size: 12px; cursor: pointer; transition: border-color 0.15s var(--ease), color 0.15s var(--ease); }
  .pill:hover { color: var(--text); border-color: var(--line-strong); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--muted); }
  .dot.ok { background: var(--green); }
  .dot.mid { background: var(--amber); }
  .dot.low { background: var(--red); }
  .backdrop { position: fixed; inset: 0; z-index: calc(var(--z-popover) - 1); }
  .panel { width: min(360px, calc(100vw - 24px)); padding: 14px; display: flex; flex-direction: column; gap: 8px; }
  .panel p { margin: 0; }
  .bar { height: 6px; border-radius: 99px; background: var(--line); overflow: hidden; }
  .bar span { display: block; height: 100%; border-radius: 99px; transition: width 0.3s var(--ease); background: var(--muted); }
  .bar .ok { background: var(--green); }
  .bar .mid { background: var(--amber); }
  .bar .low { background: var(--red); }
  .tech { display: flex; flex-direction: column; gap: 3px; margin-top: 6px; }
  .warn { color: var(--amber); }
  summary { cursor: pointer; }
</style>
