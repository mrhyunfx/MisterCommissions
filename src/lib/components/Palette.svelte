<script lang="ts">
  import { api, type Row } from "../api";
  import { app, go, openCommission, type PageId } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { onnew }: { onnew: (kind: "commission" | "client") => void } = $props();

  interface Item { label: string; hint?: string; icon: string; run: () => void }
  let q = $state("");
  let sel = $state(0);
  let found: { commissions: Row[]; clients: Row[]; quotes: Row[] } = $state({ commissions: [], clients: [], quotes: [] });
  let input: HTMLInputElement | undefined = $state();
  let t: ReturnType<typeof setTimeout> | undefined;

  const pages: [PageId, string, string][] = [
    ["dashboard", "Ir a Dashboard", "dashboard"], ["commissions", "Ir a Comisiones", "briefcase"], ["clients", "Ir a Clientes", "users"],
    ["calendar", "Ir a Calendario", "calendar"], ["time", "Ir a Control de tiempo", "clock"], ["finance", "Ir a Finanzas", "wallet"],
    ["quotes", "Ir a Cotizaciones", "file"], ["calculators", "Calculadora de PayPal y divisas", "calculator"], ["assistant", "Smart Commission Import (IA)", "sparkles"],
    ["archive", "Archivo, papelera e historial", "archive"], ["settings", "Configuración", "settings"],
  ];

  const items: Item[] = $derived.by(() => {
    const needle = q.trim().toLowerCase();
    const cmds: Item[] = [
      { label: "Nueva comisión", hint: "Ctrl N", icon: "plus", run: () => onnew("commission") },
      { label: "Nuevo cliente", icon: "users", run: () => onnew("client") },
      { label: "Nueva cotización", icon: "file", run: () => go("quotes", { create: true }) },
      { label: "Registrar pago", icon: "wallet", run: () => go("finance", { create: "payments" }) },
      { label: "¿Puedo aceptar otra comisión?", icon: "calendar", run: () => go("calendar") },
      { label: "Buscar actualizaciones", icon: "refresh", run: () => go("settings", { tab: "updates" }) },
      ...pages.map(([p, l, i]) => ({ label: l, icon: i, run: () => go(p) })),
    ].filter((c) => !needle || c.label.toLowerCase().includes(needle));
    const res: Item[] = [
      ...found.commissions.map((c) => ({ label: c.title, hint: c.code, icon: "briefcase", run: () => openCommission(c.id) })),
      ...found.clients.map((c) => ({ label: c.name, hint: c.discord ?? c.email ?? "Cliente", icon: "user", run: () => go("clients", { open: c.id }) })),
      ...found.quotes.map((c) => ({ label: c.title, hint: c.code, icon: "file", run: () => go("quotes", { open: c.id }) })),
    ];
    return needle ? [...res, ...cmds] : cmds;
  });

  $effect(() => {
    const needle = q.trim();
    clearTimeout(t);
    if (needle.length < 2) {
      found = { commissions: [], clients: [], quotes: [] };
      return;
    }
    t = setTimeout(async () => {
      try {
        found = await api.call("search", { q: needle });
        sel = 0;
      } catch {
        /* búsqueda opcional */
      }
    }, 140);
  });

  $effect(() => {
    if (app.paletteOpen) {
      q = "";
      sel = 0;
      queueMicrotask(() => input?.focus());
    }
  });

  function key(e: KeyboardEvent) {
    if (e.key === "ArrowDown") { e.preventDefault(); sel = Math.min(items.length - 1, sel + 1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); sel = Math.max(0, sel - 1); }
    else if (e.key === "Enter") { e.preventDefault(); exec(items[sel]); }
    else if (e.key === "Escape") { e.preventDefault(); app.paletteOpen = false; }
  }
  function exec(it?: Item) {
    if (!it) return;
    app.paletteOpen = false;
    it.run();
  }
</script>

{#if app.paletteOpen}
  <div class="scrim" role="presentation" onmousedown={(e) => e.target === e.currentTarget && (app.paletteOpen = false)}>
    <div class="pal" role="dialog" aria-label="Paleta de comandos">
      <div class="in"><Icon name="search" /><input bind:this={input} bind:value={q} onkeydown={key} placeholder="Busca comisiones, clientes, cotizaciones o escribe un comando…" /></div>
      <div class="res">
        {#each items as it, i}
          <button class="it" class:on={i === sel} onmouseenter={() => (sel = i)} onclick={() => exec(it)}>
            <Icon name={it.icon} /><span class="grow ellipsis">{it.label}</span>{#if it.hint}<span class="tiny muted">{it.hint}</span>{/if}
          </button>
        {:else}
          <div class="empty small">Sin resultados</div>
        {/each}
      </div>
      <div class="foot tiny muted"><span class="kbd">↑↓</span> navegar <span class="kbd">Enter</span> abrir <span class="kbd">Esc</span> cerrar</div>
    </div>
  </div>
{/if}

<style>
  .scrim { position: fixed; inset: 0; z-index: var(--z-palette); background: rgba(0, 0, 0, 0.45); display: flex; justify-content: center; padding-top: 12vh; animation: fade 0.14s var(--ease); }
  .pal { width: min(640px, calc(100vw - 40px)); max-height: 60vh; display: flex; flex-direction: column; background: var(--surface); border-radius: 14px; box-shadow: var(--shadow); overflow: hidden; animation: pop 0.18s var(--ease); align-self: flex-start; }
  .in { display: flex; align-items: center; gap: 10px; padding: 0 14px; height: 50px; border-bottom: 1px solid var(--line); color: var(--muted); }
  .in input { flex: 1; border: 0; outline: 0; background: transparent; font-size: 15px; color: var(--text); font-weight: 300; }
  .res { overflow: auto; padding: 6px; }
  .it { display: flex; align-items: center; gap: 10px; width: 100%; height: 36px; padding: 0 10px; border: 0; border-radius: 8px; background: transparent; cursor: pointer; text-align: left; color: var(--text-2); }
  .it.on { background: var(--active); color: var(--text); }
  .foot { display: flex; gap: 6px; align-items: center; padding: 8px 14px; border-top: 1px solid var(--line); }
  @keyframes fade { from { opacity: 0; } }
  @keyframes pop { from { opacity: 0; transform: translateY(-6px) scale(0.99); } }
</style>
