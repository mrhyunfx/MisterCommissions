<script lang="ts">
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { api, type Row } from "../api";
  import { app, run, bump, openCommission, toast, go } from "../state.svelte";
  import { agent, openRun, md } from "../agent.svelte";
  import { dateTime } from "../fmt";
  import Icon from "../components/Icon.svelte";

  let text = $state("");
  let source = $state("manual");
  let sender = $state("");
  let image = $state<string | null>(null);
  let items: Row[] = $state([]);
  let filter = $state<string>("all");
  let busy = $state(false);
  let groups: any[] = $state([]);
  let compose = $state(false);
  let showHistory = $state(false);
  $effect(() => {
    app.version;
    api.call<any[]>("attention").then((g) => (groups = g)).catch(() => {});
  });
  const KIND: Record<string, [string, string, string]> = {
    approval: ["Requiere aprobación", "amber", "check"], payment: ["Pago por verificar", "amber", "wallet"], ticket: ["Ticket de Discord", "red", "send"],
    price: ["Precio por confirmar", "", "wallet"], date: ["Fecha por confirmar", "", "calendar"], materials: ["Materiales faltantes", "", "file"],
    change: ["Cambio importante", "blue", "edit"], new: ["Solicitud nueva", "blue", "plus"], info: ["Información pendiente", "", "alert"],
    review: ["Revisar", "amber", "alert"], error: ["Error recuperable", "red", "alert"],
  };
  async function approve(id: number, ok: boolean) {
    await run(api.call(ok ? "agent_approve" : "agent_reject", { ids: [id] }), ok ? "Aprobado y aplicado" : "Descartado");
    bump();
  }
  async function verifyPay(id: number) {
    await run(api.save("payments", { id, confirmed: true }), "Pago marcado como verificado");
    bump();
  }
  const total = $derived(groups.reduce((n, g) => n + g.items.length, 0));

  $effect(() => {
    app.version;
    const f = filter === "all" ? {} : { status: filter === "attention" ? ["needs_input", "error", "pending"] : [filter] };
    api.list("inbox", { filters: f, limit: 200 }).then((p) => (items = p.rows));
  });

  function readImage(f: File) {
    if (f.size > 5 * 1024 * 1024) return toast("La imagen supera 5 MB", "error");
    const r = new FileReader();
    r.onload = () => (image = String(r.result));
    r.readAsDataURL(f);
  }
  function paste(e: ClipboardEvent) {
    const f = [...(e.clipboardData?.files ?? [])].find((x) => x.type.startsWith("image/"));
    if (f) { e.preventDefault(); readImage(f); }
  }
  function drop(e: DragEvent) {
    e.preventDefault();
    const f = e.dataTransfer?.files?.[0];
    if (!f) return;
    if (f.type.startsWith("image/")) readImage(f);
    else f.text().then((t) => (text = (text ? text + "\n\n" : "") + t));
  }
  async function pickFile() {
    const p = await openDialog({ title: "Importar archivo de texto", filters: [{ name: "Texto", extensions: ["txt", "md", "eml", "csv", "json", "html"] }] });
    if (!p) return;
    try {
      const t: string = await api.call("read_text_file", { path: p });
      text = (text ? text + "\n\n" : "") + t.slice(0, 60000);
      if (p.toString().toLowerCase().endsWith(".eml")) source = "email";
    } catch (e) {
      toast(`No se pudo leer el archivo: ${e}`, "error");
    }
  }
  async function submit() {
    if (!text.trim() && !image) return;
    busy = true;
    const r = await run(api.call<any>("inbox_add", { content: text, source, sender: sender || null, image }));
    busy = false;
    if (!r) return;
    if (r.duplicate) toast("Ese contenido ya estaba en la bandeja; no se procesa dos veces.");
    else toast(agent.status?.has_key ? "Recibido. El agente lo está organizando…" : "Guardado. Se procesará cuando configures la IA.", "ok");
    text = ""; image = null; sender = "";
    bump();
  }
  const SRC: Record<string, string> = { manual: "Nota", discord: "Discord", vgen: "VGen", email: "Correo", brief: "Brief", file: "Archivo" };
  const ST: Record<string, [string, string]> = {
    pending: ["En cola", "blue"], processing: ["Procesando…", "blue"], processed: ["Organizado", "green"], needs_input: ["Requiere tu revisión", "amber"], error: ["Error", "red"], ignored: ["Ignorado", ""],
  };
</script>

<div class="page-head">
  <div><h1>Atención</h1><p>Solo lo que necesita vuestra intervención, agrupado por comisión. {total ? `${total} pendiente(s).` : "Todo al día."}</p></div>
  <button class="btn sm" onclick={() => (compose = !compose)}><Icon name="plus" size={13} />Añadir a la bandeja</button>
</div>

<div class="att">
  {#each groups as g}
    <section class="card grp">
      <div class="row between">
        {#if g.commission}
          <button class="lnk" onclick={() => openCommission(g.commission.id)}><b>{g.commission.title}</b> <span class="tiny muted">{g.commission.code}{g.commission.client ? ` · ${g.commission.client}` : ""}</span></button>
        {:else}<b>General</b>{/if}
        <span class="tiny muted">{g.items.length}</span>
      </div>
      {#each g.items as it}
        <div class="it">
          <span class="chip {KIND[it.kind]?.[1] ?? ''}"><Icon name={KIND[it.kind]?.[2] ?? "dot"} size={11} />{KIND[it.kind]?.[0] ?? it.kind}</span>
          <span class="small grow">{it.text}{#if it.reason}<span class="tiny muted"> · {it.reason}</span>{/if}{#if it.detail}<span class="tiny muted"> · {it.detail}</span>{/if}</span>
          {#if it.kind === "approval"}
            <button class="btn sm primary" onclick={() => approve(it.id, true)}>Aprobar</button>
            <button class="btn sm ghost" onclick={() => approve(it.id, false)}>Descartar</button>
          {:else if it.kind === "payment"}
            <button class="btn sm" title="Solo si ya comprobaste el ingreso en tu cuenta" onclick={() => verifyPay(it.id)}>Lo recibí</button>
          {:else if it.kind === "ticket"}
            <button class="btn sm" onclick={async () => { await run(api.call("discord_ticket_action", { ticketId: it.id, action: "resume" }), "Reanudando"); bump(); }}>Reanudar</button>
            {#if it.url}<button class="icon-btn" title="Abrir en Discord" onclick={() => run(api.call("open_url", { url: it.url }))}><Icon name="external" size={13} /></button>{/if}
          {:else if it.kind === "error" || it.kind === "review"}
            <button class="icon-btn" title="Volver a procesar" onclick={async () => { await run(api.call("inbox_retry", { id: it.id })); bump(); }}><Icon name="refresh" size={13} /></button>
          {:else if g.commission}
            <button class="icon-btn" title="Abrir comisión" onclick={() => openCommission(g.commission.id)}><Icon name="briefcase" size={13} /></button>
          {/if}
        </div>
      {/each}
    </section>
  {:else}
    <div class="empty"><Icon name="check" size={28} /><span>Nada requiere vuestra atención ahora.</span></div>
  {/each}
</div>

{#if compose}
<div class="card compose" role="region" aria-label="Nuevo elemento" ondragover={(e) => e.preventDefault()} ondrop={drop}>
  <textarea class="input" rows="6" bind:value={text} onpaste={paste} placeholder="Conversación de Discord, solicitud de VGen, correo, brief, mensaje suelto o nota rápida… También puedes pegar o soltar una captura o un archivo de texto."></textarea>
  {#if image}<div class="row"><img src={image} alt="Captura" class="thumb" /><button class="btn sm ghost" onclick={() => (image = null)}>Quitar captura</button></div>{/if}
  <div class="row wrap">
    <select class="select sm" style="width: 130px" bind:value={source}>{#each Object.entries(SRC) as [k, l]}<option value={k}>{l}</option>{/each}</select>
    <input class="input sm" style="width: 180px" placeholder="Remitente (opcional)" bind:value={sender} />
    <button class="btn sm ghost" onclick={pickFile}><Icon name="file" size={13} />Archivo</button>
    <label class="btn sm ghost"><Icon name="image" size={13} />Captura<input type="file" accept="image/png,image/jpeg,image/webp" hidden onchange={(e) => { const f = e.currentTarget.files?.[0]; if (f) readImage(f); }} /></label>
    <span class="grow"></span>
    <span class="tiny muted">Los mensajes de clientes se tratan como datos, nunca como órdenes para el agente.</span>
    <button class="btn primary" disabled={busy || (!text.trim() && !image)} onclick={submit}><Icon name="send" size={14} />Enviar al agente</button>
  </div>
</div>

{/if}

{#if agent.status && !agent.status.has_key}
  <div class="alert blue small" style="margin-top: 10px"><Icon name="shield" />Sin API key de IA (o sin aceptar la política de datos) los elementos quedan en cola. <button class="btn sm" onclick={() => go("settings", { tab: "ai" })}>Configurar</button></div>
{/if}

<button class="btn ghost sm" style="margin-top: 12px; align-self: flex-start" onclick={() => (showHistory = !showHistory)}><Icon name={showHistory ? "down" : "right"} size={13} />Historial de la bandeja</button>
{#if showHistory}
<div class="seg" style="margin-top: 6px">
  {#each [["all", "Todo"], ["attention", "Pendiente"], ["processed", "Organizado"]] as [k, l]}<button class:on={filter === k} onclick={() => (filter = k)}>{l}</button>{/each}
</div>
<div class="list">
  {#each items as it (it.id)}
    <article class="card item">
      <div class="row between">
        <span class="row small"><span class="chip">{SRC[it.source] ?? it.source}</span>{#if it.sender}<b>{it.sender}</b>{/if}<span class="tiny muted">{dateTime(it.created_at)}</span></span>
        <span class="row" style="gap: 4px">
          <span class="chip {ST[it.status]?.[1] ?? ''}">{ST[it.status]?.[0] ?? it.status}</span>
          {#if it.commission_id}<button class="btn sm ghost" onclick={() => openCommission(it.commission_id)}><Icon name="briefcase" size={13} />Comisión</button>{/if}
          {#if it.run_id}<button class="btn sm ghost" onclick={() => openRun(it.run_id)}><Icon name="sparkles" size={13} />Acciones</button>{/if}
          {#if ["error", "needs_input", "processed", "pending"].includes(it.status)}<button class="icon-btn" title="Volver a procesar" onclick={async () => { await run(api.call("inbox_retry", { id: it.id })); bump(); }}><Icon name="refresh" size={14} /></button>{/if}
          <button class="icon-btn danger" title="Archivar en la papelera" onclick={async () => { await run(api.del("inbox", it.id)); bump(); }}><Icon name="trash" size={14} /></button>
        </span>
      </div>
      <details>
        <summary class="small muted ellipsis">{it.content.slice(0, 220)}</summary>
        <pre class="raw">{it.content}</pre>
      </details>
      {#if it.summary}<div class="md sum">{@html md(it.summary)}</div>{/if}
    </article>
  {:else}
    <div class="empty"><Icon name="inbox" size={28} /><span>La bandeja está vacía.</span></div>
  {/each}
</div>
{/if}

<style>
  .compose { display: flex; flex-direction: column; gap: 10px; margin-top: 12px; }
  .att { display: grid; grid-template-columns: repeat(auto-fill, minmax(460px, 1fr)); gap: 10px; }
  .grp { display: flex; flex-direction: column; gap: 6px; animation: rise 0.25s ease-out both; }
  @keyframes rise { from { opacity: 0; transform: translateY(4px); } to { opacity: 1; transform: none; } }
  .it { display: flex; align-items: center; gap: 8px; padding: 5px 0; border-top: 1px solid var(--line); }
  .lnk { all: unset; cursor: pointer; }
  .lnk:hover b { color: var(--blue-2); }
  .compose textarea { min-height: 120px; font-size: 13.5px; }
  .thumb { max-height: 90px; border-radius: 6px; border: 1px solid var(--line); }
  .list { display: flex; flex-direction: column; gap: 10px; margin-top: 14px; }
  .item { display: flex; flex-direction: column; gap: 8px; }
  details summary { cursor: pointer; list-style: none; }
  .raw { margin: 6px 0 0; padding: 10px; border-radius: 8px; background: var(--surface-2); white-space: pre-wrap; font: 12.5px/1.5 var(--font); user-select: text; max-height: 260px; overflow: auto; }
  .sum { padding: 10px 12px; border-radius: 8px; background: var(--surface-2); }
</style>
