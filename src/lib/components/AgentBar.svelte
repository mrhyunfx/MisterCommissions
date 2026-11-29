<script lang="ts">
  import { agent, ask } from "../agent.svelte";
  import { go, toast } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { big = false, placeholder = "Dile al agente qué hacer… «Agéndame un lyric video para el 20 de diciembre, 80 USD, 3 min»" }: { big?: boolean; placeholder?: string } = $props();
  let text = $state("");
  let image = $state<string | null>(null);

  function paste(e: ClipboardEvent) {
    const f = [...(e.clipboardData?.files ?? [])].find((x) => x.type.startsWith("image/"));
    if (!f) return;
    e.preventDefault();
    if (f.size > 5 * 1024 * 1024) return toast("La imagen supera 5 MB", "error");
    const r = new FileReader();
    r.onload = () => (image = String(r.result));
    r.readAsDataURL(f);
  }
  async function send() {
    const t = text.trim();
    if (!t) return;
    if (!agent.status?.has_key) {
      toast("Configura tu API key gratuita de Google Gemini en Configuración › Inteligencia artificial", "error");
      return go("settings", { tab: "ai" });
    }
    await ask(t, image);
    text = "";
    image = null;
  }
</script>

<div class="bar" class:big>
  <Icon name="sparkles" size={big ? 18 : 15} />
  {#if big}
    <textarea rows="2" bind:value={text} {placeholder} onpaste={paste} disabled={agent.running}
      onkeydown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(); } }}></textarea>
  {:else}
    <input bind:value={text} {placeholder} onpaste={paste} disabled={agent.running} onkeydown={(e) => e.key === "Enter" && send()} />
  {/if}
  {#if image}<button class="chip" title="Quitar imagen" onclick={() => (image = null)}><Icon name="image" size={12} />captura ✕</button>{/if}
  {#if agent.running}<span class="spin" aria-label="Trabajando"></span>
  {:else}<button class="icon-btn send" title="Enviar (Enter)" disabled={!text.trim()} onclick={send}><Icon name="send" size={15} /></button>{/if}
</div>

<style>
  .bar { display: flex; align-items: center; gap: 8px; flex: 1; min-width: 0; height: 34px; padding: 0 6px 0 11px; border-radius: 17px; border: 1px solid var(--line-strong); background: var(--surface); color: var(--blue-2); transition: border-color 0.16s, box-shadow 0.16s; }
  .bar:focus-within { border-color: var(--blue); box-shadow: 0 0 0 3px var(--blue-soft); }
  .bar.big { height: auto; align-items: flex-start; padding: 12px 10px 12px 14px; border-radius: 14px; }
  .bar.big :global(svg) { margin-top: 3px; }
  input, textarea { flex: 1; min-width: 0; border: 0; outline: 0; background: transparent; color: var(--text); }
  textarea { resize: none; font-size: 14.5px; font-weight: 300; line-height: 1.45; }
  .send { color: var(--blue-2); }
  .spin { width: 16px; height: 16px; margin: 0 6px; border-radius: 50%; border: 2px solid var(--blue-soft); border-top-color: var(--blue); animation: r 0.8s linear infinite; flex: none; }
  @keyframes r { to { transform: rotate(360deg); } }
</style>
