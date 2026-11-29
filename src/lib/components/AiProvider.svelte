<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { app, run, bump, setSetting } from "../state.svelte";
  import { dateTime } from "../fmt";
  import Icon from "./Icon.svelte";

  let ai: any = $state(null);
  let gkey = $state("");
  let okey = $state("");
  let check: any = $state(null);
  let busy = $state(false);
  const remote = $derived(!!app.info?.remote);

  $effect(() => {
    app.version;
    api.call("ai_status").then((s) => (ai = s)).catch(() => {});
  });
  const set = (k: string, v: unknown, msg = "Ajuste guardado") => run(setSetting(k, v), msg);

  async function saveKey(provider: string, key: string) {
    if ((await run(api.call("ai_set_key", { key, provider }), "API key guardada en el almacén seguro del sistema")) !== undefined) {
      gkey = ""; okey = ""; bump();
    }
  }
  async function clearKey(provider: string) {
    if (await ask("¿Eliminar esta API key del almacén de credenciales?", { title: "Eliminar API key", kind: "warning" })) {
      await run(api.call("ai_clear_key", { provider }), "API key eliminada");
      bump();
    }
  }
  async function validate() {
    busy = true;
    check = await run(api.call("ai_check"));
    busy = false;
  }
  async function freeOnly(on: boolean) {
    if (!on && !(await ask("Sin el modo exclusivamente gratuito podrías usar modelos de pago con cargos en tu cuenta. ¿Desactivarlo?", { title: "Modo gratuito", kind: "warning" }))) { bump(); return; }
    await set("ai_free_only", on);
  }
</script>

<div class="card col">
  <div class="row between">
    <h3 style="margin: 0">Proveedor de IA</h3>
    <div class="seg">
      <button class:on={app.settings.ai_provider !== "openrouter"} onclick={() => set("ai_provider", "gemini")}>Google Gemini</button>
      <button class:on={app.settings.ai_provider === "openrouter"} onclick={() => set("ai_provider", "openrouter")}>OpenRouter</button>
    </div>
  </div>
  <label class="check"><input type="checkbox" class="toggle" checked={app.settings.ai_free_only !== false} onchange={(e) => freeOnly(e.currentTarget.checked)} /><b>Exclusivamente gratuito</b> — bloquea cualquier modelo de pago antes de enviar nada (recomendado).</label>
  {#if remote}<div class="alert blue small"><Icon name="link" />Modo remoto: estos ajustes son los del servidor; sus API keys se configuran allí como variables de entorno.</div>{/if}

  {#if app.settings.ai_provider !== "openrouter"}
    <h4>Google Gemini · API oficial, nivel gratuito</h4>
    <p class="small muted" style="margin: 0">Crea una API key gratis en <button class="lnk" onclick={() => run(api.call("open_url", { url: "https://aistudio.google.com/apikey" }))}>Google AI Studio</button> en un proyecto <b>sin facturación</b>: así Google nunca puede cobrar (al agotar la cuota solo responde «límite alcanzado»). No actives la facturación ni recargas.</p>
    {#if !remote}
      {#if ai?.has_gemini_key}<div class="row"><span class="chip green"><Icon name="shield" size={12} />API key de Gemini configurada</span><button class="btn sm danger" onclick={() => clearKey("gemini")}>Eliminar</button></div>{/if}
      <div class="row"><input class="input" type="password" autocomplete="off" placeholder={ai?.has_gemini_key ? "Reemplazar API key…" : "AIza…"} bind:value={gkey} /><button class="btn primary" disabled={gkey.trim().length < 20} onclick={() => saveKey("gemini", gkey)}>Guardar</button></div>
    {/if}
    <div class="grid g3">
      <label class="field"><span>Modelo</span><input class="input mono" value={app.settings.gemini_model ?? "auto"} placeholder="auto" onchange={(e) => set("gemini_model", e.currentTarget.value.trim() || "auto")} /></label>
      <label class="field"><span>Máx. solicitudes por minuto</span><input class="input num" value={app.settings.ai_rpm} onchange={(e) => set("ai_rpm", Number(e.currentTarget.value))} /></label>
      <label class="field"><span>Máx. solicitudes por día</span><input class="input num" value={app.settings.ai_rpd} onchange={(e) => set("ai_rpd", Number(e.currentTarget.value))} /></label>
    </div>
    <label class="field" style="max-width: 360px"><span>Reserva para vuestras instrucciones directas (%)</span><input class="input num" value={app.settings.ai_reserve_pct ?? 30} onchange={(e) => set("ai_reserve_pct", Number(e.currentTarget.value))} /></label>
    <p class="tiny muted" style="margin: 0">La automatización de tickets usa como máximo el resto de la cuota diaria (70 % por defecto); vuestras instrucciones pueden usarla entera. Prioridad: tickets nuevos y cambios antes que el historial importado.</p>
    <p class="tiny muted" style="margin: 0"><b>auto</b> elige el Flash-Lite estable más reciente disponible para tu key (Tool Calling y respuestas estructuradas). Los límites locales quedan por debajo de la cuota gratuita de Google; al agotarse, los tickets y la bandeja esperan en cola y se reintentan solos.</p>
    {#if ai}<span class="small">Hoy: <b>{ai.gemini_today}</b> de {ai.rpd} solicitudes · {ai.queued} en cola{ai.retry_at ? ` · reintento ${dateTime(ai.retry_at)}` : ""}</span>{/if}

    <div class="alert {app.settings.ai_privacy_ack ? 'green' : 'amber'} small col" style="align-items: flex-start; gap: 6px">
      <b>Privacidad de los clientes</b>
      <span>Según los términos de la API de Gemini, en el <b>nivel gratuito</b> Google puede usar lo que envías para mejorar sus productos (incluido el entrenamiento) y revisores humanos pueden leerlo. Por eso MisterCommissions quita correos, teléfonos, números largos (tarjetas, cuentas) e identificadores de Discord antes de enviar, y solo manda los mensajes nuevos relevantes. No pegues en la app datos confidenciales que no quieras compartir.</span>
      <button class="lnk" onclick={() => run(api.call("open_url", { url: "https://ai.google.dev/gemini-api/terms" }))}>Leer los términos de la API de Gemini</button>
      <label class="check"><input type="checkbox" checked={!!app.settings.ai_privacy_ack} onchange={(e) => set("ai_privacy_ack", e.currentTarget.checked, e.currentTarget.checked ? "Política aceptada: la IA puede procesar los pendientes" : "La IA queda en pausa")} />Entiendo y acepto enviar los datos anonimizados de clientes a Gemini (nivel gratuito).</label>
      {#if !app.settings.ai_privacy_ack}<span>Mientras no lo aceptes no se envía nada: los pendientes esperan en cola.</span>{/if}
    </div>
  {:else}
    <h4>OpenRouter</h4>
    <p class="small muted" style="margin: 0">En modo gratuito solo se permiten modelos <span class="mono">:free</span> o <span class="mono">openrouter/free</span> con precio 0 verificado. Muchos proveedores gratuitos registran o entrenan con los prompts: revisa tu configuración de privacidad en OpenRouter.</p>
    {#if !remote}
      {#if ai?.has_openrouter_key}<div class="row"><span class="chip green"><Icon name="shield" size={12} />API key configurada</span><button class="btn sm danger" onclick={() => clearKey("openrouter")}>Eliminar</button></div>{/if}
      <div class="row"><input class="input" type="password" autocomplete="off" placeholder="sk-or-v1-…" bind:value={okey} /><button class="btn primary" disabled={okey.trim().length < 20} onclick={() => saveKey("openrouter", okey)}>Guardar</button></div>
    {/if}
    <div class="grid g2">
      <label class="field"><span>Modelo</span><input class="input mono" value={app.settings.ai_model} onchange={(e) => set("ai_model", e.currentTarget.value.trim())} /></label>
      <label class="field"><span>Límite de gasto mensual (USD)</span><input class="input num" value={app.settings.ai_limit_usd} onchange={(e) => set("ai_limit_usd", e.currentTarget.value.trim())} /></label>
    </div>
    {#if ai}<span class="small">Este mes: <b>${ai.month_spent}</b> de ${ai.limit} · {ai.month_requests} solicitudes</span>{/if}
  {/if}

  <div class="row"><button class="btn" disabled={busy} onclick={validate}><Icon name="check" size={14} />Verificar modelo (disponibilidad, precio y compatibilidad)</button></div>
  {#if check}
    <div class="alert {check.issues.length ? '' : 'green'} small col" style="gap: 2px; align-items: flex-start">
      <span><b>{check.model.id}</b> · structured outputs: {check.model.structured_outputs ? "sí" : "no"} · herramientas: {check.model.tools ? "sí" : "no"} · imágenes: {check.model.images ? "sí" : "no"}{check.model.context_length ? ` · contexto ${check.model.context_length.toLocaleString("es-MX")} tokens` : ""}</span>
      <span>Precio: {parseFloat(check.model.prompt_price) === 0 && parseFloat(check.model.completion_price) === 0 ? "gratis" : `$${(parseFloat(check.model.prompt_price) * 1e6).toFixed(3)} / M tokens de entrada · $${(parseFloat(check.model.completion_price) * 1e6).toFixed(3)} / M de salida`}</span>
      {#each check.issues as i}<span>{i}</span>{/each}
    </div>
  {/if}
</div>

<style>
  h4 { margin: 6px 0 0; font-size: 13px; }
  .g3 { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; }
</style>
