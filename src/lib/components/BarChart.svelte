<script lang="ts">
  // Gráfica de barras SVG sin dependencias; los valores llegan como cadenas decimales.
  import { money } from "../fmt";
  let { keys, series, currency, height = 170, labelOf }: {
    keys: string[]; series: { key: string; gross: string; net: string }[]; currency: string; height?: number; labelOf?: (k: string) => string;
  } = $props();

  const data = $derived(keys.map((k) => {
    const s = series.find((x) => x.key === k);
    return { key: k, gross: s ? parseFloat(s.gross) : 0, net: s ? parseFloat(s.net) : 0, raw: s };
  }));
  const max = $derived(Math.max(1, ...data.map((d) => Math.max(d.gross, d.net))));
  let hover = $state<number | null>(null);
  const W = 640;
  const bw = $derived(W / Math.max(1, data.length));
</script>

<div class="chart">
  <svg viewBox="0 0 {W} {height}" preserveAspectRatio="none" role="img" aria-label="Ingresos por periodo">
    {#each [0.25, 0.5, 0.75] as g}<line x1="0" x2={W} y1={height * g} y2={height * g} class="grid" />{/each}
    {#each data as d, i (d.key)}
      {@const gh = (d.gross / max) * (height - 8)}
      {@const nh = (Math.max(0, d.net) / max) * (height - 8)}
      <g role="presentation" onmouseenter={() => (hover = i)} onmouseleave={() => (hover = null)}>
        <rect x={i * bw} y="0" width={bw} height={height} fill="transparent" />
        <rect x={i * bw + bw * 0.18} y={height - gh} width={bw * 0.64} height={gh} rx="2" class="gross" class:on={hover === i} />
        <rect x={i * bw + bw * 0.18} y={height - nh} width={bw * 0.64} height={nh} rx="2" class="net" class:on={hover === i} />
      </g>
    {/each}
  </svg>
  <div class="axis">
    {#each data as d, i (d.key)}
      {#if data.length <= 12 || i % Math.ceil(data.length / 10) === 0}<span style="left: {((i + 0.5) / data.length) * 100}%">{labelOf ? labelOf(d.key) : d.key}</span>{/if}
    {/each}
  </div>
  {#if hover !== null}
    {@const d = data[hover]}
    <div class="tip" style="left: {((hover + 0.5) / data.length) * 100}%">
      <b>{labelOf ? labelOf(d.key) : d.key}</b>
      <span>Neto {money(d.raw?.net ?? "0", currency)}</span>
      <span class="muted">Bruto {money(d.raw?.gross ?? "0", currency)}</span>
    </div>
  {/if}
</div>

<style>
  .chart { position: relative; padding-bottom: 20px; }
  svg { width: 100%; height: 170px; display: block; overflow: visible; }
  .grid { stroke: var(--line); stroke-dasharray: 2 4; }
  .gross { fill: var(--blue-soft); transition: fill 0.15s; }
  .net { fill: var(--blue); opacity: 0.9; transition: opacity 0.15s; }
  .on.net { opacity: 1; fill: var(--blue-2); }
  .on.gross { fill: rgba(47, 107, 255, 0.24); }
  .axis { position: absolute; left: 0; right: 0; bottom: 0; height: 16px; }
  .axis span { position: absolute; transform: translateX(-50%); font-size: 10.5px; color: var(--muted); white-space: nowrap; }
  .tip { position: absolute; top: -6px; transform: translate(-50%, -100%); display: flex; flex-direction: column; gap: 1px; padding: 7px 10px; border-radius: 8px; background: var(--surface-3); box-shadow: var(--shadow); font-size: 12px; pointer-events: none; white-space: nowrap; z-index: 2; }
</style>
