# MisterCommissions — Commission Management Studio

Aplicación de escritorio para administrar comisiones de artistas digitales, animadores, editores de video y estudios
creativos independientes. Rust + Tauri 2 + Svelte 5, datos locales en SQLite, funciona sin internet.

## Instalación

Descarga el instalador de la [última versión](https://github.com/mrhyunfx/MisterCommissions/releases/latest):

- **Windows 10/11**: `MisterCommissions_x.y.z_x64-setup.exe` (se instala para tu usuario, sin permisos de administrador).
- **Linux**: `.AppImage` (con actualizaciones automáticas) o `.deb`.

La app busca actualizaciones al iniciar y cada 6 horas (Configuración › Actualizaciones). Las actualizaciones se verifican
con firma Ed25519 antes de instalarse.

## Qué incluye

- **Dashboard**: comisiones activas/pendientes/finalizadas, entregas próximas y atrasadas, clientes activos, ingresos
  diarios/semanales/mensuales/anuales (bruto y neto), pendiente de cobrar, horas trabajadas, carga de trabajo y próximo
  espacio disponible. Moneda de visualización USD o MXN.
- **Comisiones**: tabla virtualizada, tarjetas y Kanban con arrastrar y soltar; estado de producción independiente del
  estado financiero; tareas con peso, horas, subtareas y fechas; progreso ponderado; archivos adjuntos; referencias;
  revisiones; historial de modificaciones; duplicar, archivar, papelera.
- **Categorías** con precio base, duración, color, icono, complementos y **plantillas de producción** (17 predeterminadas).
- **Clientes**: CRM con segmentos (nuevo, recurrente, frecuente, inactivo), total pagado, saldo y detección de duplicados.
- **Calendario** día/semana/mes/Gantt, bloqueos (universidad, descansos), horario laboral, tope semanal, detección de
  conflictos, proyección de capacidad, «¿Puedo aceptar otra comisión?», exportación ICS y notificaciones nativas.
  Nunca mueve fechas acordadas.
- **Control de tiempo**: temporizador persistente (sobrevive a cierres inesperados), sesiones manuales, solapamientos,
  estimado vs. real, ganancia efectiva por hora y reparto entre integrantes. Sin capturas ni vigilancia.
- **Finanzas**: varios pagos por comisión, anticipos, reembolsos, gastos, comisiones de plataforma, impuestos, tipo de
  cambio histórico por transacción, comprobantes; diferencia dinero confirmado de estimado.
- **Calculadoras**: tarifas de PayPal México (recibir, cobrar, anticipo + resto, comparar métodos, impacto de conversión)
  con perfiles editables y fuente oficial; conversor USD/MXN con tipo de referencia (Frankfurter/BCE), manual y de PayPal.
- **Cotizaciones** en español e inglés, catálogo de servicios y complementos, texto para Discord/VGen, PDF y conversión
  directa a comisión.
- **Asistente IA** (OpenRouter, `z-ai/glm-5.3-flash`): *Smart Commission Import* con el protocolo estricto
  `CommissionExtractionV1` y acciones de redacción. Opcional: la app es completamente usable sin API key.
- **Datos**: copia automática diaria (30), copia antes de migraciones y restauraciones, restauración, exportación CSV/JSON,
  papelera e historial de actividad.

## Dónde están tus datos

Fuera del directorio de instalación, así que actualizar o reinstalar nunca los toca:

- Windows: `%APPDATA%\com.mrhyunfx.mistercommissions\` (base de datos, `backups\`, `attachments\`, `receipts\`).
- Linux: `~/.local/share/com.mrhyunfx.mistercommissions/`.
- La API key de OpenRouter se guarda en el Administrador de credenciales de Windows / Secret Service de Linux.

## Desarrollo

Requisitos: Rust estable, Node.js 22+, en Windows Visual Studio Build Tools (C++) y WebView2; en Linux
`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libssl-dev libdbus-1-dev`.

```bash
npm install
npm run tauri dev          # app en modo desarrollo
npm run check              # tipos de Svelte/TypeScript
cargo test --manifest-path src-tauri/Cargo.toml   # pruebas unitarias e integración de Rust
npm run tauri build        # compilación Release local
```

### Arquitectura

```
src/                       Svelte 5 + TypeScript (interfaz; no contiene lógica financiera)
src-tauri/src/
  schema.rs    entidades declarativas: validación y normalización de todo lo que llega de la interfaz
  domain.rs    reglas de negocio: folios, plantillas, progreso, netos, duplicados, datos iniciales
  db.rs        SQLite, migraciones versionadas (PRAGMA user_version), copias y restauración
  money.rs     rust_decimal; nunca f64 para dinero
  finance.rs   estado financiero, ingresos y estadísticas con tipo de cambio histórico
  paypal.rs    calculadora de tarifas (perfiles editables)
  fx.rs        tipos de cambio USD/MXN
  planner.rs   capacidad, calendario, conflictos, ICS
  timer.rs     control de tiempo
  quotes.rs    cotizaciones
  ai.rs        OpenRouter, CommissionExtractionV1, caché, presupuesto
  secrets.rs   almacén de credenciales del sistema
  commands.rs  comandos Tauri
src-tauri/migrations/      SQL versionado
```

Para futuras integraciones (Google Calendar, Discord, VGen, PayPal API, Drive, sincronización) basta con añadir un
módulo en `src-tauri/src/` que use la capa `schema` y los comandos existentes; no hay integraciones simuladas.

## Publicar una versión

El flujo es: cambios → `git commit` → `git push` a `main`. GitHub Actions (`.github/workflows/release.yml`):

1. ejecuta `svelte-check`, compila la interfaz y corre `cargo test`;
2. calcula la versión siguiente desde la última etiqueta (`feat:` → menor, `tipo!:`/`BREAKING CHANGE` → mayor, resto → parche);
3. compila Release para Windows (NSIS) y Linux (AppImage, deb), firma los paquetes de actualización;
4. crea el GitHub Release con notas de cambios, instaladores, firmas y `latest.json`, y solo lo publica si todo fue bien.

Los cambios que solo tocan `*.md` no publican versión; añade `[skip ci]` al mensaje para omitir el flujo.

Secrets necesarios en el repositorio: `TAURI_SIGNING_PRIVATE_KEY` y `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
(la clave privada nunca se sube al repositorio). La publicación usa el `GITHUB_TOKEN` de Actions.
