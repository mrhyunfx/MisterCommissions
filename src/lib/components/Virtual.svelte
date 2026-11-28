<script lang="ts" generics="T">
  // Lista virtualizada: solo se pintan las filas visibles (+ margen), para miles de elementos sin coste.
  import type { Snippet } from "svelte";
  let { items, rowHeight = 44, row, empty, onend }: { items: T[]; rowHeight?: number; row: Snippet<[T, number]>; empty?: Snippet; onend?: () => void } = $props();
  let scrollTop = $state(0);
  let height = $state(400);
  const start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - 6));
  const end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / rowHeight) + 6));
  function onscroll(e: Event) {
    const el = e.currentTarget as HTMLElement;
    scrollTop = el.scrollTop;
    if (onend && el.scrollTop + el.clientHeight > el.scrollHeight - rowHeight * 4) onend();
  }
</script>

<div class="v" bind:clientHeight={height} {onscroll}>
  {#if items.length === 0 && empty}
    {@render empty()}
  {:else}
    <div style="height: {items.length * rowHeight}px; position: relative">
      <div style="transform: translateY({start * rowHeight}px)">
        {#each items.slice(start, end) as it, i (start + i)}
          {@render row(it, start + i)}
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .v { flex: 1; min-height: 0; overflow-y: auto; overflow-x: hidden; }
</style>
