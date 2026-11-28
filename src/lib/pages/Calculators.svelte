<script lang="ts">
  import { api, type Row } from "../api";
  import { app, run, bump, toast } from "../state.svelte";
  import { money, date, dateTime } from "../fmt";
  import Icon from "../components/Icon.svelte";
  import Modal from "../components/Modal.svelte";
  import EntityForm from "../components/EntityForm.svelte";

  let tab = $state<"paypal" | "fx" | "profiles">("paypal");
  let profiles: Row[] = $state([]);
  let fx: any = $state(null);
  let history: Row[] = $state([]);
  let f = $state({ mode: "receive", profile_id: 0 as number, amount: "100", currency: "USD", international: true, convert: false, rate: "", deposit_pct: "50", observed_rate: "" });
  let res: any = $state(null);
  let conv = $state({ amount: "100", from: "USD", rate: "" });
  let convRes: any = $state(null);
  let manual = $state({ rate: "", kind: "manual" });
  let editProfile: Row | null = $state(null);
  let busy = $state(false);

  $effect(() => {
    app.version;
    api.list("fee_profiles", { limit: 100 }).then((p) => { profiles = p.rows; if (!f.profile_id && p.rows[0]) f.profile_id = p.rows[0].id; });
    api.call("fx_status").then((r) => (fx = r));
    api.list("exchange_rates", { limit: 30 }).then((p) => (history = p.rows));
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

<div class="page-head">
  <div><h1>Calculadoras</h1><p>Tarifas de PayPal México y otros métodos, y conversión USD/MXN. Todas las cifras son estimaciones.</p></div>
  <div class="seg">
    <button class:on={tab === "paypal"} onclick={() => (tab = "paypal")}>Tarifas</button>
    <button class:on={tab === "fx"} onclick={() => (tab = "fx")}>Divisas</button>
    <button class:on={tab === "profiles"} onclick={() => (tab = "profiles")}>Perfiles de tarifas</button>
  </div>
</div>

{#if tab === "paypal"}
  <div class="seg" style="margin-bottom: 12px">{#each MODES as [k, l]}<button class:on={f.mode === k} onclick={() => (f.mode = k)}>{l}</button>{/each}</div>
  <div class="calc">
    <div class="card col">
      {#if f.mode !== "compare"}
        <label class="field"><span>Perfil de tarifas</span><select class="select" bind:value={f.profile_id}>{#each profiles as p (p.id)}<option value={p.id}>{p.name}</option>{/each}</select></label>
      {/if}
      <label class="field"><span>{f.mode === "charge" ? "Quiero recibir" : f.mode === "split" ? "Total de la comisión" : f.mode === "fx" ? "Cantidad a convertir" : "El cliente paga"}</span>
        <div class="row"><input class="input num big" inputmode="decimal" bind:value={f.amount} /><select class="select" style="width: 90px" bind:value={f.currency}><option>USD</option><option>MXN</option></select></div></label>
      {#if f.mode !== "fx"}
        <label class="check"><input type="checkbox" class="toggle" bind:checked={f.international} />Transacción internacional (remitente fuera de México)</label>
        <label class="check"><input type="checkbox" class="toggle" bind:checked={f.convert} />Convertir a {other} al recibir</label>
      {/if}
      {#if f.mode === "split"}<label class="field"><span>Anticipo (%)</span><input class="input num" bind:value={f.deposit_pct} /></label>{/if}
      {#if f.convert || f.mode === "fx"}
        <label class="field"><span>Tipo de cambio de referencia (MXN por USD) · vacío = último registrado</span><input class="input num" bind:value={f.rate} placeholder={fx?.effective?.rate ?? "sin registro"} /></label>
      {/if}
      {#if f.mode === "fx"}<label class="field"><span>Tipo aplicado por PayPal observado (opcional)</span><input class="input num" bind:value={f.observed_rate} placeholder="p. ej. 18.85" /></label>{/if}
      {#if profile && f.mode !== "compare"}
        <p class="tiny muted">{profile.pct}% + {money(profile.fixed_mxn)} MXN / {money(profile.fixed_usd)} USD fijo · internacional +{profile.intl_pct}% · conversión {profile.fx_pct}% · IVA {profile.vat_pct}%{profile.source_date ? ` · fuente actualizada ${date(profile.source_date)}` : ""}</p>
      {/if}
    </div>

    <div class="card result">
      {#if res?.error}<div class="alert red small">{res.error}</div>
      {:else if res}
        <span class="chip amber" style="align-self: flex-start">Estimado · no es dinero confirmado</span>
        {#if f.mode === "receive" || f.mode === "charge"}
          {@const b = res.result}
          <div class="big-out"><span class="muted small">{f.mode === "charge" ? "Debes cobrar" : "Recibirás"}</span>
            <span class="out">{f.mode === "charge" ? money(b.gross, b.currency) : money(b.receive, b.receive_currency)}</span>
            {#if f.mode === "charge"}<span class="small muted">para recibir {money(b.receive, b.receive_currency)}</span>{/if}</div>
          <div class="kv"><span>Bruto</span><b>{money(b.gross, b.currency)}</b></div>
          <div class="kv"><span>Comisión porcentual ({b.pct}%)</span><span>−{money(b.pct_fee)}</span></div>
          <div class="kv"><span>Comisión fija</span><span>−{money(b.fixed_fee)}</span></div>
          <div class="kv"><span>IVA sobre comisiones</span><span>−{money(b.vat)}</span></div>
          <div class="kv"><span>Neto en {b.currency}</span><b>{money(b.net, b.currency)}</b></div>
          {#if b.conversion}
            <div class="kv"><span>Al tipo de referencia {b.conversion.ref_rate}</span><span>{money(b.conversion.at_reference, b.conversion.to)}</span></div>
            <div class="kv"><span>Margen de conversión + IVA</span><span>−{money(String((parseFloat(b.conversion.fx_fee) + parseFloat(b.conversion.fx_vat)).toFixed(2)))}</span></div>
            <div class="kv"><span>Tipo efectivo</span><span>{b.conversion.applied_rate}</span></div>
          {/if}
          <div class="kv"><span>Costo total efectivo</span><span>{b.effective_pct}%</span></div>
        {:else if f.mode === "split"}
          {@const s = res.result}
          <div class="big-out"><span class="muted small">Cobrar en dos pagos cuesta</span><span class="out" style="color: var(--orange)">{money(s.extra_cost, s.single.receive_currency)} más</span></div>
          <div class="kv"><span>Anticipo {money(s.deposit.gross, s.deposit.currency)}</span><span>recibes {money(s.deposit.receive, s.deposit.receive_currency)}</span></div>
          <div class="kv"><span>Resto {money(s.rest.gross, s.rest.currency)}</span><span>recibes {money(s.rest.receive, s.rest.receive_currency)}</span></div>
          <div class="kv"><span>Un solo pago</span><span>recibirías {money(s.single.receive, s.single.receive_currency)}</span></div>
        {:else if f.mode === "compare"}
          {#each res.result as r}
            <div class="kv"><span class="ellipsis">{r.profile.name}</span><span>comisiones −{money(String((parseFloat(r.result.fee) + parseFloat(r.result.vat)).toFixed(2)))} · <b>{money(r.result.receive, r.result.receive_currency)}</b></span></div>
          {/each}
          <p class="tiny muted">Añade perfiles para VGen, Stripe, Mercado Pago o tu banco con sus tarifas reales para compararlos.</p>
        {:else}
          {@const x = res.result}
          <div class="big-out"><span class="muted small">Pierdes por conversión</span><span class="out" style="color: var(--orange)">{money(x.difference, x.to)}</span><span class="small muted">{x.difference_pct}% frente al tipo de referencia</span></div>
          <div class="kv"><span>A tipo de referencia ({x.reference_rate})</span><b>{money(x.at_reference, x.to)}</b></div>
          <div class="kv"><span>A tipo {x.applied_from === "observado" ? "observado de PayPal" : "estimado con el margen del perfil"} ({x.applied_rate})</span><b>{money(x.at_applied, x.to)}</b></div>
        {/if}
        {#if res.rate_used}<p class="tiny muted">Tipo de cambio usado: {res.rate_used} MXN/USD</p>{/if}
      {/if}
    </div>
  </div>
{:else if tab === "fx"}
  <div class="calc">
    <div class="card col">
      <h3>Conversor</h3>
      <div class="row"><input class="input num big" bind:value={conv.amount} /><select class="select" style="width: 90px" bind:value={conv.from}><option>USD</option><option>MXN</option></select>
        <button class="icon-btn" title="Invertir" onclick={() => { conv.from = conv.from === "USD" ? "MXN" : "USD"; if (convRes?.result) conv.amount = convRes.result; }}><Icon name="swap" /></button></div>
      <label class="field"><span>Tipo (vacío = último registrado)</span><input class="input num" bind:value={conv.rate} placeholder={fx?.effective?.rate ?? ""} /></label>
      {#if convRes?.error}<div class="alert red small">{convRes.error}</div>
      {:else if convRes}<div class="out">{money(convRes.result, convRes.to)}</div><span class="small muted">a {convRes.rate} MXN por USD</span>{/if}
    </div>
    <div class="card col">
      <div class="row between"><h3 style="margin: 0">Tipos de cambio</h3><button class="btn sm" disabled={busy} onclick={refresh}><Icon name="refresh" size={14} />{busy ? "Consultando…" : "Actualizar"}</button></div>
      {#each [["effective", "Vigente para nuevas transacciones"], ["reference", "Referencia (API)"], ["manual", "Manual"], ["paypal", "PayPal observado"]] as [k, l]}
        <div class="kv"><span>{l}</span>{#if fx?.[k]}<span><b>{fx[k].rate}</b> <span class="tiny muted">· {fx[k].source ?? ""} · {date(fx[k].date)}</span></span>{:else}<span class="muted">—</span>{/if}</div>
      {/each}
      {#if fx?.reference && fx?.paypal}
        <p class="small">PayPal aplica {((1 - parseFloat(fx.paypal.rate) / parseFloat(fx.reference.rate)) * 100).toFixed(2)}% menos que la referencia.</p>
      {/if}
      <div class="row"><input class="input num" placeholder="Nuevo tipo" bind:value={manual.rate} /><select class="select" style="width: 150px" bind:value={manual.kind}><option value="manual">Manual</option><option value="paypal">PayPal observado</option></select><button class="btn" onclick={setManual}>Registrar</button></div>
      <p class="tiny muted">Sin internet se usa el último valor guardado. Cada pago conserva el tipo con el que se registró; cambiarlo aquí no altera ingresos históricos.</p>
      <h3 style="margin-top: 8px">Historial</h3>
      <div class="hist">{#each history as h (h.id)}<div class="kv small"><span>{dateTime(h.fetched_at)} · {h.kind === "reference" ? "Referencia" : h.kind === "paypal" ? "PayPal" : "Manual"}</span><span class="num">{h.rate}</span></div>{/each}</div>
    </div>
  </div>
{:else}
  <div class="row between" style="margin-bottom: 10px">
    <p class="small muted" style="margin: 0">Introduce las tarifas reales de tu cuenta. Fuente oficial: <button class="lnk" onclick={() => run(api.call("open_url", { url: "https://www.paypal.com/mx/webapps/mpp/fees-merchant" }))}>PayPal México · comisiones para comercios</button></p>
    <button class="btn primary sm" onclick={() => (editProfile = {})}><Icon name="plus" size={14} />Nuevo perfil</button>
  </div>
  <div class="grid g3">
    {#each profiles as p (p.id)}
      <button class="card pc" onclick={() => (editProfile = p)}>
        <b>{p.name}</b>
        <span class="small">{p.pct}% + {money(p.fixed_mxn)} MXN / {money(p.fixed_usd)} USD</span>
        <span class="tiny muted">Internacional +{p.intl_pct}% · conversión {p.fx_pct}% · IVA {p.vat_pct}%</span>
        <span class="tiny muted">{p.source_date ? `Actualizado ${date(p.source_date)}` : "Sin fecha de fuente"}</span>
      </button>
    {/each}
  </div>
{/if}

<Modal open={editProfile !== null} title={editProfile?.id ? "Editar perfil de tarifas" : "Nuevo perfil de tarifas"} width={680} onclose={() => (editProfile = null)}>
  {#if editProfile}
    <EntityForm name="fee_profiles" value={editProfile} defaults={{ method: "paypal" }} oncancel={() => (editProfile = null)} onsaved={() => { editProfile = null; toast("Perfil guardado", "ok"); }} />
    {#if editProfile.id}<button class="btn danger sm" onclick={async () => { await run(api.del("fee_profiles", editProfile!.id), "Perfil enviado a la papelera"); editProfile = null; bump(); }}><Icon name="trash" size={14} />Eliminar</button>{/if}
  {/if}
</Modal>

<style>
  .calc { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 12px; align-items: start; }
  .big { font-size: 18px; height: 40px; font-weight: 300; }
  .result { display: flex; flex-direction: column; gap: 4px; }
  .big-out { display: flex; flex-direction: column; margin: 8px 0 10px; }
  .out { font-size: 32px; font-weight: 300; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
  .kv { display: flex; justify-content: space-between; gap: 10px; padding: 6px 0; border-bottom: 1px solid var(--line); font-size: 13px; }
  .hist { max-height: 220px; overflow: auto; }
  .pc { display: flex; flex-direction: column; gap: 4px; text-align: left; color: inherit; font: inherit; cursor: pointer; }
  .pc:hover { border-color: var(--line-strong); }
  .lnk { all: unset; cursor: pointer; color: var(--blue-2); }
  @media (max-width: 1000px) { .calc { grid-template-columns: 1fr; } }
</style>
