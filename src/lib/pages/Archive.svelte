<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../api";
  import { app, run, bump, openCommission, entity, col } from "../state.svelte";
  import { date, dateTime, money } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Virtual from "../components/Virtual.svelte";

  const TRASH = ["commissions", "clients", "payments", "refunds", "expenses", "quotes", "services", "categories", "calendar_events", "time_entries", "fee_profiles"];
  let tab = $state<"archived" | "trash" | "activity">("archived");
  let which = $state("commissions");
  let rows: Row[] = $state([]);
  let activity: Row[] = $state([]);
  let actTotal = $state(0);

  $effect(() => {
    app.version;
    if (tab === "archived") api.list("commissions", { filters: { archived: true }, order: "updated_at", desc: true, limit: 1000 }).then((p) => (rows = p.rows));
    else if (tab === "trash") api.list(which, { trash: true, order: "deleted_at", desc: true, limit: 1000 }).then((p) => (rows = p.rows));
    else api.list("activity", { limit: 300 }).then((p) => { activity = p.rows; actTotal = p.total; });
  });

  async function moreActivity() {
    if (activity.length >= actTotal) return;
    const p = await api.list("activity", { limit: 300, offset: activity.length });
    activity = [...activity, ...p.rows];
  }
  async function restore(r: Row) {
    if ((await run(api.restore(which, r.id), "Restaurado")) !== undefined) bump();
  }
  async function purge(r: Row) {
    const name = r.title ?? r.name ?? r.description ?? `#${r.id}`;
    if (await ask(`Eliminar definitivamente «${name}». Esta acción no se puede deshacer (salvo restaurando una copia de seguridad).`, { title: "Eliminar definitivamente", kind: "warning", okLabel: "Eliminar" })) {
      if ((await run(api.purge(which, r.id), "Eliminado definitivamente")) !== undefined) bump();
    }
  }
  const title = (r: Row) => r.title ?? r.name ?? r.description ?? (r.gross ? `${money(r.gross, r.currency)} · ${r.date}` : r.amount ? `${money(r.amount, r.currency)} · ${r.date}` : r.started_at ? dateTime(r.started_at) : `#${r.id}`);
  const ACT: Record<string, string> = { create: "creó", update: "modificó", trash: "envió a la papelera", restore: "restauró", purge: "eliminó definitivamente", delete: "eliminó", convert: "convirtió", ai_import: "importó con IA" };
  function describe(a: Row) {
    if (a.action !== "update" || !a.detail) return a.detail?.title ?? "";
    return Object.entries(a.detail).map(([k, v]: [string, any]) => `${col(a.entity, k)?.label ?? k}: ${v[0] ?? "—"} → ${v[1] ?? "—"}`).join(" · ");
  }
</script>

<div class="page-head">
  <div><h1>Archivo</h1><p>Comisiones archivadas, papelera de recuperación e historial de actividad</p></div>
  <div class="seg">
    <button class:on={tab === "archived"} onclick={() => (tab = "archived")}>Archivadas</button>
    <button class:on={tab === "trash"} onclick={() => (tab = "trash")}>Papelera</button>
    <button class:on={tab === "activity"} onclick={() => (tab = "activity")}>Actividad</button>
  </div>
</div>

{#if tab === "archived"}
  <div class="table">
    {#each rows as r (r.id)}
      <div class="trow" style="grid-template-columns: 110px 1fr 140px 120px auto" role="button" tabindex="0" onclick={() => openCommission(r.id)} onkeydown={(e) => e.key === "Enter" && openCommission(r.id)}>
        <span class="mono muted">{r.code}</span><b class="ellipsis">{r.title}</b><span class="small muted ellipsis">{r.client_name ?? "—"}</span><span class="small">{date(r.due_date, true)}</span>
        <button class="btn sm" onclick={async (e) => { e.stopPropagation(); await run(api.save("commissions", { id: r.id, archived: false }), "Comisión desarchivada"); bump(); }}><Icon name="undo" size={13} />Desarchivar</button>
      </div>
    {:else}<div class="empty"><Icon name="archive" size={28} /><span>No hay comisiones archivadas.</span></div>{/each}
  </div>
{:else if tab === "trash"}
  <div class="toolbar">
    <select class="select sm" style="width: 220px" bind:value={which}>{#each TRASH as t}<option value={t}>{entity(t)?.label ?? t}</option>{/each}</select>
    <span class="small muted">Los elementos de la papelera no aparecen en la app ni cuentan en estadísticas hasta que los restauras.</span>
  </div>
  <div class="table">
    {#each rows as r (r.id)}
      <div class="trow list-row" style="grid-template-columns: 1fr 170px auto">
        <span class="ellipsis">{title(r)}</span><span class="small muted">Eliminado {dateTime(r.deleted_at)}</span>
        <span class="row" style="gap: 4px"><button class="btn sm" onclick={() => restore(r)}><Icon name="undo" size={13} />Restaurar</button><button class="btn sm danger" onclick={() => purge(r)}>Eliminar definitivamente</button></span>
      </div>
    {:else}<div class="empty"><Icon name="trash" size={28} /><span>La papelera está vacía.</span></div>{/each}
  </div>
{:else}
  <div class="table grow" style="min-height: 300px">
    <Virtual items={activity} onend={moreActivity}>
      {#snippet row(a: Row)}
        <div class="trow list-row" style="grid-template-columns: 150px 140px 1fr" role="button" tabindex="0"
          onclick={() => a.entity === "commissions" && a.entity_id && openCommission(a.entity_id)} onkeydown={() => {}}>
          <span class="small muted">{dateTime(a.at)}</span>
          <span class="small"><b>{entity(a.entity)?.label ?? a.entity}</b> #{a.entity_id}</span>
          <span class="small ellipsis" title={describe(a)}>Se {ACT[a.action] ?? a.action} {describe(a)}</span>
        </div>
      {/snippet}
      {#snippet empty()}<div class="empty small">Sin actividad.</div>{/snippet}
    </Virtual>
  </div>
{/if}

<style>
  .list-row { cursor: default; }
</style>
