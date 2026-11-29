<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../../api";
  import { app, run, loadCategories, toast } from "../../state.svelte";
  import { money } from "../../fmt";
  import Icon from "../Icon.svelte";
  import Modal from "../Modal.svelte";
  import EntityForm from "../EntityForm.svelte";
  import ListInput from "../ListInput.svelte";

  let editCat: Row | null = $state(null);
  let tpl: Row[] = $state([]);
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
  </script>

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

<style>
  .cats { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 8px; }
  .cat { display: flex; align-items: center; gap: 10px; min-width: 0; padding: 10px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--surface-2); color: inherit; text-align: left; cursor: pointer; font: inherit; }
  .cat:hover { border-color: var(--line-strong); }
  .cat i { width: 32px; height: 32px; border-radius: 9px; display: grid; place-items: center; color: #fff; flex: none; }
  .tpl { display: grid; grid-template-columns: 1fr 64px 64px 32px 32px; gap: 6px; align-items: center; margin-bottom: 8px; }
  .subs { grid-column: 1 / -1; padding-left: 18px; }
</style>
