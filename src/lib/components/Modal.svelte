<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let { open = $bindable(false), title = "", width = 560, children, footer, onclose }: {
    open?: boolean; title?: string; width?: number; children: Snippet; footer?: Snippet; onclose?: () => void;
  } = $props();

  function close() {
    open = false;
    onclose?.();
  }
  function key(e: KeyboardEvent) {
    if (open && e.key === "Escape") {
      e.stopPropagation();
      close();
    }
  }
</script>

<svelte:window onkeydown={key} />

{#if open}
  <div class="scrim" role="presentation" onmousedown={(e) => e.target === e.currentTarget && close()}>
    <div class="modal" style="width: min({width}px, calc(100vw - 48px))" role="dialog" aria-modal="true" aria-label={title}>
      <header>
        <h2>{title}</h2>
        <button class="icon-btn" onclick={close} aria-label="Cerrar"><Icon name="x" /></button>
      </header>
      <div class="body">{@render children()}</div>
      {#if footer}<footer>{@render footer()}</footer>{/if}
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed; inset: 0; z-index: var(--z-modal); display: grid; place-items: center;
    background: rgba(0, 0, 0, 0.55); animation: fade 0.16s var(--ease);
  }
  .modal {
    max-height: calc(100vh - 64px); display: flex; flex-direction: column;
    background: var(--surface); border-radius: 14px; box-shadow: var(--shadow);
    animation: pop 0.2s var(--ease);
  }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 16px 6px; }
  .body { padding: 8px 16px 16px; overflow: auto; }
  footer { display: flex; justify-content: flex-end; gap: 8px; padding: 12px 16px; border-top: 1px solid var(--line); }
  @keyframes fade { from { opacity: 0; } }
  @keyframes pop { from { opacity: 0; transform: scale(0.98) translateY(6px); } }
</style>
