<script lang="ts">
  import { api, type Row } from "../api";
  import { app, run, bump, setSetting } from "../state.svelte";
  import { upd, checkUpdates, download, installAndRestart, startAutoCheck } from "../updater.svelte";
  import { prefs, setPref, chime, desktopNotify } from "../prefs.svelte";
  import { agent } from "../agent.svelte";
  import { pickImage, removeImage } from "../images";
  import { bytes, dateTime, date } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Avatar from "../components/Avatar.svelte";
  import DiscordSettings from "../components/DiscordSettings.svelte";
  import ServerSettings from "../components/ServerSettings.svelte";
  import AiProvider from "../components/AiProvider.svelte";
  import Team from "../components/settings/Team.svelte";
  import Categories from "../components/settings/Categories.svelte";
  import Data from "../components/settings/Data.svelte";

  // Nombres de pestañas que usan el buscador y los indicadores.
  const ALIAS: Record<string, string> = { general: "profile", schedule: "profile", ai: "integrations", updates: "app", data: "app", categories: "app" };
  const SECTIONS: [string, string, string, string][] = [
    ["profile", "Mi perfil", "user", "Quién eres y tu cuenta"],
    ["look", "Apariencia", "palette", "Tema, color y movimiento"],
    ["alerts", "Notificaciones", "bell", "Qué avisa y cómo suena"],
    ["integrations", "Integraciones", "link", "Discord, Gemini y servidor"],
    ["app", "Aplicación", "settings", "Versión y preferencias"],
  ];
  const wanted = app.pageArgs.tab ?? "profile";
  let tab = $state<string>(ALIAS[wanted] ?? wanted);
  $effect(() => {
    const t = app.pageArgs.tab;
    if (t) tab = ALIAS[t] ?? t;
  });

  let members: Row[] = $state([]);
  let remote: any = $state(null);
  let ai: any = $state(null);
  let discord: any = $state(null);
  let releases: Row[] = $state([]);
  let relError = $state("");
  let openLog = $state(false);
  let current = $state("");
  let next = $state("");
  let again = $state("");

  $effect(() => {
    app.version;
    api.list("members", { limit: 50 }).then((p) => (members = p.rows));
    api.call("remote_info").then((r) => (remote = r)).catch(() => (remote = null));
  });
  $effect(() => {
    app.version;
    if (tab !== "integrations") return;
    api.call("ai_quota").then((r) => (ai = r)).catch(() => {});
    api.call("discord_status").then((r) => (discord = r)).catch(() => {});
  });
  $effect(() => {
    if (openLog && !releases.length && !relError) api.call("releases_history").then((r) => (releases = r)).catch((e) => (relError = String(e)));
  });

  // «Soy»: lo recuerda este equipo; por defecto, la cuenta del servidor o el titular.
  const me = $derived(
    members.find((m) => m.id === prefs.me) ?? members.find((m) => m.name.toLowerCase() === remote?.username?.toLowerCase()) ?? members.find((m) => m.is_owner) ?? members[0],
  );
  const set = (k: string, v: unknown, msg = "Ajuste guardado") => run(setSetting(k, v), msg);
  async function saveMember(data: Row) {
    if (!me) return;
    if ((await run(api.save("members", { id: me.id, ...data }), "Perfil guardado")) !== undefined) bump();
  }
  async function changePassword() {
    if (next !== again) return;
    if ((await run(api.call("remote_password", { current, password: next }), "Contraseña cambiada")) !== undefined) current = next = again = "";
  }
  const ACCENTS: [string, string, string][] = [["blue", "Azul", "#2f6bff"], ["sky", "Cielo", "#0a7cc4"], ["indigo", "Índigo", "#5553e6"], ["violet", "Violeta", "#7c4ddb"], ["teal", "Turquesa", "#087f79"]];
  const ALERTS: [keyof typeof prefs, string, string][] = [
    ["n_new", "Nuevas comisiones", "Cuando aparece un encargo que no habías visto."],
    ["n_message", "Mensajes de clientes", "Cuando un cliente espera vuestra respuesta en Discord."],
    ["n_due", "Entregas próximas", "Antes de la fecha de entrega, con la antelación que elijas."],
    ["n_late", "Tareas atrasadas", "Una vez al día por cada entrega que ya pasó."],
    ["n_reminder", "Recordatorios", "Los que creáis en el Calendario o pide el agente."],
  ];
  const SHORTCUTS: [string, string][] = [["Ctrl K", "Buscar y ejecutar acciones"], ["Ctrl N", "Nueva comisión"], ["Ctrl B", "Contraer la barra lateral"], ["Alt 1, 2, 3", "Resumen, Calendario, Calculadora"], ["Esc", "Cerrar el panel"]];
  const BOT: Record<string, string> = { connected: "Conectado", connecting: "Conectando", reconnecting: "Reconectando", error: "Con error", off: "Apagado", restarting: "Reiniciando" };
</script>

<header class="head"><h1>Configuración</h1></header>

<div class="set">
  <nav class="snav" aria-label="Secciones de configuración">
    {#each SECTIONS as [k, l, i, d]}
      <button class:on={tab === k} aria-current={tab === k ? "page" : undefined} onclick={() => (tab = k)}>
        <Icon name={i} size={18} />
        <span class="tx"><span>{l}</span><span class="d">{d}</span></span>
        {#if k === "app" && upd.available}<span class="chip blue">Nueva</span>{/if}
      </button>
    {/each}
  </nav>

  {#key tab}
    <div class="sbody fade-in">
      {#if tab === "profile"}
        {#if me}
          <section class="panel-s">
            <div class="who">
              <button class="photo" onclick={() => pickImage("member", me.id)} title="Cambiar foto" aria-label="Cambiar foto de perfil">
                <Avatar id={me.id} name={me.name} color={me.color} version={String(app.version + 1)} size={84} />
                <span class="cam"><Icon name="camera" size={15} /></span>
              </button>
              <div class="col grow">
                <label class="field"><span>Tu nombre</span><input class="input" value={me.name} onchange={(e) => e.currentTarget.value.trim() && saveMember({ name: e.currentTarget.value.trim() })} /></label>
                <button class="lnk" onclick={() => removeImage("member", me.id)}>Quitar foto</button>
              </div>
            </div>
            <div class="opt">
              <div class="what"><b>Quién usa este equipo</b><span>Elige tu perfil; cada computadora recuerda el suyo.</span></div>
              <select class="select" style="width: 200px" value={me.id} onchange={(e) => setPref("me", Number(e.currentTarget.value))}>{#each members as m (m.id)}<option value={m.id}>{m.name}</option>{/each}</select>
            </div>
            <div class="opt">
              <div class="what"><b>Tu color</b><span>Te identifica en tarjetas y calendario.</span></div>
              <input type="color" class="sw" value={me.color ?? "#2f6bff"} onchange={(e) => saveMember({ color: e.currentTarget.value })} aria-label="Tu color" />
            </div>
          </section>
        {/if}
        <section class="panel-s">
          <h2>Cuenta</h2>
          {#if remote?.mode === "remote"}
            <div class="opt"><div class="what"><b>{remote.username}</b><span>Sesión iniciada en {remote.url}</span></div></div>
            <details class="inline">
              <summary class="btn sm">Cambiar contraseña</summary>
              <form class="col pass" onsubmit={(e) => { e.preventDefault(); changePassword(); }}>
                <label class="field"><span>Contraseña actual</span><input class="input" type="password" autocomplete="current-password" bind:value={current} /></label>
                <label class="field"><span>Contraseña nueva (10 caracteres o más)</span><input class="input" type="password" autocomplete="new-password" bind:value={next} /></label>
                <label class="field"><span>Repite la nueva</span><input class="input" type="password" autocomplete="new-password" bind:value={again} /></label>
                {#if again && next !== again}<span class="small warn">Las contraseñas no coinciden.</span>{/if}
                <div><button class="btn primary" disabled={!current || next.length < 10 || next !== again}>Guardar contraseña</button></div>
              </form>
            </details>
          {:else}
            <div class="opt"><div class="what"><b>Modo local</b><span>Los datos viven en este equipo y no hay cuenta. Para compartirlos, conecta el servidor en Integraciones.</span></div>
              <button class="btn sm" onclick={() => (tab = "integrations")}>Conectar</button></div>
          {/if}
          <div class="opt">
            <div class="what"><b>Nombre del estudio</b><span>Aparece en el saludo y en las cotizaciones.</span></div>
            <input class="input" style="width: 240px" value={app.settings.owner_name} onchange={(e) => set("owner_name", e.currentTarget.value)} aria-label="Nombre del estudio" />
          </div>
        </section>
        <details class="adv"><summary>Equipo, horarios y disponibilidad</summary><div class="in"><Team /></div></details>

      {:else if tab === "look"}
        <section class="panel-s">
          <div class="opt">
            <div class="what"><b>Tema</b><span>Oscuro usa negro puro, ideal para pantallas OLED.</span></div>
            <div class="seg">{#each [["dark", "Oscuro"], ["light", "Claro"], ["system", "Sistema"]] as [k, l]}<button class:on={app.settings.theme === k} onclick={() => set("theme", k)}>{l}</button>{/each}</div>
          </div>
          <div class="opt">
            <div class="what"><b>Color de acento</b></div>
            <div class="row">{#each ACCENTS as [k, l, hex]}<button class="accent" class:on={prefs.accent === k} style="--c: {hex}" title={l} aria-label={l} aria-pressed={prefs.accent === k} onclick={() => setPref("accent", k)}></button>{/each}</div>
          </div>
          <div class="opt">
            <div class="what"><b>Tamaño de interfaz</b><span>Se suma al escalado de Windows.</span></div>
            <div class="row range"><input class="slider" type="range" min="80" max="130" step="5" value={prefs.scale} aria-label="Tamaño de interfaz" onchange={(e) => setPref("scale", Number(e.currentTarget.value))} /><span class="num">{prefs.scale} %</span></div>
          </div>
        </section>
        <section class="panel-s">
          <div class="opt"><div class="what"><b>Animaciones</b><span>Transiciones al cambiar de sección, filtrar o abrir paneles.</span></div>
            <input type="checkbox" class="toggle" aria-label="Animaciones" checked={prefs.animations} onchange={(e) => setPref("animations", e.currentTarget.checked)} /></div>
          <div class="opt"><div class="what"><b>Movimiento reducido</b><span>Conserva los fundidos y quita desplazamientos y escalas.</span></div>
            <input type="checkbox" class="toggle" aria-label="Movimiento reducido" disabled={!prefs.animations} checked={prefs.reduced} onchange={(e) => setPref("reduced", e.currentTarget.checked)} /></div>
        </section>

      {:else if tab === "alerts"}
        <section class="panel-s">
          <div class="opt"><div class="what"><b>Notificaciones de escritorio</b><span>Avisos de Windows mientras la aplicación está abierta.</span></div>
            <input type="checkbox" class="toggle" aria-label="Notificaciones de escritorio" checked={app.settings.notify} onchange={(e) => set("notify", e.currentTarget.checked)} /></div>
          <div class="opt"><div class="what"><b>Efectos de sonido</b><span>Un aviso breve cuando llega algo nuevo.</span></div>
            <input type="checkbox" class="toggle" aria-label="Efectos de sonido" checked={prefs.sound} onchange={(e) => { setPref("sound", e.currentTarget.checked); if (prefs.sound) chime(); }} /></div>
          <div class="opt"><div class="what"><b>Volumen</b></div>
            <div class="row range"><input class="slider" type="range" min="0" max="100" step="5" aria-label="Volumen" disabled={!prefs.sound} value={prefs.volume} onchange={(e) => { setPref("volume", Number(e.currentTarget.value)); chime(); }} /><span class="num">{prefs.volume} %</span></div></div>
          <div class="opt"><div class="what"><b>Probar</b></div><button class="btn sm" onclick={() => { desktopNotify("MisterCommissions", "Así se verá un aviso."); if (prefs.sound) chime(); }}>Enviar aviso de prueba</button></div>
        </section>
        <section class="panel-s">
          <h2>Qué avisa</h2>
          {#each ALERTS as [k, l, d]}
            <div class="opt"><div class="what"><b>{l}</b><span>{d}</span></div>
              <input type="checkbox" class="toggle" aria-label={l} checked={!!prefs[k]} onchange={(e) => setPref(k, e.currentTarget.checked as never)} /></div>
          {/each}
          <div class="opt"><div class="what"><b>Antelación de las entregas</b></div>
            <select class="select" style="width: 160px" value={String(app.settings.reminder_hours)} onchange={(e) => set("reminder_hours", Number(e.currentTarget.value))}>
              {#each [[24, "1 día antes"], [48, "2 días antes"], [72, "3 días antes"], [168, "1 semana antes"]] as [v, l]}<option value={String(v)}>{l}</option>{/each}
              {#if ![24, 48, 72, 168].includes(Number(app.settings.reminder_hours))}<option value={String(app.settings.reminder_hours)}>{app.settings.reminder_hours} horas</option>{/if}
            </select></div>
        </section>

      {:else if tab === "integrations"}
        <div class="tiles">
          <div><span class="muted small">Discord</span><b>{BOT[discord?.bot?.state] ?? "Apagado"}</b><span class="muted tiny">{discord ? `${discord.open} ${discord.open === 1 ? "ticket abierto" : "tickets abiertos"}` : ""}</span></div>
          <div><span class="muted small">Gemini</span><b>{!ai || ai.status === "unavailable" ? "Sin configurar" : ai.status === "paused" ? "En pausa" : ai.status === "exhausted" ? "Sin cuota hoy" : "Disponible"}</b><span class="muted tiny">{ai?.status === "ok" ? `${ai.remaining} solicitudes hoy` : ""}</span></div>
          <div><span class="muted small">Sincronización</span><b>{remote?.mode === "remote" ? "Servidor del equipo" : "Solo este equipo"}</b><span class="muted tiny">{remote?.last_sync ? `Última ${dateTime(remote.last_sync)}` : ""}</span></div>
        </div>
        <details class="adv" open={wanted === "integrations" && remote?.mode !== "remote"}><summary>Servidor del equipo</summary><div class="in"><ServerSettings /></div></details>
        <details class="adv"><summary>Discord</summary><div class="in"><DiscordSettings /></div></details>
        <details class="adv" open={wanted === "ai"}>
          <summary>Gemini y agente{#if agent.status && !agent.status.has_key}<span class="chip amber">Falta la clave</span>{/if}</summary>
          <div class="in">
            <AiProvider />
            <div class="opt"><div class="what"><b>Autonomía del agente</b><span>Cancelar, cambiar precios o fechas prometidas siempre espera vuestra aprobación.</span></div>
              <select class="select" style="width: 220px" value={app.settings.autonomy} onchange={(e) => set("autonomy", e.currentTarget.value)}>
                <option value="automatic">Automático (recomendado)</option><option value="supervised">Aprobar el plan completo</option><option value="assisted">Confirmar cada acción</option></select></div>
            <div class="opt"><div class="what"><b>Resumen diario redactado</b><span>Solo consume cuota si cambiaron los datos.</span></div>
              <input type="checkbox" class="toggle" aria-label="Resumen diario redactado" checked={app.settings.agent_daily_summary} onchange={(e) => set("agent_daily_summary", e.currentTarget.checked)} /></div>
          </div>
        </details>
        <details class="adv"><summary>VGen, Gmail y Google Calendar</summary><div class="in"><p class="small muted">VGen no ofrece una API pública autorizada, y Gmail y Google Calendar requieren una app OAuth propia. Mientras tanto, pega solicitudes en la bandeja de entrada y exporta el calendario en ICS desde Calendario.</p></div></details>

      {:else}
        <section class="panel-s">
          <div class="opt">
            <div class="what"><b>MisterCommissions {app.info?.version}</b>
              <span>{upd.available ? `La versión ${upd.available.version} está disponible.` : upd.upToDate ? "Tienes la versión más reciente." : upd.lastCheck ? `Última comprobación: ${dateTime(upd.lastCheck)}` : "Aún no se ha buscado."}</span></div>
            {#if upd.available}<button class="btn primary" disabled={upd.downloading} onclick={upd.downloaded ? installAndRestart : download}>{upd.downloaded ? "Reiniciar y actualizar" : upd.downloading ? "Descargando" : "Descargar"}</button>
            {:else}<button class="btn" disabled={upd.checking} onclick={() => checkUpdates(true)}><Icon name="refresh" size={14} />{upd.checking ? "Buscando" : "Buscar actualizaciones"}</button>{/if}
          </div>
          {#if upd.error}<div class="alert red small">{upd.error}</div>{/if}
          {#if upd.downloading}<div class="progress"><i style="width: {upd.total ? (upd.received / upd.total) * 100 : 5}%"></i></div><span class="tiny muted">{bytes(upd.received)}{upd.total ? ` de ${bytes(upd.total)}` : ""}</span>{/if}
          {#if upd.available?.notes}<p class="small pre">{upd.available.notes.replace(/^#+ .*$/gm, "").trim()}</p>{/if}
          <div class="opt"><div class="what"><b>Buscar automáticamente</b><span>Al abrir y cada 6 horas.</span></div>
            <input type="checkbox" class="toggle" aria-label="Buscar actualizaciones automáticamente" checked={app.settings.update_auto_check} onchange={async (e) => { await set("update_auto_check", e.currentTarget.checked); startAutoCheck(); }} /></div>
          <div class="opt"><div class="what"><b>Descargar automáticamente</b><span>La instalación siempre espera a que reinicies.</span></div>
            <input type="checkbox" class="toggle" aria-label="Descargar actualizaciones automáticamente" checked={app.settings.update_auto_download} onchange={(e) => set("update_auto_download", e.currentTarget.checked)} /></div>
        </section>
        <section class="panel-s">
          <h2>Preferencias generales</h2>
          <div class="opt"><div class="what"><b>Moneda de visualización</b></div>
            <select class="select" style="width: 120px" value={app.settings.display_currency} onchange={(e) => set("display_currency", e.currentTarget.value)}><option>MXN</option><option>USD</option></select></div>
          <div class="opt"><div class="what"><b>Moneda de comisiones nuevas</b></div>
            <select class="select" style="width: 120px" value={app.settings.default_currency} onchange={(e) => set("default_currency", e.currentTarget.value)}><option>USD</option><option>MXN</option></select></div>
        </section>
        <section class="panel-s">
          <h2>Atajos de teclado</h2>
          {#each SHORTCUTS as [k, l]}<div class="opt"><div class="what">{l}</div><span class="kbd">{k}</span></div>{/each}
        </section>
        <details class="adv"><summary>Cotizaciones</summary><div class="in"><label class="field"><span>Pie de cotizaciones: datos de pago, redes y términos</span><textarea class="input" rows="3" value={app.settings.quote_footer} onchange={(e) => set("quote_footer", e.currentTarget.value)}></textarea></label></div></details>
        <details class="adv"><summary>Tipos de comisión y plantillas</summary><div class="in"><Categories /></div></details>
        <details class="adv"><summary>Datos, copias y exportación</summary><div class="in"><Data /></div></details>
        <details class="adv" ontoggle={(e) => (openLog = e.currentTarget.open)}>
          <summary>Historial de cambios</summary>
          <div class="in">
            {#if relError}<p class="small muted">{relError}</p>{/if}
            {#each releases as r}<div class="rel"><b>{r.version}</b> <span class="tiny muted">{r.date ? date(r.date.slice(0, 10)) : ""}</span>{#if r.notes}<div class="pre small">{r.notes.replace(/^#+ .*$/gm, "").trim()}</div>{/if}</div>
            {:else}{#if !relError}<p class="small muted">Cargando</p>{/if}{/each}
          </div>
        </details>
      {/if}
    </div>
  {/key}
</div>

<style>
  .head { margin-bottom: 18px; }
  .set { display: grid; grid-template-columns: 248px minmax(0, 1fr); gap: 24px; align-items: start; }
  .snav { display: flex; flex-direction: column; gap: 4px; position: sticky; top: 0; min-width: 0; }
  .snav button { display: flex; align-items: center; gap: 12px; min-height: 52px; padding: 8px 12px; border: 0; border-radius: 12px; background: transparent; color: var(--text-2); cursor: pointer; text-align: left; transition: background-color 0.16s var(--ease), color 0.16s var(--ease); }
  .snav button:hover { background: var(--hover); }
  .snav button.on { background: var(--surface-2); color: var(--text); }
  .snav button.on :global(svg) { color: var(--blue-2); }
  .tx { display: flex; flex-direction: column; flex: 1; min-width: 0; }
  .tx > span:first-child { font-weight: 600; }
  .d { font-size: 12px; color: var(--muted); }
  .sbody { min-width: 0; max-width: 780px; }
  .who { display: flex; align-items: center; gap: 20px; padding: 16px 0; }
  .photo { position: relative; padding: 0; border: 0; background: none; cursor: pointer; border-radius: 50%; flex: none; }
  .cam { position: absolute; right: -2px; bottom: -2px; display: grid; place-items: center; width: 30px; height: 30px; border-radius: 50%; background: var(--elevated); border: 1px solid var(--line-strong); }
  .lnk { align-self: flex-start; border: 0; background: none; padding: 0; color: var(--muted); font-size: 12.5px; cursor: pointer; }
  .lnk:hover { color: var(--text); }
  .sw { width: 40px; height: 32px; padding: 0; border: 1px solid var(--line-strong); border-radius: 9px; background: none; cursor: pointer; }
  .inline { padding: 4px 0 12px; }
  .inline summary { list-style: none; }
  .pass { max-width: 360px; padding-top: 12px; gap: 10px; }
  .warn { color: var(--amber); }
  .accent { width: 30px; height: 30px; border-radius: 50%; border: 3px solid var(--surface); background: var(--c); cursor: pointer; box-shadow: 0 0 0 1px var(--line-strong); transition: box-shadow 0.15s var(--ease), transform 0.1s var(--ease); }
  .accent.on { box-shadow: 0 0 0 2px var(--text); }
  .accent:active { transform: scale(0.92); }
  .range { width: 240px; }
  .range .num { width: 48px; text-align: right; }
  .tiles { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; margin-bottom: 16px; }
  .tiles div { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 14px 16px; border-radius: var(--radius); border: 1px solid var(--line); background: var(--surface); }
  .tiles b { font-family: var(--display); font-size: 18px; font-weight: 600; }
  .pre { white-space: pre-wrap; }
  .rel { padding: 8px 0; border-bottom: 1px solid var(--line); }
  @media (max-width: 1040px) {
    .set { grid-template-columns: minmax(0, 1fr); }
    .snav { flex-direction: row; flex-wrap: wrap; position: static; }
    .snav button { min-height: 38px; }
    .d { display: none; }
    .opt { flex-wrap: wrap; }
  }
</style>
