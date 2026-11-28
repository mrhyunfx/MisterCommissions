<script lang="ts">
  // Formulario generado a partir del esquema que publica Rust (tipos, etiquetas, enums y referencias).
  // La validación definitiva siempre ocurre en Rust; aquí solo se ayuda a escribir.
  import { api, all, type Row } from "../api";
  import { entity, toast, bump } from "../state.svelte";
  import ListInput from "./ListInput.svelte";
  import type { Snippet } from "svelte";

  let {
    name, value = {}, fields, hide = [], defaults = {}, onsaved, oncancel, submitLabel = "Guardar", columns = 2, extra, refFilter = {},
  }: {
    name: string; value?: Row; fields?: string[]; hide?: string[]; defaults?: Row; onsaved?: (r: Row) => void; oncancel?: () => void;
    submitLabel?: string; columns?: number; extra?: Snippet; refFilter?: Record<string, (r: Row, form: Row) => boolean>;
  } = $props();

  const ent = $derived(entity(name));
  const cols = $derived(
    (ent?.cols ?? []).filter((c: any) => (fields ? fields.includes(c.name) : c.form) && !hide.includes(c.name) && c.type !== "json"),
  );

  function toInput(c: any, v: any) {
    if (v === null || v === undefined) return c.type === "list" ? [] : c.type === "bool" ? false : "";
    if (c.type === "date_time") return String(v).slice(0, 16);
    return v;
  }

  // svelte-ignore state_referenced_locally
  let form: Row = $state(Object.fromEntries((entity(name)?.cols ?? []).map((c: any) => [c.name, toInput(c, value[c.name] ?? defaults[c.name])])));
  let error = $state("");
  let busy = $state(false);
  let refs: Record<string, Row[]> = $state({});

  $effect(() => {
    for (const c of cols) {
      if (c.type === "ref" && !refs[c.name]) {
        refs[c.name] = [];
        const q: any = c.entity === "commissions" ? { filters: { archived: false }, order: "id", desc: true } : {};
        all(c.entity, q).then((rows) => (refs[c.name] = rows));
      }
    }
  });

  function refLabel(e: string, r: Row) {
    if (e === "commissions") return `${r.code} · ${r.title}`;
    if (e === "payments") return `${r.date} · ${r.gross} ${r.currency}`;
    return r.name ?? r.title ?? `#${r.id}`;
  }

  async function submit(ev: SubmitEvent) {
    ev.preventDefault();
    error = "";
    busy = true;
    const data: Row = value.id ? { id: value.id } : { ...defaults };
    for (const c of cols) {
      const v = form[c.name];
      const orig = toInput(c, value[c.name]);
      if (value.id && JSON.stringify(v) === JSON.stringify(orig)) continue;
      data[c.name] = v === "" ? null : v;
    }
    try {
      const r = await api.save(name, data);
      bump();
      onsaved?.(r);
    } catch (e) {
      error = String(e);
      toast(error, "error");
    } finally {
      busy = false;
    }
  }
</script>

<form onsubmit={submit} class="form" style="--cols: {columns}">
  {#if error}<div class="alert red span">{error}</div>{/if}
  {#each cols as c (c.name)}
    {@const wide = c.type === "long_text" || c.type === "list"}
    <label class="field" class:span={wide}>
      <span>{c.label}{#if c.required}<b class="req"> *</b>{/if}</span>
      {#if c.type === "long_text"}
        <textarea class="input" bind:value={form[c.name]} rows="3"></textarea>
      {:else if c.type === "enum"}
        <select class="select" bind:value={form[c.name]}>
          {#if !c.required}<option value="">—</option>{/if}
          {#each c.options as [k, l]}<option value={k}>{l}</option>{/each}
        </select>
      {:else if c.type === "ref"}
        <select class="select" bind:value={form[c.name]}>
          <option value="">—</option>
          {#each (refs[c.name] ?? []).filter((r) => !refFilter[c.name] || refFilter[c.name](r, form)) as r (r.id)}
            <option value={r.id}>{refLabel(c.entity, r)}</option>
          {/each}
          {#if form[c.name] && !(refs[c.name] ?? []).some((r) => r.id == form[c.name])}<option value={form[c.name]}>#{form[c.name]}</option>{/if}
        </select>
      {:else if c.type === "bool"}
        <span class="check"><input type="checkbox" class="toggle" bind:checked={form[c.name]} /> <span class="small">{form[c.name] ? "Sí" : "No"}</span></span>
      {:else if c.type === "list"}
        <ListInput bind:value={form[c.name]} links={c.name === "refs" || c.name === "links"} />
      {:else if c.type === "date"}
        <input class="input" type="date" bind:value={form[c.name]} />
      {:else if c.type === "date_time"}
        <input class="input" type="datetime-local" bind:value={form[c.name]} />
      {:else if c.type === "color"}
        <span class="row"><input type="color" class="swatch" bind:value={form[c.name]} /><input class="input mono" bind:value={form[c.name]} placeholder="#2f6bff" /></span>
      {:else if ["money", "num", "pct"].includes(c.type)}
        <input class="input num" inputmode="decimal" bind:value={form[c.name]} placeholder={c.type === "pct" ? "0–100" : "0.00"} />
      {:else if c.type === "int"}
        <input class="input num" inputmode="numeric" bind:value={form[c.name]} />
      {:else}
        <input class="input" bind:value={form[c.name]} type={c.name === "email" ? "email" : "text"} />
      {/if}
    </label>
  {/each}
  {#if extra}<div class="span">{@render extra()}</div>{/if}
  <div class="actions span">
    {#if oncancel}<button type="button" class="btn ghost" onclick={oncancel}>Cancelar</button>{/if}
    <button class="btn primary" disabled={busy}>{busy ? "Guardando…" : submitLabel}</button>
  </div>
</form>

<style>
  .form { display: grid; grid-template-columns: repeat(var(--cols), minmax(0, 1fr)); gap: 12px; }
  .span { grid-column: 1 / -1; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; padding-top: 4px; }
  .swatch { width: 32px; height: 32px; padding: 0; border: 1px solid var(--line-strong); border-radius: var(--radius-sm); background: none; cursor: pointer; }
</style>
