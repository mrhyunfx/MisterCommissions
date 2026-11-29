<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { app, run, toast, bump } from "../state.svelte";
  import { dateTime } from "../fmt";
  import Icon from "./Icon.svelte";

  let info: any = $state(null);
  let url = $state("");
  let user = $state("");
  let pass = $state("");
  let busy = $state(false);
  let tested: any = $state(null);
  let newUser = $state("");
  let newPass = $state("");

  async function load() {
    info = await api.call("remote_info").catch(() => null);
    if (info?.url && !url) url = info.url;
    if (info?.username && !user) user = info.username;
  }
  $effect(() => {
    app.version;
    load();
    const t = setInterval(load, 20000);
    return () => clearInterval(t);
  });

  const remote = $derived(info?.mode === "remote");
  // Al cambiar de modo cambian también los datos (local ↔ servidor): se recarga la interfaz entera.
  async function reloadInfo() {
    setTimeout(() => location.reload(), 500);
  }
  async function test() {
    busy = true;
    tested = await run(api.call("remote_info", { url }));
    busy = false;
    const h = tested?.health;
    if (h) toast(h.ok ? `Servidor en línea (${h.storage}, v${h.version})` : `Sin respuesta correcta: ${h.error ?? "error"}`, h.ok ? "ok" : "error");
  }
  async function login(create = false) {
    busy = true;
    const r = await run(api.call("remote_login", { url, username: user, password: pass, create }), create ? "Cuenta creada y modo remoto activado" : "Sesión iniciada: modo remoto activado");
    busy = false;
    if (r) { pass = ""; await reloadInfo(); }
  }
  async function toLocal() {
    if (!(await ask("Este escritorio volverá a su base local y reanudará el bot local de Discord si está activado. Los datos del servidor no cambian.", { title: "Modo local" }))) return;
    await run(api.call("remote_local", { logout: false }), "Modo local activado");
    await reloadInfo();
  }
  async function toRemote() {
    if (info?.has_session) {
      if ((await run(api.call("remote_resume"), "Modo remoto activado")) !== undefined) await reloadInfo();
    } else toast("Inicia sesión en el servidor para activar el modo remoto.");
  }
  async function logout() {
    await run(api.call("remote_local", { logout: true }), "Sesión cerrada");
    await reloadInfo();
  }
  async function upload() {
    if (!(await ask("Se reemplazarán los datos del servidor por los de este equipo (comisiones, clientes, pagos…). El estado actual del servidor queda en su historial de copias. ¿Subir?", { title: "Subir mis datos locales", kind: "warning" }))) return;
    busy = true;
    const r: any = await run(api.call("remote_upload_local"), "Datos subidos y migrados en el servidor");
    busy = false;
    if (r) bump();
  }
  async function createUser() {
    if ((await run(api.call("remote_create_user", { username: newUser, password: newPass }), `Cuenta «${newUser}» creada`)) !== undefined) { newUser = ""; newPass = ""; }
  }
  const BOT: Record<string, string> = { connected: "Conectado", connecting: "Conectando…", reconnecting: "Reconectando…", error: "Error", off: "Detenido", restarting: "Reiniciando…" };
  const h = $derived((tested?.url === url ? tested?.health : null) ?? info?.health);
</script>

<div class="card col">
  <div class="row between">
    <h3 style="margin: 0">Servidor remoto</h3>
    <div class="seg">
      <button class:on={!remote} onclick={() => remote && toLocal()}>Local</button>
      <button class:on={remote} onclick={() => !remote && toRemote()}>Remoto</button>
    </div>
  </div>
  <p class="small muted" style="margin: 0">En modo remoto este escritorio trabaja sobre la base central del servidor (Northflank + PostgreSQL), donde el bot de Discord y el agente funcionan 24/7. Los dos integrantes ven lo mismo y los cambios se sincronizan solos. El bot y la cola local se detienen para no duplicar trabajo. Los secretos (Discord, OpenRouter, PostgreSQL) solo existen en el servidor.</p>

  <div class="row wrap">
    <input class="input" style="max-width: 340px" placeholder="https://tu-servicio.code.run" bind:value={url} />
    <button class="btn" disabled={busy || !url.trim()} onclick={test}><Icon name="refresh" size={13} />Probar conexión</button>
  </div>
  {#if h}
    <div class="stat small">
      <span>Servidor: {#if h.ok}<span class="chip green">En línea</span> <span class="muted">v{h.version} · datos en {h.storage}{h.saved_at ? ` · guardado ${dateTime(h.saved_at)}` : ""}</span>{:else}<span class="chip red">Sin conexión</span> <span class="muted">{h.error ?? ""}</span>{/if}</span>
      {#if h.bot}<span>Bot de Discord: <span class="chip {h.bot.state === 'connected' ? 'green' : h.bot.state === 'error' ? 'red' : ''}">{BOT[h.bot.state] ?? h.bot.state ?? "—"}</span> <span class="muted">{h.bot.user ?? ""}{h.bot.guild ? ` · ${h.bot.guild}` : ""}{h.bot.last_event_at ? ` · último evento ${dateTime(h.bot.last_event_at)}` : ""}</span>{#if h.bot.error}<span class="muted"> · {h.bot.error}</span>{/if}</span>{/if}
      {#if remote}<span>Última sincronización: <b>{info?.last_sync ? dateTime(info.last_sync) : "—"}</b> · sesión de <b>{info?.username}</b></span>{/if}
    </div>
  {/if}

  {#if !remote}
    <div class="row wrap">
      <input class="input" style="max-width: 200px" placeholder="Usuario" autocomplete="username" bind:value={user} />
      <input class="input" style="max-width: 220px" type="password" placeholder="Contraseña" autocomplete="current-password" bind:value={pass} onkeydown={(e) => e.key === "Enter" && login(!!h?.needs_setup)} />
      {#if h?.needs_setup}
        <button class="btn primary" disabled={busy || !url || !user || pass.length < 10} onclick={() => login(true)}>Crear primera cuenta</button>
      {:else}
        <button class="btn primary" disabled={busy || !url || !user || !pass} onclick={() => login(false)}>Iniciar sesión</button>
      {/if}
      {#if info?.has_session && info?.url}<button class="btn ghost" onclick={toRemote}>Usar la sesión guardada</button>{/if}
    </div>
    {#if h?.needs_setup}<p class="tiny muted" style="margin: 0">El servidor aún no tiene cuentas: la primera que crees será la tuya (mínimo 10 caracteres de contraseña). Después crea la de tu compañero desde aquí.</p>{/if}
  {:else}
    <div class="row wrap">
      <button class="btn primary" onclick={async () => { await run(api.call("remote_sync"), "Sincronizado"); load(); }}><Icon name="refresh" size={13} />Sincronizar ahora</button>
      <button class="btn" disabled={busy} onclick={upload}><Icon name="upload" size={13} />Subir mis datos locales al servidor</button>
      <button class="btn ghost" onclick={logout}>Cerrar sesión</button>
    </div>
    <details>
      <summary class="small">Crear la cuenta de otro integrante</summary>
      <div class="row wrap" style="margin-top: 8px">
        <input class="input" style="max-width: 200px" placeholder="Usuario" bind:value={newUser} />
        <input class="input" style="max-width: 220px" type="password" autocomplete="new-password" placeholder="Contraseña (10+ caracteres)" bind:value={newPass} />
        <button class="btn" disabled={!newUser || newPass.length < 10} onclick={createUser}>Crear cuenta</button>
      </div>
    </details>
    <p class="tiny muted" style="margin: 0">Las categorías y canales de tickets, la importación y el estado del bot de abajo son los del servidor.</p>
  {/if}
</div>

<style>
  .stat { display: flex; flex-direction: column; gap: 4px; padding: 10px 12px; border-radius: 8px; background: var(--surface-2); }
</style>
