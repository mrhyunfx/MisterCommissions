<script lang="ts">
  // Portada de la comisión. Sin imagen propia se dibuja un fotograma según el tipo de trabajo.
  import { image } from "../images";

  let { id, version = null, icon = null, color = null }: { id: number; version?: string | null; icon?: string | null; color?: string | null } = $props();

  let src = $state<string | null>(null);
  $effect(() => {
    const v = version;
    image("commission", id, v).then((s) => (src = s));
  });
  const tint = $derived(color ?? "var(--blue)");
  // Variación estable por comisión para que dos del mismo tipo no sean idénticas.
  const seed = $derived((id * 37) % 100);
  const wave = $derived(Array.from({ length: 34 }, (_, i) => 10 + Math.abs(Math.sin(i * 0.55 + seed) * Math.cos(i * 0.21 + seed * 0.3)) * 82));
</script>

{#if src}
  <img {src} alt="" />
{:else}
  <svg viewBox="0 0 320 180" preserveAspectRatio="xMidYMid slice" style="--c: {tint}" aria-hidden="true">
    <rect width="320" height="180" class="bg" />
    {#if icon === "music"}
      {#each wave as h, i}<rect x={14 + i * 8.7} y={90 - h / 2} width="4.5" height={h} rx="2.25" class="f" opacity={i < (seed % 20) + 10 ? 0.95 : 0.35} />{/each}
    {:else if icon === "film" || icon === "sparkles" || icon === "star"}
      {#each Array.from({ length: 8 }) as _, i}<circle cx={36 + i * 35} cy={132 - Math.abs(Math.sin((i / 7) * Math.PI * 2 + seed * 0.02)) * 86} r={11 + i * 1.3} class="f" opacity={0.12 + i * 0.12} />{/each}
      <path d="M0 146H320" class="s" opacity="0.5" />
    {:else if icon === "cube" || icon === "bone"}
      <g class="s" transform="translate({150 + (seed % 30)} 90)">
        <path d="M0 -62 62 -28 62 36 0 70 -62 36 -62 -28Z M-62 -28 0 6 62 -28 M0 6V70" />
        <path d="M0 -62V-4M-62 36 0 -4 62 36" opacity="0.35" />
        {#each [[0, -62], [62, -28], [62, 36], [0, 70], [-62, 36], [-62, -28], [0, 6]] as [x, y]}<circle cx={x} cy={y} r="4" class="f" />{/each}
      </g>
    {:else if icon === "grid"}
      {#each Array.from({ length: 11 }) as _, col}
        {#each Array.from({ length: 2 + ((col * 7 + seed) % 4) }) as __, row}
          <rect x={col * 30 - 4} y={150 - row * 30} width="28" height="28" rx="3" class="f" opacity={0.22 + (((col + row + seed) % 4) * 0.2)} />
        {/each}
      {/each}
    {:else if icon === "scissors" || icon === "layers" || icon === "menu"}
      {#each [0, 1, 2, 3] as row}
        {#each [0, 1, 2, 3] as k}
          <rect x={((seed * (row + 1)) % 40) + k * 82 + row * 11 - 30} y={34 + row * 29} width={46 + ((seed + row * 13 + k * 29) % 32)} height="20" rx="5" class="f" opacity={0.2 + ((row + k) % 3) * 0.24} />
        {/each}
      {/each}
      <path d="M{90 + seed} 22V158" class="p" />
    {:else if icon === "pen" || icon === "user"}
      <g transform={seed % 2 ? "translate(320 0) scale(-1 1)" : undefined}>
      <path d="M30 {120 - (seed % 30)}C80 20 130 40 160 90S250 170 294 {60 + (seed % 40)}" class="s brush" />
      <path d="M40 150C100 100 150 160 200 120S270 90 300 120" class="s" opacity="0.4" />
      <circle cx={210 + (seed % 50)} cy="52" r="26" class="f" opacity="0.3" />
      </g>
    {:else}
      {#each [0, 1, 2] as i}<rect x={46 + i * 38} y={28 + i * 14} width="150" height="94" rx="8" class="s" opacity={0.3 + i * 0.3} />{/each}
      <path d="M150 74 176 90 150 106Z" class="f" />
    {/if}
  </svg>
{/if}

<style>
  img, svg { display: block; width: 100%; height: 100%; object-fit: cover; }
  .bg { fill: color-mix(in srgb, var(--c) 14%, var(--surface-2)); }
  .f { fill: var(--c); }
  .s { fill: none; stroke: var(--c); stroke-width: 2.5; stroke-linecap: round; stroke-linejoin: round; }
  .brush { stroke-width: 14; opacity: 0.75; }
  .p { stroke: var(--text); stroke-width: 2; opacity: 0.7; }
</style>
