<script lang="ts">
  import { api, type Row } from "../api";
  import { app, run, bump, toast } from "../state.svelte";
  import { money, date } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";

  let profiles: Row[] = $state([]);
  let fx: any = $state(null);
  let f = $state({ mode: "receive", profile_id: 0 as number, amount: "100", currency: "USD", international: true, convert: false, rate: "", deposit_pct: "50", observed_rate: "" });
  let res: any = $state(null);
  let conv = $state({ amount: "100", from: "USD", rate: "" });
  let convRes: any = $state(null);
  let manual = $state({ rate: "", kind: "manual" });
  let editProfile: Row | null = $state(null);
  let showProfiles = $state(false);
  async function copy(v: string) {
    try { await navigator.clipboard.writeText(String(v)); toast("Copiado", "ok"); } catch { toast("No se pudo copiar", "error"); }
  }
  let busy = $state(false);

  $effect(() => {
    app.version;
    api.list("fee_profiles", { limit: 100 }).then((p) => { profiles = p.rows; if (!f.profile_id && p.rows[0]) f.profile_id = p.rows[0].id; });
    api.call("fx_status").then((r) => (fx = r));
  });

  let t: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const req = { ...f, rate: f.rate || null, observed_rate: f.observed_rate || null };
    clearTimeout(t);
    if (!req.amount || !req.profile_id) return;
    t = setTimeout(async () => {
      try { res = await api.call("paypal_calc", { req }); } catch (e) { res = { error: String(e) }; }
    }, 180);
  });
  $effect(() => {
    const a = { ...conv, rate: conv.rate || null };
    if (!a.amount) return;
    api.call("fx_convert", a).then((r) => (convRes = r)).catch((e) => (convRes = { error: String(e) }));
  });

  async function refresh() {
    busy = true;
    const r = await run(api.call("fx_refresh"), "Tipo de cambio actualizado");
    if (r) { fx = r; bump(); }
    busy = false;
  }
  async function setManual() {
    const r = await run(api.call("fx_set", { rate: manual.rate, kind: manual.kind, date: null }), "Tipo de cambio registrado");
    if (r) { fx = r; manual.rate = ""; bump(); }
  }
  const profile = $derived(profiles.find((p) => p.id === f.profile_id));
  const other = $derived(f.currency === "USD" ? "MXN" : "USD");
  const MODES: [string, string][] = [["receive", "¿Cuánto recibo?"], ["charge", "¿Cuánto cobro?"], ["split", "Anticipo + resto"], ["compare", "Comparar métodos"], ["fx", "Impacto de conversión"]];
</script>

<div class="head">
  <h1>Calculadora</h1>
  <p class="muted">Comisiones de PayPal y conversión entre pesos y dólares. Son estimaciones: el importe real lo confirma tu cuenta.</p>
</div>

<div class="calc">
  <section class="card col">
    <div class="row between wrap">
      <div class="seg">
        <button class:on={f.mode === "receive"} onclick={() => (f.mode = "receive")}>¿Cuánto recibo?</button>
        <button class:on={f.mode === "charge"} onclick={() => (f.mode = "charge")}>¿Cuánto cobro?</button>
      </div>
      <select class="select sm more" value={["receive", "charge"].includes(f.mode) ? "" : f.mode} onchange={(e) => e.currentTarget.value && (f.mode = e.currentTarget.value)}>
        <option value="">Más cálculos…</option><option value="split">Anticipo y resto</option><option value="compare">Comparar métodos de pago</option><option value="fx">Pérdida por conversión</option>
      </select>
    </div>
    <label class="field"><span>{f.mode === "charge" ? "Quiero recibir" : f.mode === "split" ? "Total de la comisión" : f.mode === "fx" ? "Cantidad a convertir" : "El cliente paga"}</span>
      <div class="row"><input class="input num big" inputmode="decimal" bind:value={f.amount} /><div class="seg">{#each ["USD", "MXN"] as c}<button class:on={f.currency === c} onclick={() => (f.currency = c)}>{c}</button>{/each}</div></div></label>
    {#if f.mode !== "fx"}
      <label class="check"><input type="checkbox" class="toggle" bind:checked={f.international} />El cliente paga desde fuera de México</label>
      <label class="check"><input type="checkbox" class="toggle" bind:checked={f.convert} />Recibirlo convertido a {other}</label>
    {/if}
    {#if f.mode === "split"}<label class="field"><span>Anticipo (%)</span><input class="input num" bind:value={f.deposit_pct} /></label>{/if}
    {#if f.mode === "fx"}<label class="field"><span>Tipo que aplicó PayPal (opcional)</span><input class="input num" bind:value={f.observed_rate} placeholder="p. ej. 18.85" /></label>{/if}

    <div class="result">
      {#if res?.error}<p class="err small">{res.error}</p>
      {:else if res}
        {#if f.mode === "receive" || f.mode === "charge"}
          {@const b = res.result}
          {@const main = f.mode === "charge" ? [b.gross, b.currency] : [b.receive, b.receive_currency]}
          <span class="muted small">{f.mode === "charge" ? `Cobra esto para recibir ${money(b.receive, b.receive_currency)}` : "Te llegarán"}</span>
          <div class="out-row"><span class="out">{money(main[0], main[1])}</span><button class="icon-btn" title="Copiar" onclick={() => copy(main[0])}><Icon name="copy" size={15} /></button></div>
          <details>
            <summary class="small muted">Ver desglose ({b.effective_pct} % de comisión total)</summary>
            <div class="kv"><span>El cliente paga</span><b>{money(b.gross, b.currency)}</b></div>
            <div class="kv"><span>Comisión ({b.pct} %) y fija</span><span>−{money(String((parseFloat(b.pct_fee) + parseFloat(b.fixed_fee)).toFixed(2)))}</span></div>
            <div class="kv"><span>IVA de la comisión</span><span>−{money(b.vat)}</span></div>
            <div class="kv"><span>Neto en {b.currency}</span><b>{money(b.net, b.currency)}</b></div>
            {#if b.conversion}<div class="kv"><span>Convertido a {b.conversion.applied_rate} por dólar</span><b>{money(b.receive, b.receive_currency)}</b></div>{/if}
          </details>
        {:else if f.mode === "split"}
          {@const x = res.result}
          <span class="muted small">Cobrar en dos pagos te cuesta</span>
          <div class="out-row"><span class="out">{money(x.extra_cost, x.single.receive_currency)} más</span></div>
          <div class="kv"><span>Anticipo de {money(x.deposit.gross, x.deposit.currency)}</span><span>recibes {money(x.deposit.receive, x.deposit.receive_currency)}</span></div>
          <div class="kv"><span>Resto de {money(x.rest.gross, x.rest.currency)}</span><span>recibes {money(x.rest.receive, x.rest.receive_currency)}</span></div>
        {:else if f.mode === "compare"}
          {#each res.result as r}<div class="kv"><span class="ellipsis" title={r.profile.name}>{r.profile.name}</span><b>{money(r.result.receive, r.result.receive_currency)}</b></div>{/each}
        {:else}
          {@const x = res.result}
          <span class="muted small">Pierdes por la conversión</span>
          <div class="out-row"><span class="out">{money(x.difference, x.to)}</span></div>
          <span class="small muted">{x.difference_pct} % menos que al tipo de referencia ({x.reference_rate}).</span>
        {/if}
      {/if}
    </div>
    <p class="tiny muted">Tarifas: {profile?.name ?? "sin perfil"}. <button class="lnk" onclick={() => (showProfiles = true)}>Ver o editar tarifas</button></p>
  </section>

  <section class="card col">
    <h2>Pesos y dólares</h2>
    <div class="row"><input class="input num big" inputmode="decimal" bind:value={conv.amount} /><div class="seg">{#each ["USD", "MXN"] as c}<button class:on={conv.from === c} onclick={() => (conv.from = c)}>{c}</button>{/each}</div>
      <button class="icon-btn" title="Invertir" onclick={() => { conv.from = conv.from === "USD" ? "MXN" : "USD"; if (convRes?.result) conv.amount = convRes.result; }}><Icon name="swap" /></button></div>
    <div class="result">
      {#if convRes?.error}<p class="err small">{convRes.error}</p>
      {:else if convRes}
        <span class="muted small">Equivale a</span>
        <div class="out-row"><span class="out">{money(convRes.result, convRes.to)}</span><button class="icon-btn" title="Copiar" onclick={() => copy(convRes.result)}><Icon name="copy" size={15} /></button></div>
        <span class="small muted">1 dólar = {convRes.rate} pesos{fx?.effective ? `, ${fx.effective.kind === "manual" ? "tipo manual" : "referencia del BCE"} del ${date(fx.effective.date)}` : ""}</span>
      {/if}
    </div>
    <details>
      <summary class="small muted">Actualizar o fijar el tipo de cambio</summary>
      <div class="col" style="gap: 8px; margin-top: 8px">
        <button class="btn sm" disabled={busy} onclick={refresh}><Icon name="refresh" size={13} />{busy ? "Consultando…" : "Traer el tipo de hoy"}</button>
        <div class="row"><input class="input num" placeholder="Tipo manual, p. ej. 19.50" bind:value={manual.rate} /><select class="select" style="width: 150px" bind:value={manual.kind}><option value="manual">Manual</option><option value="paypal">El de PayPal</option></select><button class="btn" onclick={setManual}>Guardar</button></div>
        <label class="field"><span>Usar otro tipo solo para este cálculo</span><input class="input num" bind:value={conv.rate} placeholder={fx?.effective?.rate ?? ""} /></label>
        <p class="tiny muted">Cada pago guarda el tipo con el que se registró; cambiarlo aquí no altera ingresos anteriores.</p>
      </div>
    </details>
  </section>
</div>

<Modal open={showProfiles} title="Tarifas de cobro" width={620} onclose={() => (showProfiles = false)}>
  <div class="col">
    {#each profiles as p (p.id)}
      <button class="prof" onclick={() => { showProfiles = false; editProfile = p; }}>
        <b>{p.name}</b><span class="small muted">{p.pct} % + {money(p.fixed_mxn)} MXN o {money(p.fixed_usd)} USD fijo; internacional +{p.intl_pct} %; conversión {p.fx_pct} %; IVA {p.vat_pct} %</span>
      </button>
    {/each}
    <div class="row between"><button class="lnk small" onclick={() => run(api.call("open_url", { url: "https://www.paypal.com/mx/webapps/mpp/fees-merchant" }))}>Tarifas oficiales de PayPal México</button><button class="btn sm" onclick={() => { showProfiles = false; editProfile = {}; }}><Icon name="plus" size={13} />Añadir método</button></div>
  </div>
</Modal>

<Modal open={editProfile !== null} title={editProfile?.id ? "Editar perfil de tarifas" : "Nuevo perfil de tarifas"} width={680} onclose={() => (editProfile = null)}>
  {#if editProfile}
    <EntityForm name="fee_profiles" value={editProfile} defaults={{ method: "paypal" }} oncancel={() => (editProfile = null)} onsaved={() => { editProfile = null; toast("Perfil guardado", "ok"); }} />
    {#if editProfile.id}<button class="btn danger sm" onclick={async () => { await run(api.del("fee_profiles", editProfile!.id), "Perfil enviado a la papelera"); editProfile = null; bump(); }}><Icon name="trash" size={14} />Eliminar</button>{/if}
  {/if}
</Modal>

<style>
  .head { display: flex; flex-direction: column; gap: 4px; margin-bottom: 18px; }
  .head p { margin: 0; }
  h1 { font-size: 26px; font-weight: 600; letter-spacing: -0.02em; }
  h2 { font-size: 13px; font-weight: 600; color: var(--text-2); margin: 0; }
  .calc { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; align-items: start; max-width: 1100px; }
  .card { padding: 18px; gap: 12px; }
  .more { width: auto; }
  .big { font-size: 18px; height: 40px; }
  .result { display: flex; flex-direction: column; gap: 4px; padding: 14px 0 4px; border-top: 1px solid var(--line); min-height: 96px; }
  .out-row { display: flex; align-items: center; gap: 8px; }
  .out { font-size: 34px; font-weight: 600; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
  .kv { display: flex; justify-content: space-between; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--line); font-size: 13px; }
  .err { color: var(--red); margin: 0; }
  details summary { cursor: pointer; margin-top: 6px; }
  .lnk { border: 0; background: none; padding: 0; color: var(--blue-2); cursor: pointer; font: inherit; }
  .prof { display: flex; flex-direction: column; gap: 2px; padding: 10px; border: 1px solid var(--line); border-radius: 10px; background: var(--surface-2); color: inherit; text-align: left; cursor: pointer; }
  .prof:hover { border-color: var(--line-strong); }
  @media (max-width: 1000px) { .calc { grid-template-columns: 1fr; } }
</style>
