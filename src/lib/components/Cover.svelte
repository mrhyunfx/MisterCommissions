<script lang="ts">
  // Portada de la comisión: solo la imagen propia. Sin ella, un fondo liso (nada generativo).
  import { image } from "../images";

  let { id, version = null }: { id: number; version?: string | null } = $props();

  let src = $state<string | null>(null);
  $effect(() => {
    const v = version;
    image("commission", id, v).then((s) => (src = s));
  });
</script>

{#if src}<img {src} alt="" />{:else}<div class="flat"></div>{/if}

<style>
  img, .flat { display: block; width: 100%; height: 100%; }
  img { object-fit: cover; }
  .flat { background: var(--surface-2); }
</style>
