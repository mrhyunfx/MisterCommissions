# Desplegar el servidor remoto en Northflank (Developer Sandbox, gratis)

Un único servicio (`mc-server`) contiene la API para los escritorios, el bot de Discord (Gateway 24/7) y el agente GLM. Los datos viven en un addon de **PostgreSQL**. Cada push a `main` en GitHub reconstruye y despliega el servicio, y la base de datos **no se toca**.

> **Plan gratuito.** El *Developer Sandbox* incluye 2 servicios, 2 jobs y 1 addon de base de datos. Northflank pide una tarjeta solo para verificar la cuenta. Usa exactamente 1 servicio y 1 addon, y no actives recursos ni planes de pago.

## Cómo se guardan los datos

- El servidor usa internamente la misma base SQLite que la app de escritorio, como copia de trabajo en `/data` dentro del contenedor.
- Cada 15 segundos (si hubo cambios) y al apagarse, guarda una **instantánea** de esa base en PostgreSQL, en la tabla `mc_snapshots`, y conserva las últimas 20 como historial.
- Al arrancar, restaura la última instantánea.
- Las cuentas del equipo están en la tabla `mc_users`, con contraseñas cifradas con Argon2.

Por eso un redeploy, un reinicio o la pérdida del disco del contenedor no borran nada. En el peor caso, un fallo brusco se lleva lo que llegó en los últimos ~15 s. Ni PostgreSQL ni SQLite se exponen a internet: solo la API HTTPS con sesión.

## 1. Proyecto y base de datos

1. En <https://app.northflank.com>, pulsa **Create project**. Pon un nombre (`mistercommissions`) y elige una región cercana (por ejemplo *US East* o *Europe*).
2. Dentro del proyecto, ve a **Create new › Addon › PostgreSQL**:
   - Nombre: `mc-db`.
   - Versión: la más reciente que ofrezca.
   - Recursos: los mínimos del plan gratuito.
   - **TLS**: actívalo si te lo ofrece. El servidor funciona con y sin TLS.
   - No marques *Publicly accessible*: el servicio se conecta por la red privada del proyecto.
3. Espera a que el addon esté *Running*.

## 2. Servicio desde GitHub

1. En **Account settings › Git › GitHub**, conecta tu cuenta de GitHub y da acceso al repositorio `mrhyunfx/MisterCommissions`.
2. En el proyecto: **Create new › Service › Combined service** (compila y despliega en el mismo servicio).
   - Nombre: `mc-server`.
   - Repositorio: `mrhyunfx/MisterCommissions`. Rama: **`main`**.
   - **Build type: Dockerfile**:
     - *Dockerfile location*: **`/Dockerfile`**
     - *Build context*: **`/`**
   - **Recursos**: el plan más pequeño gratuito. 512 MB de RAM bastan.
3. **Networking › Ports**:
   - Puerto **`8080`**, protocolo **HTTP**, marcado como **Public**.
   - Northflank te da una URL `https://p01--mc-server--xxxx.code.run` (copia la tuya). El certificado HTTPS es automático.
4. **Health checks** (opcional, recomendado):
   - *Readiness*: HTTP, puerto `8080`, ruta **`/health`**, retraso inicial 20 s.
   - *Liveness*: HTTP, puerto `8080`, ruta **`/health`**, intervalo 30 s, 3 fallos.
5. **CI/CD**:
   - Deja activados **Continuous integration** (compila en cada push a `main`) y **Continuous deployment** (despliega la imagen nueva).
   - El archivo `DEPLOY_NORTHFLANK.md` y los demás `.md` también disparan una compilación. Si no quieres eso, añade una *path rule* que ignore `**.md`.
6. Crea el servicio. La primera compilación tarda varios minutos, porque compila Rust en modo release; las siguientes reutilizan la caché.

## 3. Variables de entorno

En el servicio: **Environment › Runtime variables**. Es mejor crear un **Secret group** `mc-secrets` y vincularlo al servicio. Todas son solo del servidor y nunca se incluyen en el ejecutable de escritorio.

| Variable | Valor |
|---|---|
| `PORT` | `8080` |
| `DATABASE_URL` | Cadena de conexión del addon (ver abajo) |
| `JWT_SECRET` | 64 caracteres aleatorios: `openssl rand -hex 32`, o en PowerShell `-join ((1..64) \| % { '{0:x}' -f (Get-Random -Max 16) })` |
| `DISCORD_BOT_TOKEN` | Token de tu bot (Developer Portal › Bot › Reset Token) |
| `DISCORD_GUILD_ID` | ID del servidor MisterCrew (clic derecho en el servidor › Copiar ID) |
| `DISCORD_TICKET_CATEGORY_IDS` | IDs de las categorías de tickets separados por comas, p. ej. `1234567890,9876543210` |
| `MC_SECRET_GEMINI_API_KEY` | API key **gratuita** de Google Gemini (ver «IA gratuita» abajo) |
| `TZ` | `America/Mexico_City` (zona horaria de fechas y del resumen diario) |

**Conexión a PostgreSQL** (`DATABASE_URL`):

1. En el addon `mc-db`, ve a **Connection details**. Copia la cadena **`POSTGRES_URI`** (formato `postgresql://usuario:clave@host:5432/base`).
2. Úsala como `DATABASE_URL`. Hay dos formas:
   - pégala directamente en el secret group;
   - o, mejor, en el secret group usa **Link addon › mc-db** y crea el alias `DATABASE_URL` → `POSTGRES_URI`. Así, si rotas la contraseña, se actualiza sola.
3. TLS:
   - sin `sslmode` en la cadena, el servidor intenta TLS y, si no está disponible, se conecta sin él (como `prefer` de PostgreSQL);
   - con TLS del addon y certificado propio, añade `?sslmode=require`;
   - para verificar el certificado, usa `?sslmode=verify-full`.

`DISCORD_GUILD_ID` y `DISCORD_TICKET_CATEGORY_IDS` se aplican solo en el **primer arranque**. Después puedes cambiar las categorías y canales desde la app, y esos cambios se conservan.

Guarda las variables y **reinicia** el servicio (*Restart*). En **Logs** debes ver `MisterCommissions servidor escuchando en 0.0.0.0:8080` y luego `discord: conectado al Gateway`.

Comprobación: abre `https://TU-URL.code.run/health`. Responde con `"ok": true`, `"storage": "postgres"` y el estado del bot.

### IA gratuita con Google Gemini

El agente usa la **API oficial de Google Gemini** en su nivel gratuito (sin intermediarios), con el modelo Flash-Lite vigente.

1. Entra a <https://aistudio.google.com/apikey> y pulsa **Create API key**. Elige *Create API key in new project*.
2. **No actives la facturación** (Billing) en ese proyecto de Google Cloud. Sin facturación, Google no puede cobrar nada: al agotar la cuota gratuita solo responde «límite alcanzado».
3. Copia la key en la variable `MC_SECRET_GEMINI_API_KEY` del secret group y reinicia el servicio.

Protecciones que ya trae la app:

- El modo **Exclusivamente gratuito** está activado por defecto. Solo admite modelos Flash-Lite de Gemini (o `:free` de OpenRouter) y bloquea cualquier modelo de pago antes de enviar nada.
- Límites propios de **5 solicitudes por minuto y 50 por día**, editables en *Configuración › IA*. La automatización de tickets usa como máximo el 70 %; el 30 % queda reservado para vuestras instrucciones. Una sola solicitud a la vez.
- Indicador permanente «✦ Gemini · N % disponible» en la barra superior. Muestra la cuota interna y el consumo real registrado (de ambos integrantes y de los procesos automáticos). Google no ofrece una API para consultar la cuota restante oficial.
- Si la cuota se agota, los tickets y elementos de la bandeja quedan en una **cola persistente** (en la base). Se reintentan solos cuando Google la restablece (medianoche del Pacífico), sin duplicar clientes, comisiones ni tareas.
- **Privacidad**: en el nivel gratuito Google puede usar el contenido para mejorar sus productos y revisores humanos pueden leerlo. Por eso:
  - el servidor **no envía nada** hasta que un integrante acepta esa política en *Configuración › IA* (desde un escritorio conectado);
  - antes de enviar, se quitan correos, teléfonos, números largos e identificadores de Discord.

OpenRouter queda como alternativa opcional (variable `MC_SECRET_OPENROUTER_API_KEY`); en modo gratuito solo acepta modelos `:free`.

## 4. Conectar los escritorios

En cada computadora, con MisterCommissions 1.3 o posterior:

1. Ve a **Configuración › Discord y servidor › Servidor remoto**.
2. Escribe la URL `https://TU-URL.code.run` y pulsa **Probar conexión**. Verás el estado del servidor y del bot.
3. **Primer integrante**: el servidor está vacío, así que aparece **Crear primera cuenta**. Elige usuario y contraseña (10 o más caracteres). Se activa el modo remoto.
4. **Migrar tus datos actuales**: pulsa **Subir mis datos locales al servidor**.
   - Sube la base SQLite de esa computadora, la valida y la migra al esquema actual.
   - Antes, el estado previo del servidor queda en el historial de PostgreSQL, y en tu equipo se guarda una copia local `subida-al-servidor`.
   - Hazlo una sola vez, desde la computadora que tenga los datos buenos.
5. Abre **Crear la cuenta de otro integrante** y crea la de tu compañero.
6. **Segundo integrante**: en su computadora escribe la URL, inicia sesión con su cuenta y listo.
7. En **Configuración › Inteligencia artificial**, deja *Google Gemini* y *Exclusivamente gratuito* activados. Pulsa **Verificar modelo**, lee la política de datos y **acéptala** para que el agente empiece a procesar.
8. Más abajo, en **Discord Integration**:
   - pulsa **Leer servidores del bot** y luego **Detectar categorías y canales**;
   - revisa las categorías, los roles del equipo y el canal administrativo;
   - si quieres, usa **Importar tickets anteriores**.

En modo remoto:

- el bot y la cola local de cada escritorio se **detienen**, así que no hay duplicados;
- todo se lee y escribe en el servidor;
- los escritorios se refrescan solos cada ~10 s cuando el otro integrante o el bot cambian algo;
- **Sincronizar ahora** fuerza la lectura de Discord y el procesamiento inmediato.

La sesión dura 30 días y se guarda en el Administrador de credenciales de Windows. Para volver a trabajar sin servidor, pulsa **Local** en el selector.

## 5. Actualizaciones

- **Servidor**: cada push a `main` → Northflank compila la imagen nueva → despliega. Al apagar el contenedor viejo, guarda la última instantánea; el nuevo la restaura y aplica las migraciones de esquema. El addon de PostgreSQL nunca se borra ni se recrea.
- **Escritorio**: sin cambios. GitHub Actions publica el instalador firmado y la app se actualiza sola, como hasta ahora.

## 6. Respaldo y recuperación

- PostgreSQL guarda las últimas 20 instantáneas en `mc_snapshots`.
- Para respaldar todo, Northflank permite **Backups** del addon. Revisa si tu plan los incluye antes de activarlos; no son necesarios para funcionar.
- Copia manual desde un escritorio conectado: **Configuración › Datos y copias › Exportar todo a JSON**. La exportación se guarda en tu equipo.

## Problemas frecuentes

| Síntoma | Solución |
|---|---|
| El servicio se reinicia con `JWT_SECRET debe tener al menos 32 caracteres` | Define `JWT_SECRET` |
| `esperando a PostgreSQL` en bucle | Revisa `DATABASE_URL` y que el addon esté *Running* en el mismo proyecto. Prueba con `?sslmode=require` o `?sslmode=disable` |
| `/health` responde, pero el bot está en `off` con «Falta el token» | Falta `DISCORD_BOT_TOKEN`, o el servicio no se reinició tras añadirlo |
| Bot en `error` (4014) | Activa *Message Content Intent* en el Developer Portal |
| El escritorio dice «Sesión caducada» | Vuelve a iniciar sesión, o el `JWT_SECRET` cambió |
| «storage»: «memoria» en `/health` | Falta `DATABASE_URL`: los datos se perderían al reiniciar |
| Los tickets no se procesan y la bandeja dice «En cola» | Falta `MC_SECRET_GEMINI_API_KEY`, no se aceptó la política de datos en *Configuración › IA*, o se agotó la cuota diaria (se reintenta sola) |

Guía del bot (permisos, invitación, comandos slash): [docs/DISCORD.md](docs/DISCORD.md).
