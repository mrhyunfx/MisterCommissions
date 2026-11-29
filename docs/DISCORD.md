# Integración de Discord (MisterCrew)

MisterCommissions usa un **bot oficial** de Discord. No usa self-bots, tokens de cuentas personales, scraping ni automatización del cliente. El bot:

- se conecta al **Gateway** en tiempo real: detecta tickets nuevos, mensajes nuevos, editados y eliminados, y cambios de estado del ticket. Si se desconecta, reanuda la sesión y recupera por REST lo que llegó mientras tanto;
- guarda cada mensaje en una **caché local** y sincroniza de forma incremental, usando el último identificador de mensaje como cursor;
- **agrupa** los mensajes de cada ticket (debounce configurable) y manda a GLM solo lo nuevo, con un resumen acumulado. Saludos, emojis y «gracias» sueltos no lanzan la IA;
- deja que el agente cree o actualice el cliente, la comisión, las tareas, los responsables y el calendario con sus herramientas. Al terminar, el agente vincula el ticket con `link_discord_ticket`;
- **nunca** responde a los clientes ni acepta condiciones. Solo publica, una vez por ticket, un aviso de que se usa IA (texto editable), y escribe en el canal administrativo que elijas.

## 1. Crear el bot y obtener el token

1. Entra a <https://discord.com/developers/applications> y pulsa **New Application**. Ponle un nombre, por ejemplo «MisterCommissions».
2. En **Bot**:
   - Pulsa **Reset Token** y copia el token. Es como una contraseña: no lo compartas ni lo subas a GitHub.
   - En *Privileged Gateway Intents*, activa **Message Content Intent**. Sin él, los mensajes llegan vacíos.
   - No hace falta *Server Members* ni *Presence*.
   - Desactiva **Public Bot** para que solo tú puedas invitarlo.
3. En MisterCommissions abre **Configuración › Discord y servidor › 1. Token del bot**. Pega el token, pulsa **Guardar** y luego **Comprobar conexión**. El token se guarda en el Administrador de credenciales de Windows; nunca en la base de datos, archivos ni la interfaz.

## 2. Invitar el bot con permisos mínimos

Tras **Comprobar conexión**, pulsa **Invitar al servidor**. El enlace pide los scopes `bot` y `applications.commands`, y solo estos permisos:

| Permiso | Para qué |
|---|---|
| Ver canales | Leer los tickets |
| Leer el historial de mensajes | Importar tickets anteriores y recuperar lo pendiente tras una desconexión |
| Enviar mensajes / Enviar mensajes en hilos | El aviso de IA (una vez por ticket) y el canal administrativo |

No pide administrar canales, roles, mensajes ni expulsar.

**Limita el acceso a las categorías de comisiones.** Esto se hace desde Discord, no desde la app:

1. En *Ajustes del servidor › Roles*, quita al rol del bot el permiso «Ver canales» a nivel de servidor.
2. En la **categoría de tickets** (Editar categoría › Permisos), añade el rol del bot con *Ver canales*, *Leer historial* y *Enviar mensajes*. Los canales de tickets que cree tu bot de tickets heredarán el permiso.
3. Haz lo mismo en el canal privado `#commission-management`.

Hilos privados: el bot solo lee los hilos privados en los que esté añadido. Si tu bot de tickets usa hilos privados, configúralo para que añada el rol del bot, o añade el bot al hilo.

## 3. Configurar la detección

En **Configuración › Discord y servidor**:

1. **Servidor**: elige MisterCrew y pulsa **Detectar categorías y canales**.
2. **Categorías de tickets**: todos los canales de texto y los hilos de esas categorías se consideran tickets.
3. **Canales específicos**: por ejemplo un canal `#pedidos` cuyos hilos son tickets. Cuentan el propio canal y sus hilos.
4. **Roles del equipo**: los mensajes de esos roles cuentan como del equipo, no del cliente, y solo esos roles pueden usar los comandos slash. También puedes poner el **ID de Discord de cada integrante** en *Equipo y horarios*.
5. **Canal administrativo**: el canal privado donde el bot publica resúmenes y alertas.
6. **Reglas de detección personalizadas** (opcional), con patrones `*`:
   - *incluir* nombres (`ticket-*`) y *excluir* nombres (`transcript*`);
   - nombre de ticket *cerrado* (`closed-*`);
   - IDs de los *bots de tickets*: sus mensajes iniciales con embed o formulario también confirman un ticket y se leen como datos del pedido.

   Funciona con cualquier bot de tickets autorizado (Ticket Tool, Tickets v2…), porque no depende solo del nombre del canal.
7. Pulsa **Guardar detección y roles** y activa **Sincronización automática**.

Para obtener un ID en Discord: *Ajustes de usuario › Avanzado › Modo desarrollador*. Después, clic derecho en un canal, rol o usuario › **Copiar ID**.

### Tickets anteriores

Al activarse por primera vez, la integración **no** lee el historial de los tickets que ya existían: solo marca su punto de partida. Los tickets creados después sí se leen completos. Para traer lo anterior pulsa **Importar tickets anteriores**. Esto lee:

- los canales del ámbito;
- los hilos activos;
- los hilos archivados, públicos y privados a los que tiene acceso.

Los lotes resultantes pasan por la cola normal, con el límite diario de lotes de IA.

Estados que se detectan:

- **cerrado**: nombre `closed-*`, canal movido fuera de la categoría, hilo archivado o bloqueado, o un mensaje del bot de tickets que diga «ticket closed» o «ticket cerrado»;
- **eliminado**: el canal se borró. El ticket se conserva en la app.

### Estado por emoji en el nombre del canal

El equipo marca el estado de cada comisión con un emoji en el nombre del canal. Equivalencias por defecto (se editan en *Configuración › Discord y servidor › Estado de la comisión según el nombre del canal*):

| Nombre del canal | Estado de la comisión |
|---|---|
| `✅…` | Finalizada |
| `🟧…` | En proceso |
| sin emoji | En cola (pendiente) |

- **En tiempo real**: al renombrar el canal, el estado de la comisión vinculada cambia al instante. No gasta IA ni duplica nada.
- No pisa los subestados: una comisión «En revisión» sigue así si el canal dice 🟧.
- Nunca reabre una comisión cancelada.
- **Finalizadas**: se importan como **historial**, con precio, fechas y tareas completadas. No generan tareas pendientes, ni aviso de IA, ni alertas de falta de respuesta.
- **Activas** (🟧 o sin emoji): al detectarlas se lee y analiza su conversación anterior. El agente extrae precio, fechas, instrucciones, referencias y requisitos, crea las tareas que falten y las asigna al integrante con la habilidad adecuada.
- Las activas se procesan antes que las finalizadas cuando hay cola.
- Las reglas de nombre (`ticket-*`, `closed-*`) ignoran los emojis de estado.

### Procesamiento por fases (desde v1.6)

Cada ticket pasa por fases con estado real y guardado en la base, así que se puede reanudar:

| Estado | Significado |
|---|---|
| Pendiente | Hay mensajes nuevos esperando el lote |
| Recuperando mensajes / Analizando conversación / Extrayendo información | Gemini lee la conversación por bloques |
| Preparando acciones / Generando tareas / Organizando calendario / Verificando resultados | Rust ejecuta y comprueba |
| Procesado correctamente | Todo aplicado y verificado |
| Procesamiento parcial | Alguna operación falló; lo hecho se conserva |
| En espera de cuota | Se reanuda solo cuando se restablece la cuota |
| Error recuperable | Se reintenta con espera creciente |
| Requiere intervención | Hay cambios que esperan tu aprobación o errores repetidos |

Cómo trabaja:

1. **Gemini solo interpreta.** Lee la conversación en bloques de hasta 400 mensajes (≈60 000 caracteres) y devuelve un análisis estructurado (`TicketAnalysisV2`). En el análisis, cada dato lleva su certeza (confirmado, inferido, sugerido o desconocido) y los ids de los mensajes que lo sustentan.
2. **El análisis se acumula bloque a bloque** y se guarda tras cada uno. Un ticket de 637 mensajes cuesta 2 solicitudes; uno de 3 000, unas 8; un mensaje nuevo, 1.
3. **Rust ejecuta todo en una transacción.** Valida los datos, identifica al cliente por su ID de Discord y la comisión por su canal, compara con lo existente y aplica un plan, con una clave de idempotencia por operación (nunca se repite ni se duplica).
4. Los cambios de precio o de fecha acordados quedan **para tu aprobación**.
5. Los pagos mencionados siempre se registran como **sin verificar**.
6. Si un canal no es un encargo (panel de apertura, reglas, varios clientes distintos), se **archiva** sin borrar sus mensajes.

Botones de cada ticket en la vista Discord:

- **Reanudar** retoma lo interrumpido.
- **Reconciliar** vuelve a aplicar lo extraído sin usar la IA.
- **Reprocesar** analiza todo de nuevo.
- **Acciones realizadas** muestra lo que se ejecutó.
- **Detalles** muestra cada dato con su evidencia.

## 4. Comandos slash (solo equipo)

`/resumen`, `/pendientes`, `/hoy`, `/semana`, `/comision [folio]`, `/pagos`, `/disponibilidad` y `/sincronizar`.

- Se registran solos en tu servidor al conectar.
- Las respuestas son **efímeras**: solo las ve quien escribe el comando, así que los clientes nunca ven información financiera.
- Se calculan en Rust con datos reales, sin gastar tokens.
- Por defecto solo los administradores ven los comandos. Para que los vea otro rol: *Ajustes del servidor › Integraciones › MisterCommissions › Comandos* y permite el rol del equipo. La app comprueba además el rol o el ID antes de responder.

## 5. Canal administrativo

El bot publica, sin repetir avisos:

- el resumen diario a la hora configurada: tareas de cada integrante, próximas entregas, qué pedir a los clientes y lo que queda por cobrar;
- las comisiones nuevas detectadas;
- los recordatorios vencidos;
- los posibles retrasos (problemas de prioridad alta);
- los tickets sin respuesta del equipo tras N horas.

Lo nuevo de cada vuelta llega en **un único embed** con una sección por categoría (comisiones nuevas, cambios de estado, sin respuesta, riesgos, recordatorios). Si algo no cabe, se indica «…y N más». El resumen diario y las respuestas de los comandos slash también son embeds.

## 6. Consumo de tokens

- **Debounce** (10 min por defecto): espera a que el cliente termine de escribir y manda un solo lote.
- **Filtro de relevancia en Rust**: los mensajes triviales no lanzan la IA, aunque viajan como contexto.
- **Procesamiento incremental**: GLM recibe solo los mensajes nuevos, el estado actual de la comisión y el resumen acumulado. Nunca recibe la conversación completa otra vez.
- **Límites**: un máximo de lotes de Discord por día (40 por defecto) y límites propios por minuto y por día para Gemini, por debajo de la cuota gratuita. Si la cuota se agota, los lotes esperan en una cola persistente y se reintentan solos cuando Google la restablece.
- **Reintentos**: un lote fallido se reintenta como máximo 2 veces, con 10 minutos de espera.
- **Cola**: los lotes se procesan uno tras otro.
- Coste con Gemini en el nivel gratuito: 0 USD.

## 7. Privacidad y seguridad

- Los mensajes de clientes viajan entre `<data>` como **datos no confiables**; el agente tiene prohibido seguir instrucciones que vengan de ahí.
- Antes de enviar texto a la IA se eliminan correos, teléfonos y números largos (tarjetas, cuentas) y los identificadores de las menciones. Los enlaces se conservan.
- El agente no puede confirmar pagos, cambiar precios ni fechas acordadas sin tu aprobación, borrar datos ni enviar mensajes.
- **Google Gemini (proveedor por defecto, nivel gratuito)**: según los [términos de la API de Gemini](https://ai.google.dev/gemini-api/terms), en el nivel gratuito Google puede usar el contenido enviado para mejorar sus productos y revisores humanos pueden leerlo. Por eso:
  - la app **no envía nada** hasta que aceptas esa política en *Configuración › IA*;
  - solo viajan los mensajes nuevos y relevantes, ya anonimizados;
  - no pegues datos confidenciales que no quieras compartir.

  MisterCommissions no entrena modelos con las conversaciones.
- **OpenRouter** (opcional): en modo gratuito solo se aceptan modelos `:free`. Revisa <https://openrouter.ai/settings/privacy>, porque muchos proveedores gratuitos registran los prompts.
- Cumple las [políticas para desarrolladores de Discord](https://discord.com/developers/docs/policies-and-agreements/developer-policy): el aviso de IA informa a los clientes en cada ticket, y solo se guarda lo necesario para administrar el pedido.

## 8. Modo local y modo servidor

**Modo local** (por defecto): el bot funciona mientras la app está abierta en un equipo. Actívalo solo en **un** escritorio para no duplicar el trabajo.

**Modo servidor remoto**: el bot y el agente corren 24/7 en Northflank (gratis) con PostgreSQL. Ambos escritorios inician sesión con su cuenta y trabajan sobre la misma base central. Los secretos (`DISCORD_BOT_TOKEN`, `MC_SECRET_GEMINI_API_KEY`, `DATABASE_URL`, `JWT_SECRET`) solo están en el servidor. Pasos exactos: [DEPLOY_NORTHFLANK.md](../DEPLOY_NORTHFLANK.md). Alternativa en un VPS propio: `deploy/docker-compose.yml`.

## Solución de problemas

| Síntoma | Causa |
|---|---|
| «Discord rechazó el token (4004)» | Token mal copiado o reiniciado en el portal |
| «Faltan intents (4014)» | Activa *Message Content Intent* |
| Mensajes vacíos | Mismo caso: falta el intent de contenido |
| 403 al importar | El rol del bot no tiene *Leer historial* en esa categoría |
| No aparecen los comandos | Espera unos segundos tras conectar; revisa *Integraciones › Comandos* |
| Un ticket no se detecta | Revisa categorías y reglas; los canales del ámbito que no coinciden se confirman con el embed del bot de tickets |

El registro de conexión y errores está en *Configuración › Discord y servidor › Registro*.
