<script lang="ts">
  import { open as openDialog, save as saveDialog, ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../../api";
  import { app, run, bump, toast, entity } from "../../state.svelte";
  import { bytes } from "../../fmt";
  import Icon from "../Icon.svelte";

  let backups: Row[] = $state([]);
  $effect(() => {
    app.version;
    api.call("backup_list").then((b) => (backups = b)).catch(() => {});
  });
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
  const EXPORTS = ["commissions", "clients", "payments", "refunds", "expenses", "time_entries", "quotes", "services", "calendar_events", "categories", "exchange_rates", "activity"];
</script>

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
<style>
  .kv { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--line); }
  .blist { max-height: 260px; overflow: auto; }
  .lnk { all: unset; cursor: pointer; color: var(--blue-2); overflow-wrap: anywhere; }
</style>
