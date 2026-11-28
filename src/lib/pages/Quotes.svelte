<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { api, all, type Row } from "../api";
  import { app, run, bump, opts, openCommission, toast } from "../state.svelte";
  import { money, date, cents, fromCents, today, iso, addDays } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";

  let tab = $state<"quotes" | "services">("quotes");
  let quotes: Row[] = $state([]);
  let services: Row[] = $state([]);
  let clients: Row[] = $state([]);
  let editing = $state<Row | null>(null);
  let view: any = $state(null);
  let svcModal = $state<Row | null>(null);
  let svcAddons: { name: string; price: string | null }[] = $state([]);
  let printing: any = $state(null);

  $effect(() => {
    app.version;
    api.list("quotes", { limit: 1000 }).then((p) => {
      quotes = p.rows;
      if (app.pageArgs.open) { const q = quotes.find((x) => x.id === app.pageArgs.open); if (q) edit(q); app.pageArgs = {}; }
      if (app.pageArgs.create) { edit(null); app.pageArgs = {}; }
    });
    api.list("services", { limit: 500 }).then((p) => (services = p.rows));
    all("clients").then((r) => (clients = r));
  });

  function edit(q: Row | null) {
    editing = q
      ? { ...q, items: (q.items ?? []).map((i: Row) => ({ ...i })) }
      : { title: "", client_id: "", service_id: "", lang: "es", currency: app.settings.default_currency ?? "USD", deposit_pct: "50", valid_until: iso(addDays(new Date(), 15)), status: "draft", conditions: "", notes: "", items: [] };
    view = null;
    if (q?.id) loadView(q.id);
  }
  async function loadView(id: number) {
    view = await run(api.call("quote_view", { id }));
  }
  const svc = $derived(services.find((s) => s.id == editing?.service_id));
  const catAddons = $derived(svc?.category_id ? (app.categories.find((c) => c.id === svc.category_id)?.addons ?? []) : []);
  const total = $derived(editing ? fromCents(editing.items.reduce((s: bigint, i: Row) => s + cents(i.price || "0") * BigInt(Math.max(1, Math.round(Number(i.qty) || 1))), 0n)) : "0.00");

  function pickService() {
    if (!svc || !editing) return;
    if (!editing.title) editing.title = svc.name;
    editing.currency = svc.currency;
    if (svc.deposit_pct) editing.deposit_pct = svc.deposit_pct;
    if (svc.conditions && !editing.conditions) editing.conditions = svc.conditions;
    if (svc.base_price && !editing.items.some((i: Row) => i.kind === "service")) editing.items = [{ label: svc.name, qty: "1", price: svc.base_price, kind: "service" }, ...editing.items];
  }
  function addItem(label = "", price: string | null = "", kind = "custom") {
    editing!.items = [...editing!.items, { label, qty: "1", price: price ?? "", kind }];
  }

  async function saveQuote(convert = false) {
    if (!editing) return;
    const data: Row = { ...editing };
    for (const k of ["client_id", "service_id", "valid_until", "deposit_pct", "conditions", "notes"]) if (data[k] === "") data[k] = null;
    delete data.client_name; delete data.total; delete data.code; delete data.commission_id; delete data.created_at; delete data.updated_at; delete data.deleted_at;
    const r = await run(api.save("quotes", data), convert ? undefined : "Cotización guardada");
    if (!r) return;
    editing = { ...r, items: r.items.map((i: Row) => ({ ...i })) };
    bump();
    await loadView(r.id);
    if (convert) {
      if (!(await ask(`¿Convertir «${r.title}» en una comisión? Se marcará como convertida.`, { title: "Convertir en comisión" }))) return;
      const cid = await run(api.call<number>("quote_convert", { id: r.id }), "Comisión creada desde la cotización");
      if (cid) { bump(); editing = null; openCommission(cid); }
    }
  }
  async function copy(lang: "es" | "en") {
    if (!view) return;
    await navigator.clipboard.writeText(lang === "es" ? view.text_es : view.text_en);
    toast(`Texto ${lang === "es" ? "en español" : "en inglés"} copiado para Discord o VGen`, "ok");
  }
  function pdf() {
    printing = view;
    setTimeout(() => { window.print(); setTimeout(() => (printing = null), 500); }, 50);
  }
  async function remove(q: Row) {
    if (await ask(`¿Enviar la cotización «${q.title}» a la papelera?`, { title: "Confirmar", kind: "warning" })) {
      await run(api.del("quotes", q.id), "Cotización enviada a la papelera");
      editing = null;
      bump();
    }
  }
  const QCOLOR: Record<string, string> = { draft: "", sent: "blue", accepted: "green", rejected: "red", converted: "teal" };
  const T = (lang: string, es: string, en: string) => (lang === "en" ? en : es);
</script>

<div class="page-head">
  <div><h1>Cotizaciones</h1><p>Cotizaciones reutilizables en español e inglés, catálogo de servicios y complementos</p></div>
  <div class="row">
    <div class="seg"><button class:on={tab === "quotes"} onclick={() => (tab = "quotes")}>Cotizaciones</button><button class:on={tab === "services"} onclick={() => (tab = "services")}>Servicios</button></div>
    {#if tab === "quotes"}<button class="btn primary" onclick={() => edit(null)}><Icon name="plus" size={14} />Nueva cotización</button>
    {:else}<button class="btn primary" onclick={() => { svcModal = {}; svcAddons = []; }}><Icon name="plus" size={14} />Nuevo servicio</button>{/if}
  </div>
</div>

{#if tab === "quotes"}
  <div class="table">
    <div class="thead" style="grid-template-columns: 110px 1.6fr 1fr 110px 110px 120px"><span>Folio</span><span>Título</span><span>Cliente</span><span>Válida hasta</span><span class="right">Total</span><span class="right">Estado</span></div>
    {#each quotes as q (q.id)}
      <div class="trow" style="grid-template-columns: 110px 1.6fr 1fr 110px 110px 120px" role="button" tabindex="0" onclick={() => edit(q)} onkeydown={(e) => e.key === "Enter" && edit(q)}>
        <span class="mono muted">{q.code}</span><b class="ellipsis">{q.title}</b><span class="small muted ellipsis">{q.client_name ?? "—"}</span>
        <span class="small">{date(q.valid_until, true)}</span><span class="right num">{money(q.total, q.currency)}</span>
        <span class="right"><span class="chip {QCOLOR[q.status]}">{opts("quotes", "status").find((o) => o[0] === q.status)?.[1]}</span></span>
      </div>
    {:else}<div class="empty"><Icon name="file" size={28} /><span>Sin cotizaciones. Crea servicios en el catálogo para cotizar más rápido.</span></div>{/each}
  </div>
{:else}
  <div class="svc">
    {#each services as s (s.id)}
      <button class="card sc" onclick={() => { svcModal = s; svcAddons = (s.addons ?? []).map((a: Row) => ({ ...a })); }}>
        <b>{s.name}</b>
        <span class="small muted">{app.categories.find((c) => c.id === s.category_id)?.name ?? "Sin categoría"}</span>
        <span class="value light">{money(s.base_price, s.currency)}</span>
        <span class="tiny muted">{[s.duration_seconds ? `${s.duration_seconds}s` : "", s.revisions !== null ? `${s.revisions} revisiones` : "", s.resolution ?? "", s.deposit_pct ? `anticipo ${s.deposit_pct}%` : ""].filter(Boolean).join(" · ")}</span>
        {#if s.addons?.length}<span class="tiny">{s.addons.length} complementos</span>{/if}
      </button>
    {:else}<div class="empty">Sin servicios. Añade los que ofreces con su precio base, duración incluida y complementos.</div>{/each}
  </div>
{/if}

<Modal open={editing !== null} title={editing?.id ? `Cotización ${editing.code}` : "Nueva cotización"} width={1040} onclose={() => (editing = null)}>
  {#if editing}
    <div class="qe">
      <div class="col">
        <div class="grid g2">
          <label class="field" style="grid-column: 1 / -1"><span>Título <b class="req">*</b></span><input class="input" bind:value={editing.title} /></label>
          <label class="field"><span>Cliente</span><select class="select" bind:value={editing.client_id}><option value="">—</option>{#each clients as c (c.id)}<option value={c.id}>{c.name}</option>{/each}</select></label>
          <label class="field"><span>Servicio</span><select class="select" bind:value={editing.service_id} onchange={pickService}><option value="">—</option>{#each services as s (s.id)}<option value={s.id}>{s.name}</option>{/each}</select></label>
          <label class="field"><span>Idioma</span><select class="select" bind:value={editing.lang}><option value="es">Español</option><option value="en">English</option></select></label>
          <label class="field"><span>Moneda</span><select class="select" bind:value={editing.currency}><option>USD</option><option>MXN</option></select></label>
          <label class="field"><span>Anticipo requerido (%)</span><input class="input num" bind:value={editing.deposit_pct} /></label>
          <label class="field"><span>Válida hasta</span><input class="input" type="date" bind:value={editing.valid_until} /></label>
          <label class="field"><span>Estado</span><select class="select" bind:value={editing.status}>{#each opts("quotes", "status") as [k, l]}<option value={k} disabled={k === "converted"}>{l}</option>{/each}</select></label>
        </div>
        <h3 style="margin-top: 6px">Conceptos</h3>
        {#each editing.items as it, i}
          <div class="item">
            <input class="input" placeholder="Concepto" bind:value={it.label} />
            <input class="input num qty" title="Cantidad" bind:value={it.qty} />
            <input class="input num price" placeholder="Precio" bind:value={it.price} />
            <button class="icon-btn danger" onclick={() => (editing!.items = editing!.items.filter((_: any, j: number) => j !== i))}><Icon name="x" size={14} /></button>
          </div>
        {/each}
        <div class="row wrap">
          <button class="btn sm" onclick={() => addItem()}><Icon name="plus" size={13} />Concepto</button>
          {#each svc?.addons ?? [] as a}<button class="btn sm ghost" onclick={() => addItem(a.name, a.price, "addon")}>+ {a.name}{a.price ? ` · ${money(a.price)}` : ""}</button>{/each}
          {#each catAddons.filter((n: string) => !(svc?.addons ?? []).some((a: Row) => a.name === n)) as n}<button class="btn sm ghost" onclick={() => addItem(n, "", "addon")}>+ {n}</button>{/each}
        </div>
        <div class="row between" style="margin-top: 6px"><span class="muted">Total</span><b class="tot num">{money(total, editing.currency)}</b></div>
        <label class="field"><span>Condiciones</span><textarea class="input" rows="3" bind:value={editing.conditions}></textarea></label>
        <label class="field"><span>Notas internas (no se incluyen)</span><textarea class="input" rows="2" bind:value={editing.notes}></textarea></label>
        <div class="row" style="justify-content: flex-end">
          {#if editing.id}<button class="btn danger" onclick={() => remove(editing!)}><Icon name="trash" size={14} /></button>{/if}
          {#if editing.commission_id}<button class="btn" onclick={() => { const c = editing!.commission_id; editing = null; openCommission(c); }}>Ver comisión</button>
          {:else}<button class="btn" onclick={() => saveQuote(true)}><Icon name="briefcase" size={14} />Convertir en comisión</button>{/if}
          <button class="btn primary" onclick={() => saveQuote()}>Guardar</button>
        </div>
      </div>
      <div class="preview">
        <div class="row between"><h3 style="margin: 0">Vista previa</h3>
          <div class="row" style="gap: 4px">
            <button class="btn sm" disabled={!view} onclick={() => copy("es")}><Icon name="copy" size={13} />ES</button>
            <button class="btn sm" disabled={!view} onclick={() => copy("en")}><Icon name="copy" size={13} />EN</button>
            <button class="btn sm" disabled={!view} onclick={pdf}><Icon name="download" size={13} />PDF</button>
          </div>
        </div>
        {#if view}<pre class="txt">{editing.lang === "en" ? view.text_en : view.text_es}</pre>
        {:else}<p class="muted small">Guarda la cotización para generar el texto y el PDF.</p>{/if}
      </div>
    </div>
  {/if}
</Modal>

<Modal open={svcModal !== null} title={svcModal?.id ? "Editar servicio" : "Nuevo servicio"} width={720} onclose={() => (svcModal = null)}>
  {#if svcModal}
    <EntityForm name="services" value={svcModal} defaults={{ currency: app.settings.default_currency }} oncancel={() => (svcModal = null)}
      onsaved={async (r) => { await run(api.save("services", { id: r.id, addons: svcAddons.filter((a) => a.name.trim()).map((a) => ({ name: a.name, price: a.price || null })) })); svcModal = null; bump(); toast("Servicio guardado", "ok"); }}>
      {#snippet extra()}
        <h3>Complementos</h3>
        {#each svcAddons as a, i}
          <div class="item"><input class="input" placeholder="Animación adicional, Render 4K, Entrega urgente…" bind:value={a.name} /><input class="input num price" placeholder="Precio" bind:value={a.price} /><button type="button" class="icon-btn danger" onclick={() => (svcAddons = svcAddons.filter((_, j) => j !== i))}><Icon name="x" size={14} /></button></div>
        {/each}
        <div class="row wrap">
          <button type="button" class="btn sm" onclick={() => (svcAddons = [...svcAddons, { name: "", price: "" }])}><Icon name="plus" size={13} />Complemento</button>
          {#each ["Animación adicional", "Escenas adicionales", "Separación de capas", "Duración adicional", "Render en 2K", "Render en 4K", "Entrega urgente", "Revisiones adicionales"].filter((n) => !svcAddons.some((a) => a.name === n)) as n}
            <button type="button" class="btn sm ghost" onclick={() => (svcAddons = [...svcAddons, { name: n, price: "" }])}>+ {n}</button>
          {/each}
        </div>
      {/snippet}
    </EntityForm>
    {#if svcModal.id}<button class="btn danger sm" onclick={async () => { await run(api.del("services", svcModal!.id), "Servicio enviado a la papelera"); svcModal = null; bump(); }}><Icon name="trash" size={14} />Eliminar servicio</button>{/if}
  {/if}
</Modal>

{#if printing}
  {@const q = printing.quote}
  <div class="print-area">
    <div class="doc">
      <div class="dh"><div><div class="brand">{printing.owner || "MisterCommissions"}</div><div class="muted2">{T(q.lang, "Cotización", "Quote")} {q.code}</div></div><div class="right muted2">{T(q.lang, "Fecha", "Date")}: {date(today())}<br />{q.valid_until ? `${T(q.lang, "Válida hasta", "Valid until")}: ${date(q.valid_until)}` : ""}</div></div>
      <h1>{q.title}</h1>
      {#if printing.client}<p>{T(q.lang, "Cliente", "Client")}: <b>{printing.client}</b></p>{/if}
      {#if printing.service}<p class="muted2">{printing.service.name}{printing.service.duration_seconds ? ` · ${printing.service.duration_seconds}s` : ""}{printing.service.revisions !== null ? ` · ${printing.service.revisions} ${T(q.lang, "revisiones", "revisions")}` : ""}{printing.service.resolution ? ` · ${printing.service.resolution}` : ""}</p>{/if}
      <table><thead><tr><th>{T(q.lang, "Concepto", "Item")}</th><th class="r">{T(q.lang, "Cant.", "Qty")}</th><th class="r">{T(q.lang, "Precio", "Price")}</th><th class="r">Total</th></tr></thead>
        <tbody>{#each printing.lines as l}<tr><td>{l.label}</td><td class="r">{l.qty}</td><td class="r">{money(l.price, q.currency)}</td><td class="r">{money(l.total, q.currency)}</td></tr>{/each}</tbody>
        <tfoot><tr><td colspan="3" class="r"><b>Total</b></td><td class="r"><b>{money(printing.total, q.currency)}</b></td></tr>
          {#if printing.deposit !== "0.00"}<tr><td colspan="3" class="r">{T(q.lang, "Anticipo requerido", "Required deposit")} ({q.deposit_pct}%)</td><td class="r">{money(printing.deposit, q.currency)}</td></tr>{/if}</tfoot>
      </table>
      {#if q.conditions}<h3>{T(q.lang, "Condiciones", "Terms")}</h3><p class="pre">{q.conditions}</p>{/if}
      {#if printing.footer}<p class="pre muted2">{printing.footer}</p>{/if}
    </div>
  </div>
{/if}

<style>
  .svc { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 12px; }
  .sc { display: flex; flex-direction: column; gap: 4px; text-align: left; cursor: pointer; color: inherit; font: inherit; }
  .sc:hover { border-color: var(--line-strong); }
  .sc .value { font-size: 22px; }
  .qe { display: grid; grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr); gap: 18px; }
  .item { display: grid; grid-template-columns: 1fr 64px 110px 28px; gap: 6px; align-items: center; margin-bottom: 6px; }
  .tot { font-size: 20px; font-weight: 300; }
  .preview { display: flex; flex-direction: column; gap: 10px; min-width: 0; }
  .txt { margin: 0; padding: 14px; border-radius: 10px; background: var(--surface-2); border: 1px solid var(--line); white-space: pre-wrap; font: 13px/1.55 var(--font); user-select: text; max-height: 520px; overflow: auto; }
  .print-area { display: none; }
  .doc { font: 12pt/1.5 "Segoe UI", sans-serif; color: #111; padding: 0; }
  .doc .dh { display: flex; justify-content: space-between; border-bottom: 2px solid #2f6bff; padding-bottom: 10px; margin-bottom: 18px; }
  .doc .brand { font-size: 18pt; font-weight: 700; }
  .doc h1 { font-size: 20pt; margin: 0 0 8px; }
  .doc .muted2 { color: #555; }
  .doc table { width: 100%; border-collapse: collapse; margin: 14px 0; }
  .doc th, .doc td { padding: 7px 6px; border-bottom: 1px solid #ddd; text-align: left; }
  .doc th { font-size: 10pt; color: #555; }
  .doc .r { text-align: right; }
  .doc .pre { white-space: pre-wrap; }
</style>
