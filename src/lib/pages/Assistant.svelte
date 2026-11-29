<script lang="ts">
  import { api, all, type Row } from "../api";
  import { app, run, bump, go, openCommission, toast, opts } from "../state.svelte";
  import Icon from "../components/Icon.svelte";
  import ListInput from "../components/ListInput.svelte";
  import AgentBar from "../components/AgentBar.svelte";
  import { agent, openRun, approve, reject, md, TOOL_LABEL } from "../agent.svelte";
  import { dateTime } from "../fmt";

  let status: any = $state(null);
  let tab = $state<"agent" | "import" | "actions" | "usage">(app.pageArgs.commission ? "actions" : "agent");
  let runs: Row[] = $state([]);
  let proposals: Row[] = $state([]);
  let text = $state("");
  let image = $state<string | null>(null);
  let busy = $state(false);
  let out: any = $state(null);
  let form: Row | null = $state(null);
  let dupes: Row[] = $state([]);
  let clientChoice = $state<string | number>("new");
  let useTemplate = $state(false);
  let commissions: Row[] = $state([]);
  let act = $state({ commission: (app.pageArgs.commission ?? "") as string | number, action: "summary", text: "", lang: "es" });
  let actOut: any = $state(null);
  let requests: Row[] = $state([]);

  $effect(() => {
    app.version;
    api.call("ai_status").then((s) => (status = s));
    all("commissions", { filters: { archived: false }, order: "id", desc: true }).then((r) => (commissions = r));
    api.list("ai_requests", { limit: 100 }).then((p) => (requests = p.rows));
    api.list("ai_runs", { limit: 60 }).then((p) => (runs = p.rows));
    api.list("ai_actions", { filters: { status: "proposed" }, limit: 200 }).then((p) => (proposals = p.rows));
  });

  function onPaste(e: ClipboardEvent) {
    const f = [...(e.clipboardData?.files ?? [])].find((x) => x.type.startsWith("image/"));
    if (f) { e.preventDefault(); readImage(f); }
  }
  function readImage(f: File) {
    if (f.size > 5 * 1024 * 1024) return toast("La imagen supera 5 MB", "error");
    const r = new FileReader();
    r.onload = () => (image = String(r.result));
    r.readAsDataURL(f);
  }

  async function analyze() {
    busy = true;
    out = null;
    form = null;
    try {
      out = await api.call("ai_extract", { text, image });
      const x = out.data;
      const c = x.commission;
      form = {
        client: { name: x.client.name ?? "", discord: x.client.discord ?? "", email: x.client.email ?? "", vgen: x.client.platform === "vgen" ? x.client.name ?? "" : "" },
        title: c.title ?? "", category_id: c.category_id ?? x.analysis.suggested_category_id ?? "", subcategory: c.subcategory ?? "",
        description: [c.summary, c.description, c.deliverables.length ? `Entregables: ${c.deliverables.join(", ")}` : "",
          c.duration_seconds ? `Duración: ${c.duration_seconds} s` : "", c.resolution ? `Resolución: ${c.resolution}` : "", c.fps ? `FPS: ${c.fps}` : ""].filter(Boolean).join("\n"),
        price: c.budget.amount ?? "", currency: c.budget.currency && c.budget.currency !== "OTHER" ? c.budget.currency : app.settings.default_currency,
        due_date: c.deadline ?? "", priority: c.priority ?? "normal", revisions_included: c.revision_count ?? "", refs: c.references, tasks: c.tasks,
        notes: x.payment.payment_claimed ? `El cliente afirma haber pagado (${x.payment.evidence ?? "sin evidencia"}). NO confirmado.` : "",
      };
      useTemplate = !c.tasks.length;
      dupes = await api.call("client_duplicates", { id: null, name: form.client.name, discord: form.client.discord, email: form.client.email, vgen: form.client.vgen });
      clientChoice = dupes[0]?.id ?? (form.client.name ? "new" : "none");
      bump();
    } catch (e) {
      toast(String(e), "error");
    } finally {
      busy = false;
    }
  }

  const inferred = (path: string) => out?.data.analysis.inferred_fields.some((f: string) => f.includes(path));

  async function commit() {
    if (!form) return;
    const commission: Row = {
      title: form.title, category_id: form.category_id || null, subcategory: form.subcategory || null, description: form.description || null,
      price: form.price || null, currency: form.currency, due_date: form.due_date || null, priority: form.priority, status: "received",
      revisions_included: form.revisions_included === "" ? null : form.revisions_included, refs: form.refs, notes: form.notes || null,
    };
    const payload: Row = { commission, tasks: form.tasks, use_template: useTemplate };
    if (clientChoice !== "new" && clientChoice !== "none") payload.client_id = Number(clientChoice);
    else if (clientChoice === "new") payload.client = { name: form.client.name, discord: form.client.discord || null, email: form.client.email || null, vgen: form.client.vgen || null };
    const id = await run(api.call<number>("ai_import_commit", { payload }), "Comisión creada a partir de la importación");
    if (id) { bump(); form = null; out = null; text = ""; image = null; openCommission(id); }
  }

  async function assist() {
    busy = true;
    actOut = null;
    try {
      actOut = await api.call("ai_assist", { action: act.action, commissionId: act.commission ? Number(act.commission) : null, text: act.text || null, lang: act.lang });
      bump();
    } catch (e) {
      toast(String(e), "error");
    } finally {
      busy = false;
    }
  }
  const ACTIONS: [string, string, boolean][] = [
    ["summary", "Resumir la comisión", false], ["organize", "Organizar instrucciones del cliente", false], ["checklist", "Generar checklist", false],
    ["estimate", "Sugerir tiempos de producción", false], ["delays", "Detectar posibles retrasos", false], ["update", "Mensaje de actualización", false],
    ["deposit", "Solicitud de anticipo", false], ["delivery", "Mensaje de entrega", false], ["translate", "Traducir mensaje", true],
    ["reply", "Respuesta profesional", true], ["scope", "Detectar cambios de alcance", true],
  ];
  const needsText = $derived(ACTIONS.find((a) => a[0] === act.action)?.[2]);
  const spentPct = $derived(status ? Math.min(100, (parseFloat(status.month_spent) / Math.max(0.0001, parseFloat(status.limit))) * 100) : 0);
</script>

<div class="page-head">
  <div><h1>Agente IA</h1><p>Administra la app por ti: escribe instrucciones normales y el agente consulta, crea, actualiza y planifica. Nunca paga, confirma pagos ni envía mensajes; lo sensible espera tu aprobación.</p></div>
  <div class="seg">
    <button class:on={tab === "agent"} onclick={() => (tab = "agent")}>Agente</button>
    <button class:on={tab === "import"} onclick={() => (tab = "import")}>Importación revisada</button>
    <button class:on={tab === "actions"} onclick={() => (tab = "actions")}>Acciones</button>
    <button class:on={tab === "usage"} onclick={() => (tab = "usage")}>Consumo</button>
  </div>
</div>

{#if status && !status.has_key}
  <div class="alert blue" style="margin-bottom: 12px"><Icon name="shield" /><div class="grow small">Configura tu API key gratuita de Google Gemini para usar el asistente. Se guarda en el Administrador de credenciales del sistema, nunca en archivos. El resto de MisterCommissions funciona sin ella.</div><button class="btn sm" onclick={() => go("settings", { tab: "ai" })}>Configurar</button></div>
{/if}

{#if tab === "agent"}
  <AgentBar big />
  <div class="row wrap small" style="margin: 10px 0">
    <span class="muted">Modo:</span>
    <div class="seg">
      {#each [["automatic", "Automático"], ["supervised", "Supervisado"], ["assisted", "Asistido"]] as [k, l]}
        <button class:on={(app.settings.autonomy ?? "automatic") === k} onclick={async () => { await run(api.call("settings_set", { key: "autonomy", value: k })); app.settings.autonomy = k; bump(); }}>{l}</button>
      {/each}
    </div>
    <span class="tiny muted">{(app.settings.autonomy ?? "automatic") === "automatic" ? "Ejecuta lo rutinario; precios, fechas prometidas y cancelaciones esperan tu aprobación." : (app.settings.autonomy === "supervised" ? "Presenta un plan de acciones agrupadas para aprobarlo de una vez." : "Propone cada acción y espera tu confirmación.")}</span>
  </div>
  {#if proposals.length}
    <div class="card" style="margin-bottom: 12px">
      <div class="row between"><h3 style="margin: 0">Pendiente de tu aprobación</h3>
        <div class="row"><button class="btn sm ghost" onclick={() => reject(proposals.map((p) => p.id))}>Descartar todo</button><button class="btn sm primary" onclick={() => approve(proposals.map((p) => p.id))}>Aprobar todo ({proposals.length})</button></div></div>
      {#each proposals as p (p.id)}
        <div class="pr">
          <div class="grow" style="min-width: 0"><b class="small">{TOOL_LABEL[p.tool] ?? p.tool}</b><div class="tiny muted ellipsis">{p.reason ?? ""} · {JSON.stringify(p.args)}</div></div>
          <button class="btn sm ghost" onclick={() => openRun(p.run_id)}>Contexto</button>
          <button class="btn sm primary" onclick={() => approve([p.id])}>Aprobar</button>
          <button class="btn sm ghost" onclick={() => reject([p.id])}>Descartar</button>
        </div>
      {/each}
    </div>
  {/if}
  <div class="runs">
    {#each runs as r (r.id)}
      <button class="card runc" onclick={() => openRun(r.id)}>
        <div class="row between"><span class="small"><b>{r.source === "chat" ? "Tú" : r.source}</b> <span class="muted">· {dateTime(r.created_at)}</span></span>
          <span class="chip {r.status === 'done' ? 'green' : r.status === 'needs_approval' ? 'amber' : r.status === 'error' ? 'red' : 'blue'}">{r.status === "done" ? "Hecho" : r.status === "needs_approval" ? "Por aprobar" : r.status === "error" ? "Error" : "En curso"}</span></div>
        <div class="small ellipsis">{r.input}</div>
        {#if r.summary}<div class="md tiny muted clamp">{@html md(r.summary)}</div>{:else if r.error}<div class="tiny" style="color: var(--red)">{r.error}</div>{/if}
      </button>
    {:else}<div class="empty"><Icon name="sparkles" size={28} /><span>Escribe tu primera instrucción: «Agéndame un lyric video para el 20 de diciembre, son 80 dólares y dura 3 minutos».</span></div>{/each}
  </div>
{:else if tab === "import"}
  <div class="imp">
    <div class="card col">
      <h3 style="margin: 0">Pega la solicitud</h3>
      <textarea class="input" rows="14" bind:value={text} onpaste={onPaste} placeholder="Conversación de Discord, solicitud de VGen, correo, brief o notas desordenadas (español o inglés). También puedes pegar una captura de pantalla."></textarea>
      {#if image}
        <div class="row"><img src={image} alt="Captura adjunta" class="thumb" /><button class="btn sm ghost" onclick={() => (image = null)}>Quitar imagen</button></div>
      {:else}
        <label class="btn sm ghost" style="align-self: flex-start"><Icon name="image" size={14} />Adjuntar captura<input type="file" accept="image/png,image/jpeg,image/webp" hidden onchange={(e) => { const f = e.currentTarget.files?.[0]; if (f) readImage(f); }} /></label>
      {/if}
      <div class="row between">
        <span class="tiny muted">El texto se trata como datos no confiables y solo se envía este contenido más la lista de categorías. Resultados idénticos salen de la caché local.</span>
        <button class="btn primary" disabled={busy || (!text.trim() && !image) || !status?.has_key} onclick={analyze}><Icon name="sparkles" size={14} />{busy ? "Analizando…" : "Analizar"}</button>
      </div>
    </div>

    <div class="card col">
      {#if !form}
        <div class="empty"><Icon name="sparkles" size={28} /><span>Los campos extraídos aparecerán aquí para que los revises antes de guardar.</span></div>
      {:else}
        <div class="row between"><h3 style="margin: 0">Revisa antes de guardar</h3>
          <span class="tiny muted">{out.usage.cached ? "desde caché · $0" : `${out.usage.prompt_tokens + out.usage.completion_tokens} tokens · $${out.usage.cost} USD${out.usage.cost_estimated ? " (estimado)" : ""}`}{out.data.analysis.confidence !== null ? ` · confianza ${Math.round(out.data.analysis.confidence * 100)}%` : ""}</span></div>
        {#each out.warnings as w}<div class="alert small">{w}</div>{/each}
        {#if out.data.payment.payment_claimed}<div class="alert red small">El texto afirma un pago ({out.data.payment.evidence ?? "sin detalle"}). No se registra ningún pago: verifícalo y regístralo tú en la pestaña Pagos.</div>{/if}

        <h4>Cliente</h4>
        <div class="grid g2">
          <label class="field"><span>Asociar a</span>
            <select class="select" bind:value={clientChoice}>
              {#each dupes as d (d.id)}<option value={d.id}>Existente: {d.name} (coincide {d.reasons.join(", ")})</option>{/each}
              <option value="new">Crear cliente nuevo</option><option value="none">Sin cliente</option>
            </select></label>
          {#if clientChoice === "new"}
            <label class="field"><span>Nombre o alias {#if inferred("client.name")}<i class="sug">sugerido</i>{/if}</span><input class="input" bind:value={form.client.name} /></label>
            <label class="field"><span>Discord</span><input class="input" bind:value={form.client.discord} /></label>
            <label class="field"><span>Correo</span><input class="input" bind:value={form.client.email} /></label>
          {/if}
        </div>
        <h4>Comisión</h4>
        <div class="grid g2">
          <label class="field" style="grid-column: 1/-1"><span>Nombre del proyecto <b class="req">*</b></span><input class="input" bind:value={form.title} /></label>
          <label class="field"><span>Categoría {#if !out.data.commission.category_id && out.data.analysis.suggested_category_id}<i class="sug">sugerida</i>{/if}</span>
            <select class="select" bind:value={form.category_id}><option value="">—</option>{#each app.categories as c (c.id)}<option value={c.id}>{c.name}</option>{/each}</select>
            {#if out.data.analysis.suggested_new_category}<span class="tiny muted">Sugiere una categoría nueva: «{out.data.analysis.suggested_new_category}» (créala en Configuración si la quieres).</span>{/if}</label>
          <label class="field"><span>Subcategoría</span><input class="input" bind:value={form.subcategory} /></label>
          <label class="field"><span>Presupuesto {#if inferred("budget")}<i class="sug">sugerido</i>{/if}</span><div class="row"><input class="input num" bind:value={form.price} placeholder="sin dato" /><select class="select" style="width: 90px" bind:value={form.currency}><option>USD</option><option>MXN</option></select></div></label>
          <label class="field"><span>Fecha de entrega {#if inferred("deadline")}<i class="sug">deducida</i>{/if}</span><input class="input" type="date" bind:value={form.due_date} /></label>
          <label class="field"><span>Prioridad</span><select class="select" bind:value={form.priority}>{#each opts("commissions", "priority") as [k, l]}<option value={k}>{l}</option>{/each}</select></label>
          <label class="field"><span>Revisiones incluidas</span><input class="input num" bind:value={form.revisions_included} /></label>
          <label class="field" style="grid-column: 1/-1"><span>Descripción y especificaciones</span><textarea class="input" rows="5" bind:value={form.description}></textarea></label>
          <label class="field" style="grid-column: 1/-1"><span>Referencias</span><ListInput bind:value={form.refs} links /></label>
          <label class="field" style="grid-column: 1/-1"><span>Notas privadas</span><textarea class="input" rows="2" bind:value={form.notes}></textarea></label>
        </div>
        <h4>Tareas</h4>
        <label class="check small"><input type="checkbox" class="toggle" bind:checked={useTemplate} />Usar la plantilla de la categoría en lugar de las tareas sugeridas</label>
        {#if !useTemplate}<ListInput bind:value={form.tasks} />{/if}

        {#if out.data.analysis.missing_fields.length || out.data.analysis.questions.length || out.data.analysis.ambiguities.length}
          <div class="qa">
            {#if out.data.analysis.missing_fields.length}<p class="small"><b>Falta:</b> {out.data.analysis.missing_fields.join(", ")}</p>{/if}
            {#if out.data.analysis.ambiguities.length}<p class="small"><b>Ambigüedades:</b> {out.data.analysis.ambiguities.join(" · ")}</p>{/if}
            {#if out.data.analysis.questions.length}
              <div class="row between"><b class="small">Preguntas sugeridas para el cliente</b><button class="btn sm ghost" onclick={() => { navigator.clipboard.writeText(out.data.analysis.questions.map((q: string) => `• ${q}`).join("\n")); toast("Preguntas copiadas", "ok"); }}><Icon name="copy" size={13} />Copiar</button></div>
              <ul>{#each out.data.analysis.questions as q}<li class="small">{q}</li>{/each}</ul>
            {/if}
          </div>
        {/if}
        <div class="row" style="justify-content: flex-end">
          <button class="btn ghost" onclick={() => { form = null; out = null; }}>Descartar</button>
          <button class="btn primary" disabled={!form.title.trim()} onclick={commit}>Crear comisión</button>
        </div>
      {/if}
    </div>
  </div>
{:else if tab === "actions"}
  <div class="imp">
    <div class="card col">
      <label class="field"><span>Comisión</span><select class="select" bind:value={act.commission}><option value="">— (solo texto)</option>{#each commissions as c (c.id)}<option value={c.id}>{c.code} · {c.title}</option>{/each}</select></label>
      <div class="acts">{#each ACTIONS as [k, l]}<button class="btn sm" class:primary={act.action === k} onclick={() => (act.action = k)}>{l}</button>{/each}</div>
      <label class="field"><span>{needsText ? "Mensaje del cliente o texto (obligatorio)" : "Instrucciones adicionales (opcional)"}</span><textarea class="input" rows="7" bind:value={act.text}></textarea></label>
      <div class="row between">
        <div class="seg"><button class:on={act.lang === "es"} onclick={() => (act.lang = "es")}>Español</button><button class:on={act.lang === "en"} onclick={() => (act.lang = "en")}>English</button></div>
        <button class="btn primary" disabled={busy || !status?.has_key} onclick={assist}><Icon name="sparkles" size={14} />{busy ? "Generando…" : "Generar"}</button>
      </div>
      <p class="tiny muted">Se envía solo el contexto mínimo de la comisión (sin correos, Discord ni notas privadas; los importes únicamente en acciones que los necesitan).</p>
    </div>
    <div class="card col">
      {#if actOut}
        <div class="row between"><span class="tiny muted">{actOut.usage.cached ? "desde caché · $0" : `${actOut.usage.prompt_tokens + actOut.usage.completion_tokens} tokens · $${actOut.usage.cost} USD`}</span>
          <button class="btn sm" onclick={() => { navigator.clipboard.writeText(actOut.text); toast("Copiado", "ok"); }}><Icon name="copy" size={13} />Copiar</button></div>
        <pre class="txt">{actOut.text}</pre>
        <p class="tiny muted">Sugerencia generada por IA: revísala antes de enviarla. MisterCommissions no envía mensajes.</p>
      {:else}<div class="empty"><Icon name="send" size={26} /><span>El borrador aparecerá aquí.</span></div>{/if}
    </div>
  </div>
{:else}
  {#if status}
    <div class="grid g3">
      <div class="card kpi"><span class="label">Gasto de este mes</span><span class="value">${status.month_spent}</span><span class="sub">de ${status.limit} USD · {status.month_requests} solicitudes</span><div class="progress orange" style="margin-top: 8px"><i style="width: {spentPct}%"></i></div></div>
      <div class="card kpi"><span class="label">Modelo</span><span class="value" style="font-size: 16px">{status.model}</span><span class="sub">vía {status.provider === "gemini" ? "Google Gemini (gratis)" : "OpenRouter"}</span></div>
      <div class="card kpi"><span class="label">Tokens (últimas 100)</span><span class="value">{requests.reduce((s, r) => s + r.prompt_tokens + r.completion_tokens, 0).toLocaleString("es-MX")}</span><span class="sub">{requests.filter((r) => r.cached).length} desde caché</span></div>
    </div>
  {/if}
  <div class="table" style="margin-top: 12px">
    <div class="thead" style="grid-template-columns: 150px 120px 1fr 110px 110px 90px"><span>Fecha</span><span>Acción</span><span>Resultado</span><span class="right">Tokens</span><span class="right">Costo USD</span><span></span></div>
    {#each requests as r (r.id)}
      <div class="trow" style="grid-template-columns: 150px 120px 1fr 110px 110px 90px; cursor: default">
        <span class="small">{r.created_at.replace("T", " ").slice(0, 16)}</span><span class="small">{r.action}</span>
        <span class="small ellipsis" class:err={!r.ok}>{r.ok ? "Correcta" : r.error}</span>
        <span class="right num small">{r.prompt_tokens + r.completion_tokens}</span>
        <span class="right num small">{r.cost ?? "—"}{r.cost_estimated ? "*" : ""}</span>
        <span class="right">{#if r.cached}<span class="chip teal">caché</span>{/if}</span>
      </div>
    {:else}<div class="empty small">Sin solicitudes.</div>{/each}
  </div>
  <p class="tiny muted">* con Gemini en el nivel gratuito el costo es 0; con OpenRouter es estimado cuando no lo informa. Ajusta el límite mensual en Configuración › IA.</p>
{/if}

<style>
  .imp { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.1fr); gap: 12px; align-items: start; }
  .thumb { max-height: 90px; border-radius: 6px; border: 1px solid var(--line); }
  h4 { margin: 8px 0 0; font-size: 12px; color: var(--muted); text-transform: uppercase; letter-spacing: 0.04em; }
  .sug { font-style: normal; font-size: 10.5px; color: var(--orange); margin-left: 4px; }
  .qa { padding: 10px 12px; border-radius: 8px; background: var(--surface-2); }
  .qa p { margin: 0 0 6px; }
  .qa ul { margin: 4px 0 0; padding-left: 18px; }
  .acts { display: flex; flex-wrap: wrap; gap: 6px; }
  .txt { margin: 0; white-space: pre-wrap; font: 13px/1.55 var(--font); user-select: text; padding: 12px; border-radius: 8px; background: var(--surface-2); max-height: 560px; overflow: auto; }
  .err { color: var(--red); }
  .pr { display: flex; align-items: center; gap: 8px; padding: 7px 0; border-bottom: 1px solid var(--line); }
  .runs { display: grid; grid-template-columns: repeat(auto-fill, minmax(320px, 1fr)); gap: 10px; }
  .runc { display: flex; flex-direction: column; gap: 6px; text-align: left; color: inherit; font: inherit; cursor: pointer; }
  .runc:hover { border-color: var(--line-strong); }
  .clamp { max-height: 74px; overflow: hidden; }
  @media (max-width: 1100px) { .imp { grid-template-columns: 1fr; } }
</style>
