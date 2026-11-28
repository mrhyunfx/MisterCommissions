<script lang="ts">
  import Icon from "./Icon.svelte";
  let { value = $bindable([] as string[]), placeholder = "Añadir y pulsar Enter", links = false }: { value?: string[]; placeholder?: string; links?: boolean } = $props();
  let draft = $state("");

  function add() {
    const v = draft.trim();
    if (v && !value.includes(v)) value = [...value, v];
    draft = "";
  }
</script>

<div class="list">
  {#each value as v, i (v)}
    <span class="item">
      <span class="ellipsis" title={v}>{v}</span>
      <button type="button" class="x" aria-label="Quitar" onclick={() => (value = value.filter((_, j) => j !== i))}><Icon name="x" size={12} /></button>
    </span>
  {/each}
  <input
    class="bare"
    {placeholder}
    bind:value={draft}
    inputmode={links ? "url" : "text"}
    onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); add(); } }}
    onblur={add}
  />
</div>

<style>
  .list { display: flex; flex-wrap: wrap; gap: 5px; min-height: 32px; padding: 4px 6px; border: 1px solid var(--line-strong); border-radius: var(--radius-sm); background: var(--surface); }
  .list:focus-within { border-color: var(--blue); box-shadow: 0 0 0 3px var(--blue-soft); }
  .item { display: inline-flex; align-items: center; gap: 4px; max-width: 100%; height: 22px; padding: 0 4px 0 8px; border-radius: 11px; background: var(--surface-3); font-size: 12px; }
  .x { all: unset; cursor: pointer; display: grid; place-items: center; width: 16px; height: 16px; border-radius: 50%; color: var(--muted); }
  .x:hover { background: var(--hover); color: var(--text); }
  .bare { flex: 1; min-width: 120px; border: 0; outline: 0; background: transparent; height: 22px; }
</style>
