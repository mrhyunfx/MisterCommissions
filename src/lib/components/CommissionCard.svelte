<script lang="ts">
  import { openCommission } from "../state.svelte";
  import { date } from "../fmt";
  import { pickImage } from "../images";
  import Cover from "./Cover.svelte";
  import Avatar from "./Avatar.svelte";
  import Icon from "./Icon.svelte";

  let { c }: { c: any } = $props();

  const TONE: Record<string, string> = {
    in_progress: "var(--blue-2)", in_review: "var(--violet)", changes_requested: "var(--orange)",
    awaiting_payment: "var(--amber)", pending_confirmation: "var(--amber)", received: "var(--amber)", finished: "var(--green)", delivered: "var(--teal)",
  };
  const done = $derived(Math.max(0, c.tasks_total - c.tasks_pending));
  const pct = $derived(c.open ? c.progress : 100);
  // Una celda por tarea mientras quepan; con muchas tareas, barra continua.
  const cells = $derived(c.open && c.tasks_total > 0 && c.tasks_total <= 20 ? c.tasks_total : 0);
  const when = $derived.by(() => {
    if (!c.due) return "Sin fecha";
    const d = c.days_left;
    if (!c.open) return date(c.due, true);
    if (d < 0) return `Atrasada ${-d} ${d === -1 ? "día" : "días"}`;
    if (d === 0) return "Entrega hoy";
    if (d === 1) return "Entrega mañana";
    return d <= 14 ? `Entrega en ${d} días` : `Entrega ${date(c.due, true)}`;
  });
  const tone = $derived(c.open && c.days_left != null && c.days_left < 0 ? "late" : c.open && (c.late || (c.days_left != null && c.days_left <= 3)) ? "soon" : "");
  const next = $derived(!c.open ? "" : c.next ? (c.next_kind === "task" ? `Siguiente: ${c.next}` : c.next) : c.awaiting_client ? "Esperando al cliente" : "Sin acciones pendientes");
</script>

<article class="cc" style="--tone: {TONE[c.status] ?? 'var(--muted)'}">
  <button class="hit" onclick={() => openCommission(c.id)} aria-label="Abrir {c.title}"></button>
  <div class="cover">
    <Cover id={c.id} version={c.cover_v} icon={c.icon} color={c.color} />
    <span class="status"><i></i>{c.status_label}</span>
    <button class="change" onclick={() => pickImage("commission", c.id)} title="Cambiar portada" aria-label="Cambiar portada de {c.title}"><Icon name="camera" size={15} /></button>
  </div>
  <div class="body">
    <header>
      <h3 title={c.title}>{c.title}</h3>
      <p class="who"><span class="cl">{c.client ?? "Sin cliente"}</span><span class="type">{c.type ?? "Sin tipo"}</span></p>
    </header>

    <div class="track" role="progressbar" aria-valuenow={pct} aria-valuemin="0" aria-valuemax="100" aria-label="Avance {pct} %">
      {#if cells}
        {#each Array.from({ length: cells }) as _, i}<i class:on={i < done}></i>{/each}
      {:else}
        <span class="fill"><b style="transform: scaleX({pct / 100})"></b></span>
      {/if}
    </div>
    <p class="meta">
      <span class="when {tone}" title={c.late && c.days_left >= 0 ? "Con las horas que quedan no llega a tiempo" : undefined}>{when}</span>
      <span>{!c.open ? "Terminada" : c.tasks_pending ? `${c.tasks_pending} ${c.tasks_pending === 1 ? "tarea" : "tareas"}` : c.tasks_total ? "Tareas al día" : `${pct} %`}</span>
    </p>

    <p class="next" title={next}>{next}</p>

    <footer>
      {#if c.member}<Avatar id={c.member.id} name={c.member.name} color={c.member.color} version={c.member.avatar_v} size={22} /><span class="ellipsis">{c.member.name}</span>
      {:else}<span class="muted">Sin responsable</span>{/if}
    </footer>
  </div>
</article>

<style>
  .cc { position: relative; display: flex; flex-direction: column; min-width: 0; height: 100%; border-radius: 16px; background: var(--surface); border: 1px solid var(--line); overflow: hidden;
    transition: transform 0.18s var(--ease), border-color 0.18s var(--ease), background-color 0.18s var(--ease); }
  @media (hover: hover) { .cc:hover { transform: translateY(-3px); border-color: var(--line-strong); background: var(--surface-2); } .cc:hover .change { opacity: 1; } }
  .cc:has(.hit:active) { transform: scale(0.985); }
  .hit { position: absolute; inset: 0; border: 0; background: transparent; cursor: pointer; border-radius: 16px; z-index: 1; }
  .hit:focus-visible { outline-offset: -3px; }
  .cover { position: relative; aspect-ratio: 16 / 9; background: var(--surface-2); }
  .status { position: absolute; left: 10px; bottom: 10px; display: inline-flex; align-items: center; gap: 7px; height: 26px; padding: 0 11px; max-width: calc(100% - 20px); white-space: nowrap; overflow: hidden;
    border-radius: 13px; font-size: 12.5px; font-weight: 600; color: #fff; background: rgba(6, 8, 14, 0.68); backdrop-filter: blur(10px); }
  .status i { width: 7px; height: 7px; border-radius: 50%; background: var(--tone); flex: none; }
  .change { position: absolute; right: 8px; top: 8px; z-index: 2; display: grid; place-items: center; width: 30px; height: 30px; border: 0; border-radius: 9px; cursor: pointer; color: #fff; background: rgba(6, 8, 14, 0.68); opacity: 0; transition: opacity 0.15s var(--ease); }
  .change:focus-visible { opacity: 1; }
  .body { display: flex; flex-direction: column; gap: 10px; padding: 14px 16px 14px; flex: 1; min-width: 0; }
  h3 { font-size: 18px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  p { margin: 0; }
  .who { display: flex; justify-content: space-between; gap: 10px; margin-top: 3px; font-size: 13px; color: var(--text-2); min-width: 0; }
  .cl { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .type { color: var(--muted); white-space: nowrap; flex: none; max-width: 50%; overflow: hidden; text-overflow: ellipsis; }
  .track { display: flex; gap: 3px; height: 6px; margin-top: 2px; }
  .track i { flex: 1; min-width: 0; border-radius: 2px; background: var(--surface-3); transition: background-color 0.25s var(--ease); }
  .track i.on { background: var(--blue); }
  .fill { flex: 1; border-radius: 3px; background: var(--surface-3); overflow: hidden; }
  .fill b { display: block; height: 100%; background: var(--blue); transform-origin: left; transition: transform 0.3s var(--ease); }
  .meta { display: flex; justify-content: space-between; gap: 8px; font-size: 12.5px; color: var(--muted); font-variant-numeric: tabular-nums; margin-top: -3px; white-space: nowrap; }
  .when { color: var(--text-2); overflow: hidden; text-overflow: ellipsis; }
  .when.soon { color: var(--amber); }
  .when.late { color: var(--red); font-weight: 600; }
  .next { font-size: 13.5px; line-height: 1.4; min-height: 2.8em; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  footer { display: flex; align-items: center; gap: 8px; margin-top: auto; padding-top: 10px; border-top: 1px solid var(--line); font-size: 13px; color: var(--text-2); min-width: 0; height: 33px; box-sizing: content-box; }
</style>
