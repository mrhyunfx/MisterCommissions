<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../../api";
  import { app, run, bump, setSetting } from "../../state.svelte";
  import Icon from "../Icon.svelte";
  import Modal from "../Modal.svelte";
  import EntityForm from "../EntityForm.svelte";
  import ListInput from "../ListInput.svelte";

  let members: Row[] = $state([]);
  let avail: Row[] = $state([]);
  let availModal = $state(false);
  $effect(() => {
    app.version;
    api.list("members", { limit: 50 }).then((p) => (members = p.rows.map((m) => ({ ...m, weekday_hours: [...(m.weekday_hours ?? [0, 0, 0, 0, 0, 0, 0])] }))));
    api.list("availability", { limit: 100 }).then((p) => (avail = p.rows));
  });
  const set = (k: string, v: unknown) => run(setSetting(k, v), "Ajuste guardado");
  async function saveMember(m: Row) {
    const weekday_hours = m.weekday_hours.map((h: any) => Math.max(0, Math.min(24, Number(h) || 0)));
    await run(api.save("members", { id: m.id, name: m.name, skills: m.skills, color: m.color, discord_id: m.discord_id?.trim() || null, max_week_hours: m.max_week_hours || null, weekday_hours }), "Integrante guardado");
    bump();
  }
  async function addMember() {
    await run(api.save("members", { name: "Nuevo integrante", weekday_hours: [4, 4, 4, 4, 4, 0, 0], color: "#2fbf71" }));
    bump();
  }
  async function removeMember(m: Row) {
    if (await ask(`¿Quitar a «${m.name}»? Sus tareas quedarán sin asignar.`, { title: "Quitar integrante", kind: "warning" })) {
      await run(api.del("members", m.id));
      bump();
    }
  }
  const DAYS = ["Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado", "Domingo"];
</script>

      <p class="small muted" style="margin: 0 0 10px">El planificador reparte las tareas según las habilidades y horas de cada integrante, sin sobrecargar a nadie. Un día con 0 h es descanso; los bloqueos (universidad, compromisos) se añaden en el Calendario.</p>
      {#each members as m (m.id)}
        <div class="card col" style="margin-bottom: 10px">
          <div class="row"><input type="color" class="sw" bind:value={m.color} /><input class="input" style="max-width: 260px" bind:value={m.name} />{#if m.is_owner}<span class="chip blue">Titular</span>{/if}<span class="grow"></span>
            {#if !m.is_owner}<button class="icon-btn danger" title="Quitar integrante" onclick={() => removeMember(m)}><Icon name="trash" size={14} /></button>{/if}</div>
          <label class="field" style="max-width: 360px"><span>ID de usuario de Discord (reconoce sus mensajes y le permite usar los comandos)</span><input class="input mono" bind:value={m.discord_id} placeholder="Clic derecho en el usuario › Copiar ID" /></label>
          <label class="field"><span>Habilidades y especialidades</span><ListInput bind:value={m.skills} placeholder="animación 2D, 3D, Minecraft, render, edición… y Enter" /></label>
          <div class="days">{#each DAYS as d, i}<label class="field"><span>{d}</span><input class="input num" inputmode="decimal" bind:value={m.weekday_hours[i]} /></label>{/each}</div>
          <div class="row"><label class="field" style="max-width: 200px"><span>Máximo por semana (h)</span><input class="input num" bind:value={m.max_week_hours} placeholder="suma de los días" /></label><span class="grow"></span>
            <button class="btn primary" onclick={() => saveMember(m)}>Guardar</button></div>
        </div>
      {/each}
      <button class="btn" onclick={addMember}><Icon name="plus" size={14} />Añadir integrante</button>
      <div class="card col" style="margin-top: 14px">
        <div class="row between"><h3 style="margin: 0">Disponibilidad temporal</h3><button class="btn sm" onclick={() => (availModal = true)}><Icon name="plus" size={13} />Añadir</button></div>
        <p class="tiny muted" style="margin: 0">Límites puntuales («esta semana solo una hora al día»). El agente también los crea cuando se lo pides.</p>
        {#each avail as a (a.id)}
          <div class="kv"><span class="small">{members.find((m) => m.id === a.member_id)?.name ?? "Todo el equipo"} · {a.start_date} → {a.end_date} · <b>{a.hours_per_day} h/día</b>{a.note ? ` · ${a.note}` : ""}</span>
            <button class="icon-btn danger" title="Quitar" onclick={async () => { await run(api.del("availability", a.id)); bump(); }}><Icon name="trash" size={13} /></button></div>
        {:else}<p class="small muted">Sin límites temporales.</p>{/each}
      </div>
      <div class="card col" style="margin-top: 14px">
        <h3 style="margin: 0">Margen de planificación</h3>
        <label class="field" style="max-width: 360px"><span>Tiempo extra reservado para render, revisiones e imprevistos (%)</span><input class="input num" value={app.settings.buffer_pct} onchange={(e) => set("buffer_pct", Number(e.currentTarget.value))} /></label>
      </div>
<Modal bind:open={availModal} title="Disponibilidad temporal">
  <EntityForm name="availability" oncancel={() => (availModal = false)} onsaved={() => { availModal = false; bump(); }} />
</Modal>

<style>
  .sw { width: 32px; height: 32px; padding: 0; border: 1px solid var(--line-strong); border-radius: 9px; background: none; cursor: pointer; flex: none; }
  .days { display: grid; grid-template-columns: repeat(auto-fit, minmax(84px, 1fr)); gap: 8px; }
  .kv { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--line); }
</style>
