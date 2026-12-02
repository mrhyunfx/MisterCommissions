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
  const next = $derived(!c.open ? "" : c.next ? (c.next_kind === "task" ? `Siguiente: ${c.next}` : c.next) : c.awaiting_client ? "Esperando al cliente" : "");
</script>

<article class="cc" class:paused={c.status === "paused"} style="--tone: {TONE[c.status] ?? 'var(--muted)'}">
  <button class="hit" onclick={() => openCommission(c.id)} aria-label="Abrir {c.title}"></button>
  {#if c.cover_v}<div class="cover"><Cover id={c.id} version={c.cover_v} /></div>{/if}
  <button class="change" onclick={() => pickImage("commission", c.id)} title={c.cover_v ? "Cambiar portada" : "Añadir portada"} aria-label="Portada de {c.title}"><Icon name="camera" size={15} /></button>
  <div class="body">
    <p class="top">
      <span class="status"><i></i>{c.status === "paused" ? "⬜ " : ""}{c.status_label}</span>
      <span class="when {tone}" title={c.late && c.days_left >= 0 ? "Con las horas que quedan no llega a tiempo" : undefined}>{when}</span>
    </p>
    <header>
      <h3 title={c.title}>{c.title}</h3>
      <p class="who"><span class="cl">{c.client ?? "Sin cliente"}</span>{#if c.type}<span class="type">{c.type}</span>{/if}</p>
    </header>

    {#if c.open}
      <div class="track" role="progressbar" aria-valuenow={pct} aria-valuemin="0" aria-valuemax="100" aria-label="Avance {pct} %">
        {#if cells}
          {#each Array.from({ length: cells }) as _, i}<i class:on={i < done}></i>{/each}
        {:else}
          <span class="fill"><b style="transform: scaleX({pct / 100})"></b></span>
        {/if}
      </div>
      {#if next}<p class="next" title={next}>{next}</p>{/if}
    {/if}

    <footer>
      {#if c.member}<Avatar id={c.member.id} name={c.member.name} color={c.member.color} version={c.member.avatar_v} size={22} /><span class="ellipsis">{c.member.name}</span>
      {:else}<span class="muted">Sin responsable</span>{/if}
      {#if c.open && c.tasks_pending}<span class="tasks">{c.tasks_pending} {c.tasks_pending === 1 ? "tarea" : "tareas"}</span>{/if}
    </footer>
  </div>
</article>

<style>
  .cc { position: relative; display: flex; flex-direction: column; flex: 1; min-width: 0; border-radius: 12px; background: var(--surface); border: 1px solid var(--line); overflow: hidden;
    transition: border-color 0.15s var(--ease), background-color 0.15s var(--ease); }
  @media (hover: hover) { .cc:hover { border-color: var(--line-strong); background: var(--surface-2); } .cc:hover .change { opacity: 1; } }
  .cc.paused { opacity: 0.72; }
  .hit { position: absolute; inset: 0; border: 0; background: transparent; cursor: pointer; border-radius: 12px; z-index: 1; }
  .hit:focus-visible { outline-offset: -3px; }
  .cover { aspect-ratio: 16 / 9; background: var(--surface-2); }
  .change { position: absolute; right: 8px; top: 8px; z-index: 2; display: grid; place-items: center; width: 28px; height: 28px; border: 0; border-radius: 8px; cursor: pointer; color: var(--text-2); background: var(--elevated); opacity: 0; transition: opacity 0.15s var(--ease); }
  .change:focus-visible { opacity: 1; }
  .body { display: flex; flex-direction: column; gap: 10px; padding: 14px 16px; flex: 1; min-width: 0; }
  p { margin: 0; }
  .top { display: flex; justify-content: space-between; align-items: center; gap: 10px; font-size: 12.5px; min-width: 0; padding-right: 26px; }
  .status { display: inline-flex; align-items: center; gap: 6px; color: var(--text-2); white-space: nowrap; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .status i { width: 7px; height: 7px; border-radius: 50%; background: var(--tone); flex: none; }
  .when { color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font-variant-numeric: tabular-nums; }
  .when.soon { color: var(--amber); }
  .when.late { color: var(--red); font-weight: 600; }
  h3 { font-size: 17px; line-height: 1.25; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
  .who { display: flex; justify-content: space-between; gap: 10px; margin-top: 3px; font-size: 13px; color: var(--text-2); min-width: 0; }
  .cl { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .type { color: var(--muted); white-space: nowrap; flex: none; max-width: 50%; overflow: hidden; text-overflow: ellipsis; }
  .track { display: flex; gap: 3px; height: 4px; }
  .track i { flex: 1; min-width: 0; border-radius: 2px; background: var(--surface-3); transition: background-color 0.25s var(--ease); }
  .track i.on { background: var(--blue); }
  .fill { flex: 1; border-radius: 2px; background: var(--surface-3); overflow: hidden; }
  .fill b { display: block; height: 100%; background: var(--blue); transform-origin: left; transition: transform 0.3s var(--ease); }
  .next { font-size: 13px; line-height: 1.4; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  footer { display: flex; align-items: center; gap: 8px; margin-top: auto; padding-top: 10px; border-top: 1px solid var(--line); font-size: 13px; color: var(--text-2); min-width: 0; }
  .tasks { margin-left: auto; flex: none; color: var(--muted); font-size: 12.5px; }
</style>
