<script lang="ts">
  import { api } from "../api";
  import { app, run, go } from "../state.svelte";
  import { dateTime } from "../fmt";
  import Icon from "./Icon.svelte";

  let q: any = $state(null);
  let open = $state(false);

  // Solo lee los contadores registrados (sin llamar a Gemini); se refresca cada 30 s y al cambiar datos.
  async function load() {
    q = await api.call("ai_quota").catch(() => null);
  }
  $effect(() => {
    app.version;
    load();
    const t = setInterval(load, 30000);
    return () => clearInterval(t);
  });

  const tone = $derived(
    !q || q.status === "unavailable" || q.status === "paused" || q.status === "exhausted" ? "grey" : q.pct_available > 50 ? "green" : q.pct_available >= 20 ? "amber" : "red",
  );
  const name = $derived(q?.provider === "openrouter" ? "OpenRouter" : "Gemini");
  const label = $derived(
    !q ? "…" : q.status === "unavailable" ? "sin API key" : q.status === "paused" ? "en pausa" : q.status === "exhausted" ? "cuota agotada" : `${q.pct_available} % disponible`,
  );
  const n = (x: number) => (x ?? 0).toLocaleString("es-MX");
</script>

<div class="wrap">
  <button class="meter {tone}" onclick={() => (open = !open)} title="Consumo de IA (cuota interna de MisterCommissions)">
    <span class="star">✦</span>{name} · {label}
  </button>
  {#if open && q}
    <div class="backdrop" role="presentation" onclick={() => (open = false)}></div>
    <div class="panel" role="dialog" aria-label="Consumo de IA">
      <div class="row between"><b>{name} · {q.model}</b><span class="chip {q.free_only ? 'green' : 'amber'}">{q.free_only ? "Solo gratis" : "Modo gratuito desactivado"}</span></div>
      <div class="bar"><span class={tone} style="width: {q.pct_available}%"></span></div>
      <div class="kv"><span>Disponible hoy</span><b>{q.pct_available} % · {n(q.remaining)} de {n(q.internal.rpd)} solicitudes</b></div>
      <div class="kv"><span>Consumido</span><b>{100 - q.pct_available} % · {n(q.used_today)} ({n(q.auto_used)} tickets/bandeja · {n(q.direct_used)} instrucciones)</b></div>
      <div class="kv"><span>Reparto</span><b>automatización hasta {n(q.internal.auto_cap)} · {q.internal.reserve_pct} % reservado al equipo</b></div>
      <div class="kv"><span>Último minuto</span><b>{q.last_minute} / {q.internal.rpm}{q.window_reset ? ` · libre a las ${dateTime(q.window_reset).slice(-5)}` : ""}</b></div>
      <div class="kv"><span>Tokens hoy</span><b>{n(q.tokens_in)} entrada · {n(q.tokens_out)} salida{q.tokens_cached ? ` · ${n(q.tokens_cached)} en caché` : ""}</b></div>
      <div class="kv"><span>En cola</span><b>{q.queue_tickets} tickets · {q.queue_inbox} en bandeja{q.active ? " · procesando ahora" : ""}</b></div>
      <div class="kv"><span>Fallidas hoy</span><b>{q.failed_today}{q.last_quota_error ? ` · último límite ${dateTime(q.last_quota_error)}` : ""}</b></div>
      <div class="kv"><span>Reinicio de cuota (Google)</span><b>{q.next_reset ? dateTime(q.next_reset) : "—"} (aprox.)</b></div>
      <div class="kv"><span>Costo registrado (mes)</span><b>${q.month_cost}</b></div>
      {#if q.status === "paused"}<div class="alert amber small">La IA está en pausa hasta aceptar la política de datos en Configuración › IA. Los tickets se siguen guardando.</div>{/if}
      {#if q.status === "unavailable"}<div class="alert small">Sin API key: la app funciona normal y la IA espera en cola.</div>{/if}
      <p class="tiny muted" style="margin: 0">{q.official_note}</p>
      <div class="row">
        <button class="btn sm" onclick={() => run(api.call("open_url", { url: "https://aistudio.google.com/usage" }))}><Icon name="external" size={13} />Google AI Studio</button>
        <button class="btn sm ghost" onclick={() => { open = false; go("settings", { tab: "ai" }); }}><Icon name="settings" size={13} />Límites</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .wrap { position: relative; flex: none; }
  .meter { display: inline-flex; align-items: center; gap: 6px; height: 26px; padding: 0 10px; border-radius: 999px; border: 1px solid var(--line); background: var(--surface-2); color: var(--text-2); font-size: 12px; cursor: pointer; transition: border-color 0.15s, color 0.15s; }
  .meter:hover { color: var(--text); border-color: rgba(255, 255, 255, 0.14); }
  .star { font-size: 12px; }
  .meter.green .star { color: var(--green); }
  .meter.amber .star { color: var(--amber); }
  .meter.red .star { color: var(--red); }
  .meter.grey { opacity: 0.75; }
  .backdrop { position: fixed; inset: 0; z-index: 40; }
  .panel { position: absolute; right: 0; top: 32px; z-index: 41; width: 380px; display: flex; flex-direction: column; gap: 7px; padding: 14px; border-radius: 12px; border: 1px solid var(--line); background: rgba(14, 14, 18, 0.92); backdrop-filter: blur(18px); box-shadow: 0 14px 40px rgba(0, 0, 0, 0.45); animation: pop 0.16s ease-out; font-size: 12.5px; }
  @keyframes pop { from { opacity: 0; transform: translateY(-4px) scale(0.98); } to { opacity: 1; transform: none; } }
  .kv { display: flex; justify-content: space-between; gap: 10px; }
  .kv span { color: var(--text-2); }
  .kv b { font-weight: 600; text-align: right; }
  .bar { height: 6px; border-radius: 99px; background: var(--line); overflow: hidden; }
  .bar span { display: block; height: 100%; border-radius: 99px; transition: width 0.4s ease; }
  .bar .green { background: var(--green); }
  .bar .amber { background: var(--amber); }
  .bar .red { background: var(--red); }
  .bar .grey { background: #666; }
</style>
