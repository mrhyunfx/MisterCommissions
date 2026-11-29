<script lang="ts">
  import { onMount } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { api } from "./lib/api";
  import { app, go, loadSettings, loadCategories, refreshRunning, setSetting, run, openCommission, toast, type PageId } from "./lib/state.svelte";
  import { upd, startAutoCheck } from "./lib/updater.svelte";
  import { duration, parseDate } from "./lib/fmt";
  import Icon from "./lib/components/Icon.svelte";
  import Modal from "./lib/components/Modal.svelte";
  import EntityForm from "./lib/components/EntityForm.svelte";
  import Palette from "./lib/components/Palette.svelte";
  import CommissionDetail from "./lib/pages/CommissionDetail.svelte";
  import Dashboard from "./lib/pages/Dashboard.svelte";
  import Commissions from "./lib/pages/Commissions.svelte";
  import Clients from "./lib/pages/Clients.svelte";
  import CalendarPage from "./lib/pages/Calendar.svelte";
  import Time from "./lib/pages/Time.svelte";
  import Finance from "./lib/pages/Finance.svelte";
  import Quotes from "./lib/pages/Quotes.svelte";
  import Calculators from "./lib/pages/Calculators.svelte";
  import Assistant from "./lib/pages/Assistant.svelte";
  import Archive from "./lib/pages/Archive.svelte";
  import Settings from "./lib/pages/Settings.svelte";
  import Inbox from "./lib/pages/Inbox.svelte";
  import Discord from "./lib/pages/Discord.svelte";
  import AgentBar from "./lib/components/AgentBar.svelte";
  import GeminiMeter from "./lib/components/GeminiMeter.svelte";
  import AgentPanel from "./lib/components/AgentPanel.svelte";
  import { agent, startAgentEvents } from "./lib/agent.svelte";

  const NAV: { id: PageId; label: string; icon: string }[] = [
    { id: "inbox", label: "Atención", icon: "inbox" },
    { id: "discord", label: "Discord", icon: "send" },
    { id: "dashboard", label: "Dashboard", icon: "dashboard" },
    { id: "commissions", label: "Comisiones", icon: "briefcase" },
    { id: "clients", label: "Clientes", icon: "users" },
    { id: "calendar", label: "Calendario", icon: "calendar" },
    { id: "time", label: "Control de tiempo", icon: "clock" },
    { id: "finance", label: "Finanzas", icon: "wallet" },
    { id: "quotes", label: "Cotizaciones", icon: "file" },
    { id: "calculators", label: "Calculadoras", icon: "calculator" },
    { id: "assistant", label: "Agente IA", icon: "sparkles" },
    { id: "archive", label: "Archivo", icon: "archive" },
  ];

  let ready = $state(false);
  let fatal = $state("");
  let newCommission = $state(false);
  let newClient = $state(false);
  let now = $state(Date.now());
  let drawerW = $state(Number(localStorage.getItem("drawerW")) || 640);

  onMount(() => {
    (async () => {
      try {
        app.info = await api.call("app_info");
        if (app.info.init_error) {
          fatal = app.info.init_error;
          return;
        }
        app.schema = await api.call("schema_get");
        await Promise.all([loadSettings(), loadCategories(), refreshRunning()]);
        app.sidebarCollapsed = localStorage.getItem("sidebar") === "1";
        ready = true;
        startAgentEvents();
        startAutoCheck();
      } catch (e) {
        fatal = String(e);
      }
    })();
    // El reloj solo corre si hay temporizadores y la ventana está visible.
    const t = setInterval(() => {
      if (!document.hidden && app.running.length) now = Date.now();
    }, 1000);
    return () => clearInterval(t);
  });

  function key(e: KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key.toLowerCase() === "k") {
      e.preventDefault();
      app.paletteOpen = !app.paletteOpen;
    } else if (mod && e.key.toLowerCase() === "n" && ready) {
      e.preventDefault();
      newCommission = true;
    } else if (mod && e.key.toLowerCase() === "b") {
      e.preventDefault();
      toggleSidebar();
    } else if (e.altKey && /^[0-9]$/.test(e.key)) {
      e.preventDefault();
      const i = e.key === "0" ? 9 : +e.key - 1;
      if (NAV[i]) go(NAV[i].id);
    } else if (e.key === "Escape" && app.drawer && !document.querySelector(".scrim")) {
      app.drawer = null;
    }
  }

  function toggleSidebar() {
    app.sidebarCollapsed = !app.sidebarCollapsed;
    localStorage.setItem("sidebar", app.sidebarCollapsed ? "1" : "0");
  }

  function startResize(e: PointerEvent) {
    const startX = e.clientX;
    const startW = drawerW;
    const move = (ev: PointerEvent) => (drawerW = Math.min(Math.max(460, startW + (startX - ev.clientX)), window.innerWidth - 280));
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      localStorage.setItem("drawerW", String(drawerW));
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  async function stopTimer(id: number) {
    await run(api.call("timer_stop", { id }), "Sesión guardada");
    await refreshRunning();
  }

  async function recover() {
    const f = await openDialog({ title: "Elige una copia de seguridad", filters: [{ name: "Base de datos", extensions: ["db"] }], defaultPath: app.info?.data_dir });
    if (!f) return;
    try {
      await api.call("backup_restore", { path: f });
      location.reload();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  const elapsed = (r: any) => {
    const s = parseDate(r.started_at);
    return s ? (now - s.getTime()) / 1000 : 0;
  };
</script>

<svelte:window onkeydown={key} />

{#if fatal}
  <div class="recovery">
    <div class="card col gap-lg">
      <h1>No se pudo abrir tu base de datos</h1>
      <p class="muted">{fatal}</p>
      <p class="small">Tus datos están en <span class="mono">{app.info?.data_dir}</span>. Las copias automáticas están en la carpeta <span class="mono">backups</span>.</p>
      <div class="row"><button class="btn primary" onclick={recover}>Restaurar una copia de seguridad</button><button class="btn" onclick={() => location.reload()}>Reintentar</button></div>
    </div>
  </div>
{:else if !ready}
  <div class="boot"><div class="logo">M</div></div>
{:else}
  <div class="shell" class:collapsed={app.sidebarCollapsed}>
    <aside class="side">
      <div class="brand">
        <div class="logo">M</div>
        {#if !app.sidebarCollapsed}<div class="col" style="gap:0"><b>MisterCommissions</b><span class="tiny muted">Commission Studio</span></div>{/if}
      </div>
      <button class="search" onclick={() => (app.paletteOpen = true)} title="Buscar (Ctrl+K)">
        <Icon name="search" />
        {#if !app.sidebarCollapsed}<span class="grow">Buscar…</span><span class="kbd">Ctrl K</span>{/if}
      </button>
      <nav>
        {#each NAV as n, i (n.id)}
          <button class="nav" class:on={app.page === n.id} onclick={() => go(n.id)} title="{n.label} (Alt+{(i + 1) % 10})">
            <Icon name={n.icon} />
            {#if !app.sidebarCollapsed}<span class="grow">{n.label}</span>{/if}
          </button>
        {/each}
      </nav>
      <div class="grow"></div>
      <button class="nav" class:on={app.page === "settings"} onclick={() => go("settings")}>
        <Icon name="settings" />
        {#if !app.sidebarCollapsed}<span class="grow">Configuración</span>{#if upd.available}<span class="chip orange">{upd.available.version}</span>{/if}{/if}
      </button>
      <button class="nav" onclick={toggleSidebar} title="Contraer barra (Ctrl+B)"><Icon name="sidebar" />{#if !app.sidebarCollapsed}<span class="grow muted">Contraer</span>{/if}</button>
    </aside>

    <main class="main">
      <header class="top">
        {#if app.page !== "dashboard" && app.page !== "assistant"}<AgentBar />{:else}<span class="grow"></span>{/if}
        {#if agent.status?.pending_approvals}<button class="chip amber" title="Acciones del agente pendientes de aprobar" onclick={() => go("assistant")}>{agent.status.pending_approvals} por aprobar</button>{/if}
        <div class="row" style="flex: none">
          {#each app.running as r (r.id)}
            <div class="timer">
              <span class="pulse"></span>
              <button class="link ellipsis" onclick={() => openCommission(r.commission_id, "time")}>{r.commission_title}{r.member ? ` · ${r.member}` : ""}</button>
              <span class="mono">{duration(elapsed(r), true)}</span>
              <button class="icon-btn" title="Detener" onclick={() => stopTimer(r.id)}><Icon name="stop" size={14} /></button>
            </div>
          {/each}
        </div>
        <GeminiMeter />
        <div class="seg" title="Moneda de visualización">
          {#each ["MXN", "USD"] as c}
            <button class:on={app.settings.display_currency === c} onclick={() => setSetting("display_currency", c)}>{c}</button>
          {/each}
        </div>
        <button class="icon-btn" title="Cambiar tema" onclick={() => setSetting("theme", app.settings.theme === "light" ? "dark" : "light")}>
          <Icon name={app.settings.theme === "light" ? "moon" : "sun"} />
        </button>
        <button class="icon-btn" onclick={() => (newCommission = true)} title="Nueva comisión manual (Ctrl+N)"><Icon name="plus" /></button>
      </header>
      <div class="content">
        {#key app.page}
          <div class="page fade-in">
            {#if app.page === "inbox"}<Inbox />
            {:else if app.page === "discord"}<Discord />
            {:else if app.page === "dashboard"}<Dashboard />
            {:else if app.page === "commissions"}<Commissions />
            {:else if app.page === "clients"}<Clients />
            {:else if app.page === "calendar"}<CalendarPage />
            {:else if app.page === "time"}<Time />
            {:else if app.page === "finance"}<Finance />
            {:else if app.page === "quotes"}<Quotes />
            {:else if app.page === "calculators"}<Calculators />
            {:else if app.page === "assistant"}<Assistant />
            {:else if app.page === "archive"}<Archive />
            {:else if app.page === "settings"}<Settings />{/if}
          </div>
        {/key}
      </div>
    </main>

    {#if app.drawer}
      {#key app.drawer.id}
        <section class="drawer" style="width: {drawerW}px">
          <div class="handle" role="separator" aria-orientation="vertical" onpointerdown={startResize}></div>
          <CommissionDetail id={app.drawer.id} tab={app.drawer.tab} />
        </section>
      {/key}
    {/if}
  </div>

  <AgentPanel />
  <Palette onnew={(k) => (k === "commission" ? (newCommission = true) : (newClient = true))} />

  <Modal bind:open={newCommission} title="Nueva comisión" width={720}>
    <EntityForm
      name="commissions"
      fields={["title", "client_id", "category_id", "subcategory", "price", "currency", "deposit", "due_date", "start_date", "est_hours", "priority", "status", "description"]}
      defaults={{ currency: app.settings.default_currency, status: "received", priority: "normal" }}
      submitLabel="Crear comisión"
      oncancel={() => (newCommission = false)}
      onsaved={(r) => { newCommission = false; toast(`Comisión ${r.code} creada`, "ok"); openCommission(r.id); }}
    />
  </Modal>
  <Modal bind:open={newClient} title="Nuevo cliente" width={640}>
    <EntityForm name="clients" submitLabel="Crear cliente" oncancel={() => (newClient = false)} onsaved={() => { newClient = false; toast("Cliente creado", "ok"); go("clients"); }} />
  </Modal>
{/if}

<div class="toasts">
  {#each app.toasts as t (t.id)}
    <div class="toast {t.kind}"><Icon name={t.kind === "error" ? "alert" : t.kind === "ok" ? "check" : "dot"} size={14} />{t.text}</div>
  {/each}
</div>

<style>
  .shell { display: grid; grid-template-columns: 224px minmax(0, 1fr); height: 100vh; transition: grid-template-columns 0.22s var(--ease); }
  .shell.collapsed { grid-template-columns: 60px minmax(0, 1fr); }
  .side { display: flex; flex-direction: column; gap: 4px; padding: 12px 10px; border-right: 1px solid var(--line); background: var(--glass); backdrop-filter: blur(18px); min-width: 0; overflow: hidden; }
  .brand { display: flex; align-items: center; gap: 10px; padding: 4px 6px 12px; white-space: nowrap; }
  .logo { width: 28px; height: 28px; flex: none; border-radius: 8px; display: grid; place-items: center; font-weight: 700; background: var(--blue); color: #fff; position: relative; }
  .logo::after { content: ""; position: absolute; right: -2px; bottom: -2px; width: 8px; height: 8px; border-radius: 50%; background: var(--orange); border: 2px solid var(--bg); }
  .search { display: flex; align-items: center; gap: 8px; height: 32px; padding: 0 9px; margin-bottom: 8px; border-radius: var(--radius-sm); border: 1px solid var(--line); background: var(--surface); color: var(--muted); cursor: pointer; white-space: nowrap; }
  .search:hover { border-color: var(--line-strong); color: var(--text-2); }
  nav { display: flex; flex-direction: column; gap: 1px; }
  .nav { display: flex; align-items: center; gap: 10px; height: 32px; padding: 0 9px; border: 0; border-radius: var(--radius-sm); background: transparent; color: var(--text-2); cursor: pointer; text-align: left; white-space: nowrap; transition: background 0.14s, color 0.14s; }
  .nav:hover { background: var(--hover); color: var(--text); }
  .nav.on { background: var(--active); color: var(--text); font-weight: 700; }
  .nav.on :global(svg) { color: var(--blue-2); }
  .main { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .top { display: flex; align-items: center; gap: 8px; height: 50px; padding: 0 18px; border-bottom: 1px solid var(--line); background: var(--glass); backdrop-filter: blur(18px); flex: none; }
  .content { flex: 1; min-height: 0; overflow: auto; }
  .page { padding: 20px 24px 32px; max-width: 1500px; margin: 0 auto; height: 100%; display: flex; flex-direction: column; }
  .timer { display: inline-flex; align-items: center; gap: 8px; height: 30px; padding: 0 4px 0 10px; border-radius: 15px; background: var(--orange-soft); max-width: 340px; }
  .timer .mono { color: var(--orange); }
  .link { all: unset; cursor: pointer; max-width: 180px; }
  .pulse { width: 7px; height: 7px; border-radius: 50%; background: var(--orange); flex: none; }
  .drawer { position: fixed; right: 0; top: 0; z-index: 40; max-width: calc(100vw - 240px); height: 100vh; border-left: 1px solid var(--line); background: var(--surface); box-shadow: -24px 0 60px rgba(0, 0, 0, 0.45); animation: slide 0.22s var(--ease); display: flex; flex-direction: column; }
  .handle { position: absolute; left: -3px; top: 0; bottom: 0; width: 6px; cursor: col-resize; z-index: 3; }
  .handle:hover { background: var(--blue-soft); }
  @keyframes slide { from { transform: translateX(24px); opacity: 0; } }
  .toasts { position: fixed; right: 18px; bottom: 18px; z-index: 90; display: flex; flex-direction: column; gap: 8px; align-items: flex-end; pointer-events: none; }
  .toast { display: flex; align-items: center; gap: 8px; max-width: 460px; padding: 9px 14px; border-radius: 10px; background: var(--surface-3); box-shadow: var(--shadow); animation: fadeIn 0.2s var(--ease); pointer-events: auto; }
  .toast.ok :global(svg) { color: var(--green); }
  .toast.error { background: #2a0f14; color: #ffd9dd; }
  :global([data-theme="light"]) .toast.error { background: #ffe9ec; color: #7a0d1c; }
  .toast.error :global(svg) { color: var(--red); }
  .boot, .recovery { height: 100vh; display: grid; place-items: center; }
  .recovery .card { max-width: 560px; padding: 28px; }
</style>
