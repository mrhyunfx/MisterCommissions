<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { app, run, toast } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let url = $state("");
  let token = $state("");
  let busy = $state(false);

  async function connect() {
    busy = true;
    const r = await run(api.call("remote_set", { url, token }));
    busy = false;
    if (r) {
      toast("Conectado al servidor del equipo. Recargando…", "ok");
      setTimeout(() => location.reload(), 800);
    }
  }
  async function disconnect() {
    if (!(await ask("Este escritorio volverá a usar su base de datos local. Los datos del servidor no se borran.", { title: "Desconectar del servidor" }))) return;
    await run(api.call("remote_clear"));
    setTimeout(() => location.reload(), 400);
  }
</script>

<div class="card col" style="margin-top: 12px">
  <h3 style="margin: 0">Servidor del equipo (modo servidor)</h3>
  <p class="small muted" style="margin: 0">Para que el bot administre los tickets aunque los equipos estén apagados, ejecuta <span class="mono">mc-server</span> en un VPS con Docker y conecta aquí ambos escritorios: todos trabajan sobre la misma base central (sin conflictos entre dispositivos). La base nunca se expone; solo una API con token por integrante detrás de HTTPS.</p>
  {#if app.info?.remote}
    <div class="row"><span class="chip green"><Icon name="link" size={12} />Conectado a {app.info.remote}</span><button class="btn sm danger" onclick={disconnect}>Desconectar</button></div>
    <p class="tiny muted" style="margin: 0">Las copias de seguridad, adjuntos y claves se gestionan en el servidor. Las exportaciones se guardan en este equipo.</p>
  {:else}
    <div class="row wrap">
      <input class="input" style="max-width: 320px" placeholder="https://mc.tudominio.com" bind:value={url} />
      <input class="input" style="max-width: 280px" type="password" autocomplete="off" placeholder="Token de acceso (MC_API_TOKENS)" bind:value={token} />
      <button class="btn primary" disabled={busy || !url.trim() || token.trim().length < 24} onclick={connect}>Conectar</button>
    </div>
    <p class="tiny muted" style="margin: 0">Antes de conectar, sube tu base actual al servidor si quieres conservar tus datos (docs/DISCORD.md › Modo servidor).</p>
  {/if}
</div>
