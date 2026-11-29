<script lang="ts">
  import { image } from "../images";

  let { id, name, color = null, version = null, size = 26 }: { id: number; name: string; color?: string | null; version?: string | null; size?: number } = $props();
  let src = $state<string | null>(null);
  $effect(() => {
    image("member", id, version).then((s) => (src = s));
  });
</script>

<span class="av" style="width: {size}px; height: {size}px; font-size: {Math.round(size * 0.46)}px; --c: {color ?? 'var(--blue)'}" aria-hidden="true">
  {#if src}<img {src} alt="" />{:else}{name.slice(0, 1).toUpperCase()}{/if}
</span>

<style>
  .av { display: inline-grid; place-items: center; flex: none; border-radius: 50%; overflow: hidden; font-weight: 600; color: var(--text); background: color-mix(in srgb, var(--c) 38%, var(--surface-3)); }
  img { width: 100%; height: 100%; object-fit: cover; }
</style>
