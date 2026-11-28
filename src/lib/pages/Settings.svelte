<script lang="ts">
  import { open as openDialog, save as saveDialog, ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../api";
  import { app, run, bump, setSetting, loadCategories, toast, entity } from "../state.svelte";
  import { upd, checkUpdates, download, installAndRestart, startAutoCheck } from "../updater.svelte";
  import { bytes, dateTime, date, money } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";
  import ListInput from "../components/ListInput.svelte";

  let tab = $state<string>(app.pageArgs.tab ?? "general");
  let backups: Row[] = $state([]);
  let ai: any = $state(null);
  let key = $state("");
  let check: any = $state(null);
  let editCat: Row | null = $state(null);
  let tpl: Row[] = $state([]);
  let releases: Row[] = $state([]);
  let relError = $state("");
  let members: Row[] = $state([]);
  let avail: Row[] = $state([]);
  let availModal = $state(false);
  let discord: any = $state(null);
  let dtoken = $state("");
  let channels = $state<string[]>([]);

  $effect(() => {
    app.version;
    if (tab === "data") api.call("backup_list").then((b) => (backups = b));
    if (tab === "ai") api.call("ai_status").then((s) => (ai = s));
    if (tab === "schedule") {
      api.list("members", { limit: 50 }).then((p) => (members = p.rows.map((m) => ({ ...m, weekday_hours: [...(m.weekday_hours ?? [0, 0, 0, 0, 0, 0, 0])] }))));
      api.list("availability", { limit: 100 }).then((p) => (avail = p.rows));
    }
    if (tab === "integrations") api.call<any>("discord_status").then((d) => { discord = d; channels = [...d.channels]; });
    if (tab === "updates" && !releases.length && !relError) api.call("releases_history").then((r) => (releases = r)).catch((e) => (relError = String(e)));
  });

  async function set(k: string, v: unknown, msg = "Ajuste guardado") {
    await run(setSetting(k, v), msg);
  }
  async function saveKey() {
    if ((await run(api.call("ai_set_key", { key }), "API key guardada en el almacén seguro del sistema")) !== undefined) { key = ""; bump(); }
  }
  async function clearKey() {
    if (await ask("¿Eliminar la API key de OpenRouter del almacén de credenciales?", { title: "Eliminar API key", kind: "warning" })) {
      await run(api.call("ai_clear_key"), "API key eliminada");
      bump();
    }
  }
  async function saveMember(m: Row) {
    const weekday_hours = m.weekday_hours.map((h: any) => Math.max(0, Math.min(24, Number(h) || 0)));
    await run(api.save("members", { id: m.id, name: m.name, skills: m.skills, color: m.color, max_week_hours: m.max_week_hours || null, weekday_hours }), "Integrante guardado");
    bump();
  }
  async function addMember() {
    await run(api.save("members", { name: "Nuevo integrante", weekday_hours: [4, 4, 4, 4, 4, 0, 0], color: "#2fbf71" }));
    bump();
  }
  async function removeMember(m: Row) {
    if (await ask(`¿Quitar a «${m.name}»? Sus tareas quedarán sin asignar.`, { title: "Quitar integrante", kind: "warning" })) {
      await run(api.del("members", m.id));
      bump();
    }
  }
  async function pollDiscord() {
    const r: any = await run(api.call("discord_poll"));
    if (r) toast(r.errors.length ? r.errors.join(" · ") : `${r.added} conversación(es) nueva(s)`, r.errors.length ? "error" : "ok");
  }
  async function checkModel() {
    check = await run(api.call("ai_check"));
  }
  async function backupNow() {
    const p = await run(api.call<string>("backup_now"), "Copia de seguridad creada");
    if (p) bump();
  }
  async function restore(path?: string) {
    const p = path ?? (await openDialog({ title: "Restaurar copia", filters: [{ name: "Base de datos", extensions: ["db"] }] }));
    if (!p) return;
    if (!(await ask("Se reemplazarán los datos actuales por los de la copia. Antes se guardará automáticamente una copia del estado actual. ¿Continuar?", { title: "Restaurar copia de seguridad", kind: "warning" }))) return;
    const safety = await run(api.call<string>("backup_restore", { path: p }));
    if (safety !== undefined) { toast("Copia restaurada. Se guardó el estado anterior por si necesitas volver.", "ok"); setTimeout(() => location.reload(), 900); }
  }
  async function exportCsv(name: string) {
    const p = await saveDialog({ title: "Exportar CSV", defaultPath: `${name}.csv`, filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (p) await run(api.call("export_csv", { entity: name, path: p }), "Exportado");
  }
  async function exportJson() {
    const p = await saveDialog({ title: "Exportar todo a JSON", defaultPath: "MisterCommissions.json", filters: [{ name: "JSON", extensions: ["json"] }] });
    if (p) await run(api.call("export_json", { path: p }), "Exportación completa guardada");
  }
  function openCat(c: Row) {
    editCat = c;
    tpl = (c.template ?? []).map((t: Row) => ({ title: t.title, hours: t.hours ?? "", weight: t.weight ?? "1", subtasks: [...(t.subtasks ?? [])] }));
  }
  async function catSaved(r: Row) {
    await run(api.save("categories", { id: r.id, template: tpl.filter((t) => t.title.trim()).map((t) => ({ ...t, hours: t.hours || null, weight: t.weight || "1" })) }));
    editCat = null;
    await loadCategories();
    toast("Categoría guardada", "ok");
  }
  async function delCat(c: Row) {
    if (await ask(`¿Enviar la categoría «${c.name}» a la papelera? Las comisiones existentes la conservan.`, { title: "Eliminar categoría", kind: "warning" })) {
      await run(api.del("categories", c.id), "Categoría enviada a la papelera");
      editCat = null;
      await loadCategories();
    }
  }
  const DAYS = ["Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado", "Domingo"];
  const SECTIONS: [string, string, string][] = [["general", "General", "settings"], ["schedule", "Equipo y horarios", "users"], ["categories", "Categorías", "layers"], ["ai", "Inteligencia artificial", "sparkles"], ["integrations", "Integraciones", "link"], ["data", "Datos y copias", "archive"], ["updates", "Actualizaciones", "refresh"]];
  const EXPORTS = ["commissions", "clients", "payments", "refunds", "expenses", "time_entries", "quotes", "services", "calendar_events", "categories", "exchange_rates", "activity"];
</script>

<div class="page-head"><div><h1>Configuración</h1><p>MisterCommissions {app.info?.version}</p></div></div>

<div class="set">
  <nav class="snav">
    {#each SECTIONS as [k, l, i]}<button class:on={tab === k} onclick={() => (tab = k)}><Icon name={i} />{l}{#if k === "updates" && upd.available}<span class="chip orange">nueva</span>{/if}</button>{/each}
  </nav>

  <div class="sbody">
    {#if tab === "general"}
      <div class="card col">
        <label class="field"><span>Tu nombre o el de tu estudio (cotizaciones y saludo)</span><input class="input" value={app.settings.owner_name} onchange={(e) => set("owner_name", e.currentTarget.value)} /></label>
        <div class="grid g2">
          <label class="field"><span>Moneda de visualización</span><select class="select" value={app.settings.display_currency} onchange={(e) => set("display_currency", e.currentTarget.value)}><option>MXN</option><option>USD</option></select></label>
          <label class="field"><span>Moneda predeterminada de comisiones nuevas</span><select class="select" value={app.settings.default_currency} onchange={(e) => set("default_currency", e.currentTarget.value)}><option>USD</option><option>MXN</option></select></label>
          <label class="field"><span>Tema</span><select class="select" value={app.settings.theme} onchange={(e) => set("theme", e.currentTarget.value)}><option value="dark">Oscuro (AMOLED)</option><option value="light">Claro</option><option value="system">Según el sistema</option></select></label>
          <label class="field"><span>Avisar de entregas con antelación (horas)</span><input class="input num" value={app.settings.reminder_hours} onchange={(e) => set("reminder_hours", Number(e.currentTarget.value))} /></label>
        </div>
        <label class="check"><input type="checkbox" class="toggle" checked={app.settings.notify} onchange={(e) => set("notify", e.currentTarget.checked)} />Notificaciones nativas de entregas próximas y atrasadas</label>
        <label class="field"><span>Pie de cotizaciones (datos de pago, redes, términos generales)</span><textarea class="input" rows="3" value={app.settings.quote_footer} onchange={(e) => set("quote_footer", e.currentTarget.value)}></textarea></label>
        <div class="sep"></div>
        <div class="small muted">Atajos: <span class="kbd">Ctrl K</span> paleta de comandos · <span class="kbd">Ctrl N</span> nueva comisión · <span class="kbd">Ctrl B</span> barra lateral · <span class="kbd">Alt 1–0</span> secciones · <span class="kbd">Esc</span> cerrar panel</div>
      </div>
    {:else if tab === "schedule"}
      <p class="small muted" style="margin: 0 0 10px">El planificador reparte las tareas según las habilidades y horas de cada integrante, sin sobrecargar a nadie. Un día con 0 h es descanso; los bloqueos (universidad, compromisos) se añaden en el Calendario.</p>
      {#each members as m (m.id)}
        <div class="card col" style="margin-bottom: 10px">
          <div class="row"><input type="color" class="sw" bind:value={m.color} /><input class="input" style="max-width: 260px" bind:value={m.name} />{#if m.is_owner}<span class="chip blue">Titular</span>{/if}<span class="grow"></span>
            {#if !m.is_owner}<button class="icon-btn danger" title="Quitar integrante" onclick={() => removeMember(m)}><Icon name="trash" size={14} /></button>{/if}</div>
          <label class="field"><span>Habilidades y especialidades</span><ListInput bind:value={m.skills} placeholder="animación 2D, 3D, Minecraft, render, edición… y Enter" /></label>
          <div class="days">{#each DAYS as d, i}<label class="field"><span>{d}</span><input class="input num" inputmode="decimal" bind:value={m.weekday_hours[i]} /></label>{/each}</div>
          <div class="row"><label class="field" style="max-width: 200px"><span>Máximo por semana (h)</span><input class="input num" bind:value={m.max_week_hours} placeholder="suma de los días" /></label><span class="grow"></span>
            <button class="btn primary" onclick={() => saveMember(m)}>Guardar</button></div>
        </div>
      {/each}
      <button class="btn" onclick={addMember}><Icon name="plus" size={14} />Añadir integrante</button>
      <div class="card col" style="margin-top: 14px">
        <div class="row between"><h3 style="margin: 0">Disponibilidad temporal</h3><button class="btn sm" onclick={() => (availModal = true)}><Icon name="plus" size={13} />Añadir</button></div>
        <p class="tiny muted" style="margin: 0">Límites puntuales («esta semana solo una hora al día»). El agente también los crea cuando se lo pides.</p>
        {#each avail as a (a.id)}
          <div class="kv"><span class="small">{members.find((m) => m.id === a.member_id)?.name ?? "Todo el equipo"} · {a.start_date} → {a.end_date} · <b>{a.hours_per_day} h/día</b>{a.note ? ` · ${a.note}` : ""}</span>
            <button class="icon-btn danger" title="Quitar" onclick={async () => { await run(api.del("availability", a.id)); bump(); }}><Icon name="trash" size={13} /></button></div>
        {:else}<p class="small muted">Sin límites temporales.</p>{/each}
      </div>
      <div class="card col" style="margin-top: 14px">
        <h3 style="margin: 0">Margen de planificación</h3>
        <label class="field" style="max-width: 360px"><span>Tiempo extra reservado para render, revisiones e imprevistos (%)</span><input class="input num" value={app.settings.buffer_pct} onchange={(e) => set("buffer_pct", Number(e.currentTarget.value))} /></label>
      </div>
    {:else if tab === "categories"}
      <div class="row between" style="margin-bottom: 10px"><span class="small muted">Precio base, duración estimada, color, icono, complementos y plantilla de producción por categoría.</span>
        <button class="btn primary sm" onclick={() => openCat({ template: [] })}><Icon name="plus" size={14} />Nueva categoría</button></div>
      <div class="cats">
        {#each app.categories as c (c.id)}
          <button class="cat" onclick={() => openCat(c)}>
            <i style="background: {c.color ?? 'var(--muted)'}"><Icon name={c.icon ?? "dot"} size={14} /></i>
            <span class="col" style="gap: 0; min-width: 0"><b class="ellipsis">{c.name}</b><span class="tiny muted">{c.template.length} tareas · {c.base_price ? money(c.base_price, c.currency) : "sin precio base"}{c.est_hours ? ` · ${c.est_hours} h` : ""}</span></span>
          </button>
        {/each}
      </div>
    {:else if tab === "ai"}
      <div class="card col">
        <h3 style="margin: 0">OpenRouter</h3>
        <p class="small muted" style="margin: 0">La API key se guarda en el Administrador de credenciales de {app.info?.platform === "windows" ? "Windows" : "tu sistema"}: nunca en la base de datos, archivos de configuración, registros ni la interfaz.</p>
        {#if ai?.has_key}
          <div class="row"><span class="chip green"><Icon name="shield" size={12} />API key configurada</span><button class="btn sm danger" onclick={clearKey}>Eliminar</button></div>
        {/if}
        <div class="row"><input class="input" type="password" autocomplete="off" placeholder={ai?.has_key ? "Reemplazar API key…" : "sk-or-v1-…"} bind:value={key} /><button class="btn primary" disabled={!key.trim()} onclick={saveKey}>Guardar</button></div>
        <div class="grid g2">
          <label class="field"><span>Modelo</span><input class="input mono" value={app.settings.ai_model} onchange={(e) => set("ai_model", e.currentTarget.value.trim())} /></label>
          <label class="field"><span>Límite de gasto mensual (USD)</span><input class="input num" value={app.settings.ai_limit_usd} onchange={(e) => set("ai_limit_usd", e.currentTarget.value.trim())} /></label>
        </div>
        {#if ai}<span class="small">Este mes: <b>${ai.month_spent}</b> de ${ai.limit} · {ai.month_requests} solicitudes</span>{/if}
        <div class="row"><button class="btn" onclick={checkModel}><Icon name="check" size={14} />Validar compatibilidad del modelo</button></div>
        {#if check}
          <div class="alert {check.issues.length ? '' : 'green'} small col" style="gap: 2px; align-items: flex-start">
            <span><b>{check.model.id}</b> · structured outputs: {check.model.structured_outputs ? "sí" : "no"} · herramientas: {check.model.tools ? "sí" : "no"} · imágenes: {check.model.images ? "sí" : "no"}{check.model.context_length ? ` · contexto ${check.model.context_length.toLocaleString("es-MX")} tokens` : ""}</span>
            <span>Precio: ${(parseFloat(check.model.prompt_price) * 1e6).toFixed(3)} / M tokens de entrada · ${(parseFloat(check.model.completion_price) * 1e6).toFixed(3)} / M de salida</span>
            {#each check.issues as i}<span>{i}</span>{/each}
          </div>
        {/if}
        <div class="sep"></div>
        <h3 style="margin: 0">Agente administrador</h3>
        <div class="grid g2">
          <label class="field"><span>Nivel de autonomía</span><select class="select" value={app.settings.autonomy} onchange={(e) => set("autonomy", e.currentTarget.value)}>
            <option value="automatic">Automático (recomendado)</option><option value="supervised">Supervisado: aprueba el plan de una vez</option><option value="assisted">Asistido: confirma cada acción</option></select></label>
          <label class="check" style="align-self: end"><input type="checkbox" class="toggle" checked={app.settings.agent_daily_summary} onchange={(e) => set("agent_daily_summary", e.currentTarget.checked)} />Resumen diario redactado al abrir (solo si cambian los datos)</label>
        </div>
        <p class="tiny muted" style="margin: 0">Incluso en automático, cancelar comisiones, cambiar precios acordados o fechas prometidas espera tu aprobación. El agente no puede borrar datos, confirmar pagos, enviar mensajes, ejecutar SQL ni acceder a archivos.</p>
        <p class="tiny muted">Las solicitudes usan JSON Schema estricto (CommissionExtractionV1) con <span class="mono">provider.require_parameters</span>, respuestas limitadas, caché local de resultados idénticos y sin peticiones en segundo plano.</p>
      </div>
    {:else if tab === "integrations"}
      <div class="card col">
        <h3 style="margin: 0">Discord (bot oficial)</h3>
        <p class="small muted" style="margin: 0">Los mensajes de los canales elegidos llegan solos al Inbox y el agente los organiza. Usa un bot creado en el <button class="lnk" onclick={() => run(api.call("open_url", { url: "https://discord.com/developers/applications" }))}>Discord Developer Portal</button> con el intent <b>Message Content</b> activado, invitado a tu servidor con permiso para leer el historial. Nunca uses tu token personal.</p>
        {#if discord}
          {#if discord.has_token}<div class="row"><span class="chip green"><Icon name="shield" size={12} />Token del bot guardado</span><button class="btn sm danger" onclick={async () => { await run(api.call("discord_clear_token"), "Token eliminado"); bump(); }}>Eliminar</button></div>{/if}
          <div class="row"><input class="input" type="password" autocomplete="off" placeholder="Token del bot" bind:value={dtoken} /><button class="btn primary" disabled={!dtoken.trim()} onclick={async () => { if ((await run(api.call("discord_set_token", { token: dtoken }), "Token guardado en el almacén seguro")) !== undefined) { dtoken = ""; bump(); } }}>Guardar</button></div>
          <label class="field"><span>IDs de los canales a leer (clic derecho en el canal › Copiar ID)</span><ListInput bind:value={channels} placeholder="123456789012345678 y Enter" /></label>
          <div class="row wrap"><button class="btn" onclick={() => set("discord_channels", channels, "Canales guardados")}>Guardar canales</button>
            <label class="check"><input type="checkbox" class="toggle" checked={discord.enabled} onchange={(e) => set("discord_enabled", e.currentTarget.checked)} />Revisar cada 3 minutos mientras la app está abierta</label>
            <button class="btn" disabled={!discord.has_token} onclick={pollDiscord}><Icon name="refresh" size={13} />Revisar ahora</button></div>
          <p class="tiny muted" style="margin: 0">La primera revisión solo marca el punto de partida (no importa el historial antiguo). Leer Discord no gasta tokens; la IA solo se usa cuando llegan mensajes nuevos.</p>
        {/if}
      </div>
      <div class="card col" style="margin-top: 12px">
        <h3 style="margin: 0">VGen, Gmail y Google Calendar</h3>
        <p class="small muted" style="margin: 0">VGen no ofrece una API pública autorizada, y Gmail/Google Calendar requieren una app OAuth propia en Google Cloud. Mientras tanto, pega solicitudes y correos en el Inbox (o importa archivos .eml/.txt) y exporta tu calendario en ICS desde Calendario.</p>
      </div>
    {:else if tab === "data"}
      <div class="card col">
        <div class="row between"><h3 style="margin: 0">Copias de seguridad</h3>
          <div class="row"><button class="btn sm" onclick={() => restore()}><Icon name="upload" size={14} />Restaurar desde archivo…</button><button class="btn primary sm" onclick={backupNow}><Icon name="download" size={14} />Crear copia ahora</button></div></div>
        <p class="small muted" style="margin: 0">Se crea una copia automática al día (se conservan 30) y otra antes de cada migración o restauración. Datos en <button class="lnk mono" onclick={() => run(api.call("open_data_dir"))}>{app.info?.data_dir}</button> · {bytes(app.info?.db_size)}</p>
        <div class="blist">
          {#each backups as b (b.path)}
            <div class="kv"><span class="mono small ellipsis">{b.name}</span><span class="row small">{bytes(b.size)}<button class="btn sm" onclick={() => restore(b.path)}>Restaurar</button></span></div>
          {:else}<p class="small muted">Aún no hay copias.</p>{/each}
        </div>
      </div>
      <div class="card col" style="margin-top: 12px">
        <h3 style="margin: 0">Exportar</h3>
        <div class="row wrap">{#each EXPORTS as e}<button class="btn sm" onclick={() => exportCsv(e)}>{entity(e)?.label ?? e} · CSV</button>{/each}</div>
        <div><button class="btn" onclick={exportJson}><Icon name="download" size={14} />Exportar todo (JSON)</button></div>
        <p class="tiny muted">Las exportaciones no incluyen tu API key.</p>
      </div>
    {:else if tab === "updates"}
      <div class="card col">
        <div class="grid g3">
          <div class="kpi"><span class="label">Versión instalada</span><span class="value">{app.info?.version}</span></div>
          <div class="kpi"><span class="label">Última versión disponible</span><span class="value">{upd.available?.version ?? (upd.upToDate ? app.info?.version : "—")}</span></div>
          <div class="kpi"><span class="label">Última comprobación</span><span class="value" style="font-size: 15px">{upd.lastCheck ? dateTime(upd.lastCheck) : "nunca"}</span></div>
        </div>
        {#if upd.error}<div class="alert red small">{upd.error}</div>{/if}
        {#if upd.upToDate && !upd.available}<div class="alert green small">Tienes la versión más reciente.</div>{/if}
        {#if upd.available}
          <div class="alert blue small col" style="align-items: flex-start; gap: 4px"><b>MisterCommissions {upd.available.version}{upd.available.date ? ` · ${date(upd.available.date.slice(0, 10))}` : ""}</b>{#if upd.available.notes}<span class="pre">{upd.available.notes.replace(/^#+ .*$/gm, "").trim()}</span>{/if}</div>
        {/if}
        {#if upd.downloading || upd.downloaded}
          <div class="col" style="gap: 4px"><div class="progress"><i style="width: {upd.downloaded ? 100 : upd.total ? (upd.received / upd.total) * 100 : 5}%"></i></div>
            <span class="tiny muted">{upd.downloaded ? "Descargada y verificada (firma Ed25519)" : `${bytes(upd.received)}${upd.total ? ` de ${bytes(upd.total)}` : ""}`}</span></div>
        {/if}
        <div class="row wrap">
          <button class="btn" disabled={upd.checking} onclick={() => checkUpdates(true)}><Icon name="refresh" size={14} />{upd.checking ? "Buscando…" : "Buscar actualizaciones"}</button>
          <button class="btn" disabled={!upd.available || upd.downloading || upd.downloaded} onclick={download}><Icon name="download" size={14} />Descargar e instalar</button>
          <button class="btn primary" disabled={!upd.available} onclick={installAndRestart}><Icon name="refresh" size={14} />Reiniciar y actualizar</button>
        </div>
        <label class="check"><input type="checkbox" class="toggle" checked={app.settings.update_auto_check} onchange={async (e) => { await set("update_auto_check", e.currentTarget.checked); startAutoCheck(); }} />Buscar actualizaciones automáticamente (al iniciar y cada 6 horas)</label>
        <label class="check"><input type="checkbox" class="toggle" checked={app.settings.update_auto_download} onchange={(e) => set("update_auto_download", e.currentTarget.checked)} />Descargar actualizaciones automáticamente</label>
        <p class="tiny muted">Las actualizaciones se descargan por HTTPS desde GitHub Releases y se verifican criptográficamente antes de instalarse. Tu base de datos, adjuntos, ajustes y API key viven fuera de la carpeta de instalación y nunca se modifican al actualizar.</p>
      </div>
      <div class="card col" style="margin-top: 12px">
        <h3 style="margin: 0">Historial de cambios</h3>
        {#if relError}<p class="small muted">{relError}</p>{/if}
        {#each releases as r}
          <div class="rel"><b>{r.version}</b> <span class="tiny muted">{r.date ? date(r.date.slice(0, 10)) : ""}</span>{#if r.notes}<div class="pre small">{r.notes.replace(/^#+ .*$/gm, "").trim()}</div>{/if}</div>
        {:else}{#if !relError}<p class="small muted">Cargando…</p>{/if}{/each}
      </div>
    {/if}
  </div>
</div>

<Modal open={editCat !== null} title={editCat?.id ? `Categoría · ${editCat.name}` : "Nueva categoría"} width={760} onclose={() => (editCat = null)}>
  {#if editCat}
    <EntityForm name="categories" value={editCat} defaults={{ color: "#2f6bff", icon: "dot" }} oncancel={() => (editCat = null)} onsaved={catSaved}>
      {#snippet extra()}
        <h3>Plantilla de producción</h3>
        <p class="tiny muted" style="margin: 0 0 8px">Se aplica automáticamente al crear una comisión de esta categoría. El peso define cuánto aporta cada tarea al progreso.</p>
        {#each tpl as t, i}
          <div class="tpl">
            <input class="input" placeholder="Tarea" bind:value={t.title} />
            <input class="input num" placeholder="h" title="Duración (h)" bind:value={t.hours} />
            <input class="input num" placeholder="peso" title="Peso" bind:value={t.weight} />
            <button type="button" class="icon-btn" title="Subir" disabled={i === 0} onclick={() => { const x = [...tpl]; [x[i - 1], x[i]] = [x[i], x[i - 1]]; tpl = x; }}>↑</button>
            <button type="button" class="icon-btn danger" onclick={() => (tpl = tpl.filter((_, j) => j !== i))}><Icon name="x" size={14} /></button>
            <div class="subs"><ListInput bind:value={t.subtasks} placeholder="Subtareas (Enter para añadir)" /></div>
          </div>
        {/each}
        <button type="button" class="btn sm" onclick={() => (tpl = [...tpl, { title: "", hours: "", weight: "1", subtasks: [] }])}><Icon name="plus" size={13} />Tarea</button>
      {/snippet}
    </EntityForm>
    {#if editCat.id}<button class="btn danger sm" style="margin-top: 8px" onclick={() => delCat(editCat!)}><Icon name="trash" size={14} />Eliminar categoría</button>{/if}
  {/if}
</Modal>

<Modal bind:open={availModal} title="Disponibilidad temporal">
  <EntityForm name="availability" oncancel={() => (availModal = false)} onsaved={() => { availModal = false; bump(); }} />
</Modal>

<style>
  .sw { width: 30px; height: 30px; padding: 0; border: 1px solid var(--line-strong); border-radius: 8px; background: none; cursor: pointer; flex: none; }
  .set { display: grid; grid-template-columns: 220px minmax(0, 1fr); gap: 16px; align-items: start; }
  .snav { display: flex; flex-direction: column; gap: 2px; position: sticky; top: 0; }
  .snav button { display: flex; align-items: center; gap: 9px; height: 32px; padding: 0 10px; border: 0; border-radius: var(--radius-sm); background: transparent; color: var(--text-2); cursor: pointer; text-align: left; }
  .snav button:hover { background: var(--hover); }
  .snav button.on { background: var(--active); color: var(--text); font-weight: 700; }
  .sbody { min-width: 0; max-width: 860px; }
  .days { display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 8px; }
  .cats { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 8px; }
  .cat { display: flex; align-items: center; gap: 10px; padding: 10px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--surface); color: inherit; text-align: left; cursor: pointer; font: inherit; }
  .cat:hover { border-color: var(--line-strong); }
  .cat i { width: 30px; height: 30px; border-radius: 8px; display: grid; place-items: center; color: #fff; flex: none; }
  .tpl { display: grid; grid-template-columns: 1fr 64px 64px 28px 28px; gap: 6px; align-items: center; margin-bottom: 8px; }
  .subs { grid-column: 1 / -1; padding-left: 18px; }
  .kv { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--line); }
  .blist { max-height: 320px; overflow: auto; }
  .lnk { all: unset; cursor: pointer; color: var(--blue-2); }
  .pre { white-space: pre-wrap; }
  .rel { padding: 8px 0; border-bottom: 1px solid var(--line); }
  @media (max-width: 1000px) { .set { grid-template-columns: 1fr; } .days { grid-template-columns: repeat(4, 1fr); } }
</style>
