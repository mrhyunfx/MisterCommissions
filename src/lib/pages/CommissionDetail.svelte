<script lang="ts">
  import { open as openDialog, ask } from "@tauri-apps/plugin-dialog";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { api, type Row } from "../api";
  import { app, run, bump, opts, finLabel, refreshRunning, go, toast, col } from "../state.svelte";
  import { money, date, dateTime, duration, hours, bytes, today, STATUS_COLOR, FIN_COLOR } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";

  let { id, tab: initialTab }: { id: number; tab?: string } = $props();
  // svelte-ignore state_referenced_locally
  let tab = $state(initialTab ?? "summary");
  let c = $state<Row | null>(null);
  let tasks: Row[] = $state([]);
  let payments: Row[] = $state([]);
  let refunds: Row[] = $state([]);
  let entries: Row[] = $state([]);
  let files: Row[] = $state([]);
  let history: Row[] = $state([]);
  let newTask = $state("");
  let subFor = $state<number | null>(null);
  let subText = $state("");
  let payModal = $state<Row | null>(null);
  let refundModal = $state<Row | null>(null);
  let timeModal = $state<Row | null>(null);
  let timerTask = $state<string | number>("");
  let timerMember = $state("");
  let formKey = $state(0);
  let members: Row[] = $state([]);
  $effect(() => { api.list("members", { limit: 50 }).then((p) => (members = p.rows)); });

  async function load() {
    const r = await run(api.get("commissions", id));
    if (!r) { app.drawer = null; return; }
    c = r;
    const f = { filters: { commission_id: id }, limit: 1000 };
    [tasks, payments, refunds, entries, files, history] = await Promise.all([
      api.list("tasks", { ...f }).then((p) => p.rows),
      api.list("payments", { ...f }).then((p) => p.rows),
      api.list("refunds", { ...f }).then((p) => p.rows),
      api.list("time_entries", { ...f, limit: 500 }).then((p) => p.rows),
      api.list("attachments", { ...f }).then((p) => p.rows),
      api.list("activity", { filters: { entity: "commissions", entity_id: id }, limit: 100 }).then((p) => p.rows),
    ]);
  }
  $effect(() => { app.version; load(); });

  const top = $derived(tasks.filter((t) => !t.parent_id).sort((a, b) => a.sort - b.sort || a.id - b.id));
  const subs = (pid: number) => tasks.filter((t) => t.parent_id === pid).sort((a, b) => a.sort - b.sort || a.id - b.id);
  const taskHours = $derived(top.reduce((s, t) => s + (parseFloat(t.hours) || 0), 0));
  const worked = $derived(c?.worked_seconds ?? 0);
  const hourly = $derived.by(() => {
    if (!c || worked < 60) return null;
    const net = parseFloat(c.fin.net) - parseFloat(c.fin.refunded);
    return (net / (worked / 3600)).toFixed(2);
  });

  async function save(data: Row, msg?: string) {
    const r = await run(api.save("commissions", { id, ...data }), msg);
    if (r) { c = r; bump(); }
  }

  async function addTask(parent?: number) {
    const title = (parent ? subText : newTask).trim();
    if (!title) return;
    const siblings = parent ? subs(parent) : top;
    const r = await run(api.save("tasks", { commission_id: id, parent_id: parent ?? null, title, sort: siblings.length }));
    if (r) {
      if (parent) subText = ""; else newTask = "";
      bump();
    }
  }
  async function patchTask(t: Row, data: Row) {
    const r = await run(api.save("tasks", { id: t.id, ...data }));
    if (r) { Object.assign(t, r); bump(); }
  }
  async function delTask(t: Row) {
    if (await run(api.del("tasks", t.id)) !== undefined) bump();
  }
  async function moveTask(t: Row, dir: number) {
    const list = t.parent_id ? subs(t.parent_id) : top;
    const i = list.findIndex((x) => x.id === t.id);
    const o = list[i + dir];
    if (!o) return;
    await Promise.all([api.save("tasks", { id: t.id, sort: i + dir }), api.save("tasks", { id: o.id, sort: i })]);
    bump();
  }

  async function startTimer() {
    const r = await run(api.call("timer_start", { commissionId: id, taskId: timerTask ? Number(timerTask) : null, member: timerMember || null }), "Temporizador iniciado");
    if (r !== undefined) { await refreshRunning(); bump(); }
  }

  async function afterTimeSaved(r: Row) {
    timeModal = null;
    const o: Row[] = await api.call("time_overlaps", { member: r.member, start: r.started_at, end: r.ended_at, exclude: r.id });
    if (o.length) toast(`Atención: esta sesión se solapa con ${o.length} sesión(es): ${o.map((x) => x.commission).join(", ")}.`, "error");
    else toast("Sesión guardada", "ok");
    await refreshRunning();
  }

  async function addFiles() {
    const sel = await openDialog({ multiple: true, title: "Adjuntar archivos" });
    if (!sel) return;
    for (const p of Array.isArray(sel) ? sel : [sel]) await run(api.call("attachment_add", { commissionId: id, path: p }));
    toast("Archivos adjuntados", "ok");
    bump();
  }
  async function attachReceipt(p: Row) {
    const f = await openDialog({ title: "Comprobante de pago", filters: [{ name: "Comprobante", extensions: ["pdf", "png", "jpg", "jpeg", "webp"] }] });
    if (f) { await run(api.call("receipt_add", { paymentId: p.id, path: f }), "Comprobante guardado"); bump(); }
  }
  async function remove(entity: string, r: Row, what: string) {
    if (await ask(`¿Enviar ${what} a la papelera?`, { title: "Confirmar", kind: "warning" })) {
      if ((await run(api.del(entity, r.id), "Enviado a la papelera")) !== undefined) bump();
    }
  }
  async function removeFile(f: Row) {
    if (await ask(`¿Eliminar «${f.name}»? El archivo se borra de la carpeta de la app.`, { title: "Eliminar adjunto", kind: "warning" })) {
      if ((await run(api.del("attachments", f.id))) !== undefined) bump();
    }
  }
  async function trashCommission() {
    if (await ask(`¿Enviar «${c?.title}» a la papelera? Podrás restaurarla desde Archivo.`, { title: "Enviar a la papelera", kind: "warning" })) {
      if ((await run(api.del("commissions", id), "Comisión enviada a la papelera")) !== undefined) { app.drawer = null; bump(); }
    }
  }
  async function duplicate() {
    const nid = await run(api.call<number>("commission_duplicate", { id }), "Comisión duplicada");
    if (nid) { bump(); app.drawer = { id: nid }; }
  }

  const isImg = (s: string) => /\.(png|jpe?g|webp|gif)(\?.*)?$/i.test(s);
  const statusOpts = $derived(opts("commissions", "status"));
  const label = (k: string) => col("commissions", k)?.label ?? k;
  const actionLabel: Record<string, string> = { create: "Creada", update: "Modificada", trash: "Enviada a la papelera", restore: "Restaurada", purge: "Eliminada", ai_import: "Importada con IA" };
</script>

{#if c}
  <header class="dh">
    <div class="row between">
      <span class="mono tiny muted">{c.code}{c.archived ? " · archivada" : ""}</span>
      <div class="row" style="gap: 2px">
        <button class="icon-btn" title="Asistente IA" onclick={() => go("assistant", { commission: id })}><Icon name="sparkles" /></button>
        <button class="icon-btn" title="Duplicar" onclick={duplicate}><Icon name="copy" /></button>
        <button class="icon-btn" title={c.archived ? "Desarchivar" : "Archivar"} onclick={() => save({ archived: !c!.archived }, c!.archived ? "Comisión restaurada del archivo" : "Comisión archivada")}><Icon name="archive" /></button>
        <button class="icon-btn danger" title="Enviar a la papelera" onclick={trashCommission}><Icon name="trash" /></button>
        <button class="icon-btn" title="Cerrar (Esc)" onclick={() => (app.drawer = null)}><Icon name="x" /></button>
      </div>
    </div>
    <h2 class="title">{c.title}</h2>
    <div class="row wrap small">
      <select class="select sm status" bind:value={c.status} onchange={() => save({ status: c!.status }, "Estado actualizado")}>
        {#each statusOpts as [k, l]}<option value={k}>{l}</option>{/each}
      </select>
      <span class="chip {FIN_COLOR[c.fin.status]}">{finLabel(c.fin.status)}</span>
      <span class="muted">{c.client_name ?? "Sin cliente"} · {c.category_name ?? "Sin categoría"}{c.subcategory ? ` › ${c.subcategory}` : ""}</span>
    </div>
    <div class="tabs" style="margin: 12px 0 0">
      {#each [["summary", "Resumen"], ["tasks", `Tareas ${c.tasks_done}/${c.tasks_total}`], ["money", "Pagos"], ["time", "Tiempo"], ["files", `Archivos ${files.length || ""}`], ["history", "Historial"]] as [k, l]}
        <button class="tab" class:on={tab === k} onclick={() => (tab = k)}>{l}</button>
      {/each}
    </div>
  </header>

  <div class="db">
    {#if tab === "summary"}
      <div class="grid g3">
        <div class="card kpi"><span class="label">Precio acordado</span><span class="value small-v">{money(c.price, c.currency)}</span><span class="sub">Anticipo requerido {money(c.deposit, c.currency)}</span></div>
        <div class="card kpi"><span class="label">Cobrado</span><span class="value small-v">{money(c.fin.paid, c.currency)}</span><span class="sub">Neto {money(c.fin.net)}{c.fin.refunded !== "0.00" ? ` · reembolsado ${money(c.fin.refunded)}` : ""}</span></div>
        <div class="card kpi"><span class="label">Saldo pendiente</span><span class="value small-v" style="color: {c.fin.balance === '0.00' ? 'var(--green)' : 'var(--orange)'}">{money(c.fin.balance, c.currency)}</span><span class="sub">{c.fin.unconfirmed !== "0.00" ? `${money(c.fin.unconfirmed)} sin confirmar` : "todo confirmado"}</span></div>
      </div>
      <div class="card" style="margin: 12px 0">
        <div class="row between small"><span>Avance de tareas <b>{c.progress}%</b> <span class="muted">({c.tasks_done}/{c.tasks_total}{c.open_hours ? ` · ${c.open_hours} h pendientes` : ""})</span></span><span class="muted">{c.tasks_total ? "independiente del estado de producción" : "manual (sin tareas)"}</span></div>
        {#if c.progress_mismatch}
          <div class="alert amber small" style="margin-top: 8px; align-items: center">
            <span class="grow">El estado de producción dice «finalizada», pero quedan {c.tasks_total - c.tasks_done} tareas abiertas. No se marcan solas: confírmalo tú.</span>
            <button class="btn sm" onclick={async () => { if ((await run(api.call("commission_confirm_tasks", { id: c!.id }), "Tareas confirmadas como hechas")) !== undefined) bump(); }}>Sí, están hechas</button>
            <button class="btn sm ghost" onclick={() => save({ status: "in_progress" })}>Sigue en proceso</button>
          </div>
        {/if}
        {#if c.tasks_total}
          <div class="progress" style="margin-top: 8px"><i style="width: {c.progress}%"></i></div>
        {:else}
          <input type="range" min="0" max="100" step="5" value={c.progress} class="range" onchange={(e) => save({ progress: +(e.currentTarget as HTMLInputElement).value })} />
        {/if}
        <div class="row wrap small" style="margin-top: 10px; gap: 16px">
          <span>Trabajado <b>{duration(worked)}</b> de {hours(c.est_hours)}</span>
          {#if hourly}<span>Ganancia efectiva <b>{money(hourly, c.currency)}</b>/h</span>{/if}
          <span class="row" style="gap: 4px">Revisiones <b>{c.revisions_used}</b>/{c.revisions_included ?? "—"}
            <button class="icon-btn" title="Restar revisión" disabled={!c.revisions_used} onclick={() => save({ revisions_used: Math.max(0, c!.revisions_used - 1) })}>−</button>
            <button class="icon-btn" title="Sumar revisión" onclick={() => save({ revisions_used: c!.revisions_used + 1 }, "Revisión registrada")}>+</button>
          </span>
          {#if c.revisions_included !== null && c.revisions_used > c.revisions_included}<span class="chip orange">revisiones extra</span>{/if}
        </div>
      </div>
      {#key formKey}
        <EntityForm name="commissions" value={c} hide={["status"]} onsaved={(r) => { c = r; formKey++; toast("Cambios guardados", "ok"); }} />
      {/key}
    {:else if tab === "tasks"}
      <div class="row between" style="margin-bottom: 10px">
        <span class="small muted">{hours(taskHours)} planificadas · estimado total {hours(c.est_hours)}</span>
        {#if !tasks.length && c.category_id}<button class="btn sm" onclick={async () => { await run(api.call("commission_apply_template", { id }), "Plantilla aplicada"); bump(); }}><Icon name="layers" size={14} />Aplicar plantilla de la categoría</button>{/if}
      </div>
      <div class="tasks">
        {#each top as t, i (t.id)}
          <div class="task">
            <input type="checkbox" class="checkbox" checked={t.done} onchange={() => patchTask(t, { done: !t.done })} />
            <input class="bare grow" class:done={t.done} value={t.title} onchange={(e) => patchTask(t, { title: e.currentTarget.value })} />
            <input class="mini num" placeholder="h" title="Duración (h)" value={t.hours ?? ""} onchange={(e) => patchTask(t, { hours: e.currentTarget.value || null })} />
            <input class="mini num" placeholder="peso" title="Peso para el progreso" value={t.weight} onchange={(e) => patchTask(t, { weight: e.currentTarget.value || "1" })} />
            <input class="mini date" type="date" title="Fecha límite" value={t.due_date ?? ""} onchange={(e) => patchTask(t, { due_date: e.currentTarget.value || null })} />
            <select class="mini who" title="Asignada a" value={t.member_id ?? ""} onchange={(e) => patchTask(t, { member_id: e.currentTarget.value ? Number(e.currentTarget.value) : null })}>
              <option value="">—</option>{#each members as m (m.id)}<option value={m.id}>{m.name}</option>{/each}
            </select>
            {#if t.scheduled_date && !t.done}<span class="tiny muted" title="Día planificado por el planificador">{date(t.scheduled_date, true)}</span>{/if}
            <button class="icon-btn" title="Subir" disabled={i === 0} onclick={() => moveTask(t, -1)}>↑</button>
            <button class="icon-btn" title="Añadir subtarea" onclick={() => { subFor = subFor === t.id ? null : t.id; subText = ""; }}><Icon name="plus" size={14} /></button>
            <button class="icon-btn danger" title="Eliminar" onclick={() => delTask(t)}><Icon name="x" size={14} /></button>
          </div>
          {#each subs(t.id) as s (s.id)}
            <div class="task sub">
              <input type="checkbox" class="checkbox" checked={s.done} onchange={() => patchTask(s, { done: !s.done })} />
              <input class="bare grow" class:done={s.done} value={s.title} onchange={(e) => patchTask(s, { title: e.currentTarget.value })} />
              <input class="mini date" type="date" value={s.due_date ?? ""} onchange={(e) => patchTask(s, { due_date: e.currentTarget.value || null })} />
              <button class="icon-btn danger" title="Eliminar" onclick={() => delTask(s)}><Icon name="x" size={14} /></button>
            </div>
          {/each}
          {#if subFor === t.id}
            <div class="task sub"><input class="input sm" placeholder="Nueva subtarea…" bind:value={subText} onkeydown={(e) => e.key === "Enter" && addTask(t.id)} /><button class="btn sm" onclick={() => addTask(t.id)}>Añadir</button></div>
          {/if}
        {:else}
          <p class="muted small">Sin tareas. Añade la primera o aplica la plantilla de la categoría.</p>
        {/each}
        <div class="row" style="margin-top: 8px"><input class="input" placeholder="Nueva tarea y Enter…" bind:value={newTask} onkeydown={(e) => e.key === "Enter" && addTask()} /><button class="btn" onclick={() => addTask()}>Añadir</button></div>
      </div>
    {:else if tab === "money"}
      <div class="row between" style="margin-bottom: 10px">
        <span class="small">Estado financiero: <span class="chip {FIN_COLOR[c.fin.status]}">{finLabel(c.fin.status)}</span> <span class="muted">· comisiones pagadas {money(c.fin.fees, c.currency)}</span></span>
        <div class="row">
          <button class="btn sm" onclick={() => (refundModal = {})}>Registrar reembolso</button>
          <button class="btn primary sm" onclick={() => (payModal = {})}><Icon name="plus" size={14} />Registrar pago</button>
        </div>
      </div>
      <div class="table list-plain">
        {#each payments as p (p.id)}
          <div class="trow" style="grid-template-columns: 90px 1fr 110px 110px 120px auto">
            <span class="small">{date(p.date, true)}</span>
            <span class="col" style="gap: 0"><span class="small">{opts("payments", "kind").find((o) => o[0] === p.kind)?.[1]} · {opts("payments", "method").find((o) => o[0] === p.method)?.[1]}</span><span class="tiny muted ellipsis">{p.txn_id ?? ""}{p.fx_rate ? ` · TC ${p.fx_rate}` : ""}</span></span>
            <span class="right num small">{money(p.gross, p.currency)}</span>
            <span class="right num small muted">−{money(String((parseFloat(p.platform_fee) + parseFloat(p.tax)).toFixed(2)))}</span>
            <span class="right"><span class="chip {p.confirmed ? 'green' : 'amber'}">{p.confirmed ? "Confirmado" : "Estimado"}</span></span>
            <span class="row" style="gap: 0">
              {#if p.receipt}<button class="icon-btn" title="Ver comprobante" onclick={() => run(api.call("open_path", { path: p.receipt }))}><Icon name="clip" size={14} /></button>
              {:else}<button class="icon-btn" title="Adjuntar comprobante" onclick={() => attachReceipt(p)}><Icon name="upload" size={14} /></button>{/if}
              <button class="icon-btn" title="Editar" onclick={() => (payModal = p)}><Icon name="edit" size={14} /></button>
              <button class="icon-btn danger" title="Papelera" onclick={() => remove("payments", p, "este pago")}><Icon name="trash" size={14} /></button>
            </span>
          </div>
        {:else}<div class="empty small">Sin pagos registrados.</div>{/each}
      </div>
      {#if refunds.length}
        <h3 style="margin: 16px 0 8px">Reembolsos</h3>
        <div class="table list-plain">
          {#each refunds as r (r.id)}
            <div class="trow" style="grid-template-columns: 90px 1fr 120px auto">
              <span class="small">{date(r.date, true)}</span><span class="small muted ellipsis">{r.notes ?? ""}</span>
              <span class="right num small" style="color: var(--red)">−{money(r.amount, r.currency)}</span>
              <span class="row" style="gap: 0"><button class="icon-btn" onclick={() => (refundModal = r)}><Icon name="edit" size={14} /></button><button class="icon-btn danger" onclick={() => remove("refunds", r, "este reembolso")}><Icon name="trash" size={14} /></button></span>
            </div>
          {/each}
        </div>
      {/if}
      <p class="tiny muted" style="margin-top: 10px">Cada pago guarda su tipo de cambio; los totales históricos nunca se recalculan con el tipo actual. Los pagos «estimados» no cuentan como dinero recibido.</p>
    {:else if tab === "time"}
      <div class="card row wrap" style="margin-bottom: 12px">
        <select class="select sm" style="width: 220px" bind:value={timerTask}>
          <option value="">Sin tarea específica</option>
          {#each top as t (t.id)}<option value={t.id}>{t.title}</option>{/each}
        </select>
        {#if (app.settings.team ?? []).length}
          <select class="select sm" style="width: 160px" bind:value={timerMember}>
            <option value="">{app.settings.owner_name || "Yo"}</option>
            {#each app.settings.team as m}<option value={m}>{m}</option>{/each}
          </select>
        {/if}
        <button class="btn accent sm" onclick={startTimer}><Icon name="play" size={14} />Iniciar</button>
        <button class="btn sm" onclick={() => (timeModal = {})}>Registrar sesión manual</button>
        <span class="grow"></span>
        <span class="small">Total <b>{duration(worked)}</b> · estimado {hours(c.est_hours)}</span>
      </div>
      <div class="table list-plain">
        {#each entries as e (e.id)}
          <div class="trow" style="grid-template-columns: 150px 1fr 90px auto">
            <span class="small">{dateTime(e.started_at)}</span>
            <span class="small ellipsis">{e.task_title ?? "General"}{e.member ? ` · ${e.member}` : ""}{e.notes ? ` · ${e.notes}` : ""}</span>
            <span class="right num small">{e.ended_at ? duration(e.seconds) : "en curso"}</span>
            <span class="row" style="gap: 0"><button class="icon-btn" onclick={() => (timeModal = e)}><Icon name="edit" size={14} /></button><button class="icon-btn danger" onclick={() => remove("time_entries", e, "esta sesión")}><Icon name="trash" size={14} /></button></span>
          </div>
        {:else}<div class="empty small">Sin sesiones registradas.</div>{/each}
      </div>
    {:else if tab === "files"}
      <div class="row between" style="margin-bottom: 10px">
        <span class="small muted">Los archivos se copian a la carpeta de datos de la app; las actualizaciones no los tocan.</span>
        <button class="btn primary sm" onclick={addFiles}><Icon name="clip" size={14} />Adjuntar</button>
      </div>
      <div class="files">
        {#each files as f (f.id)}
          <div class="file">
            {#if f.mime?.startsWith("image/")}<img src={convertFileSrc(f.path)} alt={f.name} loading="lazy" />{:else}<div class="ph"><Icon name="file" size={22} /></div>{/if}
            <div class="col" style="gap: 0; min-width: 0"><span class="small ellipsis" title={f.name}>{f.name}</span><span class="tiny muted">{bytes(f.size)}</span></div>
            <div class="row" style="gap: 0"><button class="icon-btn" title="Abrir" onclick={() => run(api.call("open_path", { path: f.path }))}><Icon name="external" size={14} /></button><button class="icon-btn danger" title="Eliminar" onclick={() => removeFile(f)}><Icon name="trash" size={14} /></button></div>
          </div>
        {:else}<div class="empty small">Sin archivos adjuntos.</div>{/each}
      </div>
      {#if c.refs.length || c.links.length}
        <h3 style="margin: 16px 0 8px">Referencias y enlaces</h3>
        <div class="files">
          {#each [...c.refs, ...c.links] as u (u)}
            <button class="file link" onclick={() => run(api.call("open_url", { url: u }))}>
              {#if isImg(u)}<img src={u} alt="" loading="lazy" referrerpolicy="no-referrer" />{:else}<div class="ph"><Icon name="link" size={20} /></div>{/if}
              <span class="small ellipsis">{u}</span>
            </button>
          {/each}
        </div>
      {/if}
    {:else}
      <div class="history">
        {#each history as h (h.id)}
          <div class="hrow">
            <span class="tiny muted">{dateTime(h.at)}</span>
            <span class="small"><b>{actionLabel[h.action] ?? h.action}</b>
              {#if h.action === "update" && h.detail}
                {#each Object.entries(h.detail) as [k, v]}<span class="diff">{label(k)}: <s>{String((v as any[])[0] ?? "—")}</s> → {String((v as any[])[1] ?? "—")}</span>{/each}
              {/if}
            </span>
          </div>
        {:else}<div class="empty small">Sin historial.</div>{/each}
      </div>
    {/if}
  </div>

  <Modal open={payModal !== null} title={payModal?.id ? "Editar pago" : "Registrar pago"} width={680} onclose={() => (payModal = null)}>
    {#if payModal}
      <EntityForm name="payments" value={payModal} hide={["commission_id"]} defaults={{ commission_id: id, currency: c.currency, method: "paypal", date: today(), kind: payments.length ? "payment" : "deposit", confirmed: true }}
        oncancel={() => (payModal = null)} onsaved={() => { payModal = null; toast("Pago guardado", "ok"); }} />
      <p class="tiny muted">Deja «Cantidad neta» vacía para calcularla (bruto − comisión − impuestos). Si no escribes tipo de cambio se guarda el vigente.</p>
    {/if}
  </Modal>
  <Modal open={refundModal !== null} title="Reembolso" onclose={() => (refundModal = null)}>
    {#if refundModal}
      <EntityForm name="refunds" value={refundModal} hide={["commission_id"]} defaults={{ commission_id: id, currency: c.currency, date: today() }}
        refFilter={{ payment_id: (r) => r.commission_id === id }} oncancel={() => (refundModal = null)} onsaved={() => { refundModal = null; toast("Reembolso guardado", "ok"); }} />
    {/if}
  </Modal>
  <Modal open={timeModal !== null} title={timeModal?.id ? "Editar sesión" : "Sesión manual"} onclose={() => (timeModal = null)}>
    {#if timeModal}
      <EntityForm name="time_entries" value={timeModal} hide={["commission_id"]} defaults={{ commission_id: id, manual: true }}
        refFilter={{ task_id: (t) => t.commission_id === id }} oncancel={() => (timeModal = null)} onsaved={afterTimeSaved} />
    {/if}
  </Modal>
{/if}

<style>
  .dh { padding: 14px 18px 0; border-bottom: 1px solid var(--line); flex: none; }
  .title { font-size: 19px; margin: 4px 0 8px; }
  .status { width: auto; min-width: 170px; }
  .db { flex: 1; min-height: 0; overflow: auto; padding: 16px 18px 28px; }
  .small-v { font-size: 19px; }
  .range { width: 100%; accent-color: var(--blue); margin-top: 8px; }
  .tasks { display: flex; flex-direction: column; gap: 2px; }
  .task { display: flex; align-items: center; gap: 6px; padding: 4px 6px; border-radius: 6px; }
  .task:hover { background: var(--hover); }
  .task.sub { padding-left: 30px; }
  .bare { border: 0; background: transparent; outline: 0; height: 26px; padding: 0 4px; border-radius: 4px; }
  .bare:focus { background: var(--surface-2); }
  .bare.done { color: var(--muted); text-decoration: line-through; }
  .mini { width: 52px; height: 26px; border: 1px solid transparent; background: transparent; border-radius: 5px; padding: 0 5px; font-size: 12px; color: var(--text-2); }
  .mini.date { width: 118px; color-scheme: inherit; }
  .mini.who { width: 96px; color-scheme: inherit; }
  .mini:hover, .mini:focus { border-color: var(--line-strong); outline: 0; }
  .files { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 8px; }
  .file { display: grid; grid-template-columns: 44px 1fr auto; align-items: center; gap: 10px; padding: 8px; border: 1px solid var(--line); border-radius: 8px; background: var(--surface-2); text-align: left; color: inherit; font: inherit; }
  .file.link { grid-template-columns: 44px 1fr; cursor: pointer; }
  .file img, .ph { width: 44px; height: 44px; border-radius: 6px; object-fit: cover; background: var(--surface-3); display: grid; place-items: center; color: var(--muted); }
  .history { display: flex; flex-direction: column; }
  .hrow { display: grid; grid-template-columns: 120px 1fr; gap: 10px; padding: 8px 0; border-bottom: 1px solid var(--line); }
  .diff { display: block; color: var(--text-2); font-size: 12px; }
  .diff s { color: var(--muted); }
</style>
