<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { app, run, bump, setSetting, toast } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import ListInput from "./ListInput.svelte";

  let st: any = $state(null);
  let token = $state("");
  let check: any = $state(null);
  let layout: any = $state(null);
  let busy = $state(false);
  const s = app.settings;
  let cats = $state<string[]>([...(s.discord_categories ?? [])]);
  let chans = $state<string[]>([...(s.discord_channels ?? [])]);
  let roles = $state<string[]>([...(s.discord_team_roles ?? [])]);
  const STATUSES: [string, string][] = (app.schema?.entities.find((e: any) => e.name === "commissions")?.cols.find((c: any) => c.name === "status")?.options ?? []).map((o: any) => [o[0] ?? o.value, o[1] ?? o.label]);
  type SRule = { emoji: string; status: string };
  let smap = $state<{ rules: SRule[]; default: string }>({ rules: [...(s.discord_status_map?.rules ?? [])], default: s.discord_status_map?.default ?? "queued" });
  async function saveMap() {
    const rules = smap.rules.filter((r) => r.emoji.trim()).map((r) => ({ emoji: r.emoji.trim(), status: r.status }));
    await run(setSetting("discord_status_map", { rules, default: smap.default }), "Equivalencias guardadas; se aplican a los próximos cambios de nombre");
  }
  let rules = $state({ include: [], exclude: [], closed: [], bots: [], ...(s.discord_rules ?? {}) } as Record<string, string[]>);

  async function refresh() {
    st = await api.call("discord_status").catch(() => null);
  }
  $effect(() => {
    app.version;
    refresh();
    const t = setInterval(refresh, 5000);
    return () => clearInterval(t);
  });

  async function saveToken() {
    if ((await run(api.call("discord_set_token", { token }), "Token guardado en el almacén seguro del sistema")) !== undefined) {
      token = "";
      await doCheck();
    }
  }
  async function doCheck() {
    busy = true;
    check = await run(api.call("discord_check"));
    busy = false;
    if (check && !check.message_content_intent) toast("Activa «Message Content Intent» en el Developer Portal › Bot; sin él los mensajes llegan vacíos.", "error");
    if (check && s.discord_guild) loadLayout();
  }
  async function loadLayout() {
    if (!app.settings.discord_guild) return;
    busy = true;
    layout = await run(api.call("discord_layout", { guild: app.settings.discord_guild }));
    busy = false;
  }
  const toggle = (arr: string[], id: string) => (arr.includes(id) ? arr.filter((x) => x !== id) : [...arr, id]);
  async function saveScope() {
    await run(setSetting("discord_categories", cats));
    await run(setSetting("discord_channels", chans));
    await run(setSetting("discord_team_roles", roles));
    await run(setSetting("discord_rules", rules), "Detección de tickets guardada");
  }
  async function importOld() {
    if (!(await ask("Se leerá el historial de todos los tickets de las categorías y canales elegidos (incluidos hilos archivados). Los lotes pasan por la IA respetando el límite diario. ¿Continuar?", { title: "Importar tickets anteriores" }))) return;
    await run(api.call("discord_import"), "Importación iniciada; verás el progreso aquí.");
    refresh();
  }
  const STATE: Record<string, [string, string]> = {
    connected: ["Conectado", "green"], connecting: ["Conectando…", "blue"], reconnecting: ["Reconectando…", "amber"], restarting: ["Reiniciando…", "blue"],
    error: ["Error", "red"], off: ["Detenido", ""],
  };
</script>

<div class="card col">
  <div class="row between">
    <h3 style="margin: 0">Integración con Discord</h3>
    {#if st}<span class="chip {STATE[st.bot.state]?.[1] ?? ''}">{STATE[st.bot.state]?.[0] ?? (st.bot.state || "Detenido")}{st.bot.user ? ` · ${st.bot.user}` : ""}{st.bot.guild_name ? ` · ${st.bot.guild_name}` : ""}</span>{/if}
  </div>
  <p class="small muted" style="margin: 0">Bot oficial (Gateway en tiempo real) que detecta los tickets, guarda la conversación de forma incremental y deja que el agente cree y actualice clientes, comisiones, tareas y calendario. Nunca responde a los clientes salvo el aviso de IA. Guía paso a paso: <button class="lnk" onclick={() => run(api.call("open_url", { url: "https://github.com/mrhyunfx/MisterCommissions/blob/main/docs/DISCORD.md" }))}>docs/DISCORD.md</button>.</p>
  {#if st?.bot.error}<div class="alert red small"><Icon name="alert" />{st.bot.error}</div>{/if}
  {#if st?.bot.progress}<div class="alert blue small"><Icon name="refresh" />{st.bot.progress}</div>{/if}
  {#if app.info?.remote}<div class="alert blue small"><Icon name="link" />Conectado al servidor del equipo: el bot corre allí. El token se configura en el servidor (variable DISCORD_BOT_TOKEN).</div>{/if}

  {#if !app.info?.remote}
  <h4>1. Token del bot</h4>
  {#if st?.has_token}<div class="row"><span class="chip green"><Icon name="shield" size={12} />Token guardado en el almacén de credenciales</span>
    <button class="btn sm" disabled={busy} onclick={doCheck}><Icon name="refresh" size={13} />Comprobar conexión</button>
    <button class="btn sm danger" onclick={async () => { await run(api.call("discord_clear_token"), "Token eliminado"); check = null; refresh(); }}>Eliminar</button></div>{/if}
  <div class="row"><input class="input" type="password" autocomplete="off" placeholder="Token del bot (Developer Portal › Bot › Reset Token)" bind:value={token} /><button class="btn primary" disabled={token.trim().length < 20} onclick={saveToken}>Guardar</button></div>
  {#if check}
    <div class="small">Bot <b>{check.user}</b> · {check.guilds.length} servidor(es) · Message Content: {#if check.message_content_intent}<span class="chip green">activo</span>{:else}<span class="chip red">desactivado</span>{/if}
      <button class="btn sm ghost" onclick={() => run(api.call("open_url", { url: check.invite }))}><Icon name="link" size={13} />Invitar al servidor</button></div>
  {/if}
  {/if}

  <h4>2. Servidor y canales</h4>
  <div class="row wrap">
    <select class="select" style="max-width: 280px" value={app.settings.discord_guild} onchange={async (e) => { await run(setSetting("discord_guild", e.currentTarget.value)); loadLayout(); }}>
      <option value="">— Elige el servidor —</option>
      {#each check?.guilds ?? [] as g}<option value={g.id}>{g.name}</option>{/each}
      {#if app.settings.discord_guild && !check}<option value={app.settings.discord_guild}>{app.settings.discord_guild}</option>{/if}
    </select>
    {#if app.info?.remote && !check}<button class="btn" onclick={doCheck}>Leer servidores del bot</button>{/if}
    <button class="btn" disabled={busy || !app.settings.discord_guild || !st?.has_token} onclick={loadLayout}><Icon name="search" size={13} />Detectar categorías y canales</button>
  </div>
  {#if layout}
    <div class="grid3">
      <div><b class="small">Categorías de tickets</b>{#each layout.categories as c}<label class="check"><input type="checkbox" checked={cats.includes(c.id)} onchange={() => (cats = toggle(cats, c.id))} />{c.name}</label>{/each}</div>
      <div><b class="small">Canales específicos (y sus hilos)</b><div class="scroll">{#each layout.channels as c}<label class="check"><input type="checkbox" checked={chans.includes(c.id)} onchange={() => (chans = toggle(chans, c.id))} />#{c.name}</label>{/each}</div></div>
      <div><b class="small">Roles del equipo</b>{#each layout.roles as r}<label class="check"><input type="checkbox" checked={roles.includes(r.id)} onchange={() => (roles = toggle(roles, r.id))} />{r.name}</label>{/each}</div>
    </div>
    <label class="field" style="max-width: 360px"><span>Canal administrativo privado (resúmenes, alertas, comisiones nuevas)</span>
      <select class="select" value={app.settings.discord_admin_channel} onchange={(e) => run(setSetting("discord_admin_channel", e.currentTarget.value), "Canal administrativo guardado")}>
        <option value="">— Ninguno —</option>{#each layout.channels as c}<option value={c.id}>#{c.name}</option>{/each}</select></label>
  {:else if cats.length || chans.length}
    <p class="tiny muted" style="margin: 0">Elegidos: {cats.length} categoría(s), {chans.length} canal(es), {roles.length} rol(es) del equipo. Pulsa «Detectar» para cambiarlos.</p>
  {/if}

  <details>
    <summary class="small"><b>Reglas de detección personalizadas</b></summary>
    <p class="tiny muted">Patrones con <span class="mono">*</span>. Si «incluir» está vacío, todo canal de las categorías elegidas es un ticket. Los mensajes iniciales con embed/formulario de un bot de tickets también lo confirman.</p>
    <label class="field"><span>Incluir nombres</span><ListInput bind:value={rules.include} placeholder="ticket-* y Enter" /></label>
    <label class="field"><span>Excluir nombres</span><ListInput bind:value={rules.exclude} placeholder="transcript* y Enter" /></label>
    <label class="field"><span>Nombre de ticket cerrado</span><ListInput bind:value={rules.closed} placeholder="closed-* y Enter" /></label>
    <label class="field"><span>IDs de bots de tickets (vacío = cualquier bot)</span><ListInput bind:value={rules.bots} placeholder="ID del bot y Enter" /></label>
  </details>
  <div class="row"><button class="btn primary" onclick={saveScope}>Guardar detección y roles</button></div>

  <h4>Estado de la comisión según el nombre del canal</h4>
  <p class="tiny muted" style="margin: 0">Cuando el equipo añade un emoji al nombre del canal (en tiempo real), la comisión cambia de estado sin gastar IA y sin duplicarse. Las finalizadas se importan como historial y no generan alertas de falta de respuesta; las activas se analizan para generar y asignar sus tareas.</p>
  {#each smap.rules as r, i}
    <div class="row">
      <input class="input" style="max-width: 80px; text-align: center; font-size: 16px" maxlength="8" bind:value={r.emoji} />
      <span class="muted">→</span>
      <select class="select" style="max-width: 240px" bind:value={r.status}>{#each STATUSES as [k, l]}<option value={k}>{l}</option>{/each}</select>
      <button class="icon-btn danger" title="Quitar" onclick={() => (smap.rules = smap.rules.filter((_: SRule, j: number) => j !== i))}><Icon name="trash" size={13} /></button>
    </div>
  {/each}
  <div class="row wrap">
    <button class="btn sm" onclick={() => (smap.rules = [...smap.rules, { emoji: "", status: "in_progress" }])}><Icon name="plus" size={13} />Añadir emoji</button>
    <label class="row small" style="gap: 6px">Sin emoji →
      <select class="select sm" style="max-width: 220px" bind:value={smap.default}><option value="">No cambiar el estado</option>{#each STATUSES as [k, l]}<option value={k}>{l}</option>{/each}</select></label>
    <button class="btn primary sm" onclick={saveMap}>Guardar equivalencias</button>
  </div>

  <h4>3. Procesamiento y consumo</h4>
  <div class="row wrap">
    <label class="field" style="max-width: 190px"><span>Agrupar mensajes (min)</span><input class="input num" value={app.settings.discord_debounce_min} onchange={(e) => run(setSetting("discord_debounce_min", Number(e.currentTarget.value)))} /></label>
    <label class="field" style="max-width: 190px"><span>Espera máxima (min)</span><input class="input num" value={app.settings.discord_max_wait_min ?? 10} onchange={(e) => run(setSetting("discord_max_wait_min", Number(e.currentTarget.value)))} /></label>
    <label class="field" style="max-width: 190px"><span>Hora del resumen diario</span><input class="input num" value={app.settings.discord_daily_hour} onchange={(e) => run(setSetting("discord_daily_hour", Math.round(Number(e.currentTarget.value))))} /></label>
    <label class="field" style="max-width: 210px"><span>Alerta sin respuesta tras (h)</span><input class="input num" value={app.settings.discord_unanswered_hours} onchange={(e) => run(setSetting("discord_unanswered_hours", Number(e.currentTarget.value)))} /></label>
  </div>
  <label class="check"><input type="checkbox" class="toggle" checked={app.settings.discord_ai_notice} onchange={(e) => run(setSetting("discord_ai_notice", e.currentTarget.checked))} />Avisar en cada ticket (una vez) que los mensajes relevantes pueden procesarse con IA</label>
  <textarea class="input" rows="2" value={app.settings.discord_notice_text} onchange={(e) => run(setSetting("discord_notice_text", e.currentTarget.value), "Aviso guardado")}></textarea>

  <h4>4. Activar</h4>
  <div class="row wrap">
    <label class="check"><input type="checkbox" class="toggle" checked={app.settings.discord_enabled} onchange={(e) => run(setSetting("discord_enabled", e.currentTarget.checked))} />Sincronización automática</label>
    <button class="btn" disabled={!st?.running} onclick={importOld}><Icon name="download" size={13} />Importar tickets anteriores</button>
    <button class="btn" disabled={!st?.running} onclick={() => run(api.call("discord_sync", { ticketId: null }), "Sincronización solicitada")}><Icon name="refresh" size={13} />Sincronizar ahora</button>
  </div>
  {#if st}<p class="tiny muted" style="margin: 0">{st.tickets} tickets · {st.open} abiertos · {st.queued} con mensajes en cola · {st.runs_today} lotes de IA hoy. Leer Discord no gasta tokens: GLM solo recibe lotes de mensajes nuevos y relevantes.</p>{/if}
  {#if st?.bot.log?.length}
    <details><summary class="small">Registro de conexión y errores</summary><pre class="log">{st.bot.log.join("\n")}</pre></details>
  {/if}
</div>

<style>
  h4 { margin: 8px 0 0; font-size: 13px; }
  .grid3 { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; }
  .grid3 > div { display: flex; flex-direction: column; gap: 4px; }
  .scroll { max-height: 220px; overflow: auto; display: flex; flex-direction: column; gap: 4px; }
  .log { margin: 6px 0 0; padding: 8px; border-radius: 8px; background: var(--surface-2); font: 11.5px/1.5 var(--mono, monospace); white-space: pre-wrap; max-height: 220px; overflow: auto; user-select: text; }
  details summary { cursor: pointer; }
</style>
