# agente-r

[![CI](https://github.com/aratan/agente-r/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/aratan/agente-r/actions/workflows/ci.yml)

Agente LLM **local** en Rust sobre **Ollama (:11434)**, **llama.cpp `llama-server`
(:8083)** o **PolyStrata (:8081, se autodetecta)**, con RAG, buscador web gratuito,
memoria persistente, auto-mejora acotada, subagentes recursivos, agenda, y control de
shell, ficheros, navegador, multimedia, escritorio, correo, Telegram y voz.

> **Nombre.** El paquete de Rust y la ayuda de `--help` usan el nombre `agent`.

Sin async, sin estado global, 5 dependencias (`anyhow`, `serde`, `serde_json`, `ureq`,
`tungstenite`) y todo el conocimiento en ficheros de texto revisables.

## Arranque rápido

```bash
cargo run -- --info                                  # hardware, modelos y modelo por rol
cargo run -- "lista los ficheros y dime qué hace main.rs"
cargo run -- -i "resume el proyecto"                  # esa tarea y luego sigue en el REPL
cargo run -- --goal "deja cargo test en verde en src" # persigue la meta
cargo run -- --daemon                                # ejecuta la agenda periódica
cargo run -- --telegram                              # TELEGRAM_BOT_TOKEN=...
cargo run -- --voice                                 # conversación hablada
cargo run -- --webhook                               # AGENT_WEBHOOK_SECRET=... (entrada HTTP)
cargo run -- --pull qwen2.5-coder:7b                 # descarga (máx. 3 por proyecto)
```

La clave del endpoint de modelos se envía como `Authorization: Bearer`:
`--token-key <clave>` (por defecto `123456`, la de `llama-server --api-key`) o
`AGENT_TOKEN_KEY`. Una clave vacía desactiva la cabecera.

## Comandos del REPL

`/goal <texto>` · `/goal-resolve <id> <applied|not-applied> <evidencia>` ·
`/model <nombre>` · `/models` · `/info` · `/memory`
`/provider <ollama|llamacpp|polystrata> <url> [token-key]` · `/code [on|off]`
`/improve` · `/new` · `/help` · `/exit`

Varios tienen alias en español: `/quit` y `/salir`, `/ayuda`, `/nuevo`, `/modelos`,
`/memoria`, `/mejorar`, `/codigo`.

`/provider llamacpp http://100.78.204.121:8083/v1` apunta a un llama-server
remoto (acepta la URL con o sin `/v1`), sondea su catálogo con el token indicado
(sin token no envía cabecera) y deja elegir con `/model`. El cambio alcanza a
`/info` y a los subagentes que nazcan después, y queda guardado junto al modelo
en `.agent/session.json` (permisos 0600) para reutilizarlo al arrancar; una
bandera explícita (`--provider`, `--model`, `--token-key`) siempre manda.

`/provider polystrata http://127.0.0.1:8081` apunta a un motor PolyStrata (acepta
la URL con o sin `/v1`). A diferencia de los otros dos, **se autodetecta al
arrancar** sin bandera ni URL: si `http://127.0.0.1:8081` responde con catálogo,
es queda como backend y se reutiliza la lista ya sondeada. El modelo por defecto
es el de referencia que anuncia el motor (`qwen4-35b-a3b-ud-iq2_xs`); si el motor
ya no lo publica, se vuelve a la elección por hardware. La clave se ignora en la
sonda del catálogo (el servidor no la pide), pero se envía igual en las
inferencias por si el motor llegara a exigirla.

> **Con PolyStrata el RAG es solo léxico.** El RAG semántico necesita un modelo de
> embeddings y PolyStrata no expone el endpoint que lo descubre, así que la
> recuperación queda en **BM25** sobre el texto. La búsqueda léxico-coseno sigue
> disponible si además arranca Ollama con `nomic-embed-text`.

### Varios endpoints con nombre

```text
/provider save casa        guarda el endpoint y modelo activos como "casa"
/provider list             lista los perfiles de .agent/providers.json
/provider test             sondea todos y dice cuáles responden y qué tienen cargado
/provider test casa        sondea solo ese
/provider casa             cambia a ese perfil (también actualiza la sesión)
```

## Referencia de CLI

`--help` imprime esta misma tabla.

### Banderas

| Bandera | Efecto | Defecto |
|---|---|---|
| `-p, --provider` | `ollama`, `llamacpp` o `polystrata`; manda sobre lo recordado en sesión | `ollama`, salvo PolyStrata autodetectado |
| `-m, --model` | modelo de chat; se rechaza un modelo de embeddings | el mejor según hardware (con PolyStrata, su modelo de referencia) |
| `-w, --workspace` | raíz de ficheros, shell y `.agent/` | `.` |
| `--token-key` | `Authorization: Bearer` del endpoint; vacía = sin cabecera | `123456` |
| `--max-steps` | pasos por turno | 15 |
| `--max-depth` | niveles de subagentes | 3 |
| `--max-agents` | subagentes por sesión | 12 |
| `--goal-attempts` | intentos por lote de `--goal` | 8 |
| `--no-reflect` | desactiva la consolidación (RSI) | consolidación activa |
| `-i, --interactive` | resuelve la petición y sigue en el REPL | no |
| `--info` | hardware, modelos y estado; sale | — |
| `--pull <modelo>` | descarga un modelo; solo Ollama, máx. 3 por proyecto | — |
| `--goal "<texto>"` | un lote y persiste el progreso | — |
| `--daemon` | agenda + objetivo activo, proceso vivo | — |
| `--daemon-once` | ejecuta los vencimientos una vez y sale | — |
| `--telegram` | atiende Telegram; requiere `TELEGRAM_BOT_TOKEN` | — |
| `--voice` | conversación por micrófono y voz | — |
| `--webhook` | escucha eventos HTTP y dispara subagentes (ver «Webhooks y eventos») | — |
| `--every <30m> --task "..."` | añade una tarea a la agenda y sale | — |
| `-h, --help` | esta ayuda | — |

Las palabras sueltas que no empiezan por `-` se toman como petición de un turno.
Una opción desconocida es un error: el proceso no adivina.

### Variables de entorno

| Variable | Para qué |
|---|---|
| `OLLAMA_URL`, `LLAMACPP_URL`, `POLYSTRATA_URL` | URL de cada backend (PolyStrata: `http://127.0.0.1:8081`) |
| `AGENT_TOKEN_KEY` | clave alternativa a `--token-key` |
| `AGENT_EMBED_MODEL` | modelo de embeddings (defecto `nomic-embed-text`) |
| `AGENT_MEMORY_MAX` | tope de recuerdos (defecto 500) |
| `AGENT_CONTEXT` | contexto asumido; dimensiona la KV cache (defecto 65536) |
| `AGENT_BROWSER`, `AGENT_BROWSER_PORT` | binario y puerto de Chrome para CDP |
| `AGENT_WEB_MIN_INTERVAL_MS` | pausa mínima entre búsquedas |
| `AGENT_VISION_MODEL` | modelo con visión preferido para `vision` (defecto `qwen4-vision`; si no está, el primero con visión del catálogo) |
| `TELEGRAM_BOT_TOKEN` | token del bot de Telegram |
| `AGENT_WEBHOOK_ADDR`, `AGENT_WEBHOOK_SECRET` | escucha de `--webhook` (defecto `127.0.0.1:8787`) y secreto obligatorio |
| `AGENT_WEBHOOK_URL`, `AGENT_WEBHOOK_TOKEN` | URL externa para eventos de salida y token Bearer opcional |
| `AGENT_PIPER_MODEL`, `AGENT_WHISPER_MODEL` | rutas de voz TTS/STT |
| `AGENT_GOAL_MAX_CYCLES_PER_HOUR`, `AGENT_GOAL_MAX_CYCLES_TOTAL` | presupuesto de ciclos |
| `AGENT_GOAL_SOAK_SECONDS`, `AGENT_GOAL_SOAK_INTERVAL_MS`, `AGENT_GOAL_SOAK_PATH` | ajuste del soak manual |

### TUI (`--tui`)

Tres ventanas con borde de color en la misma pantalla: **Conversación**
(naranja, historial con scroll), **Entrada** (verde, la línea que escribes) y
**Recursos** (azul, MCP cargados con su transporte, skills y tareas de la agenda).
El panel de recursos se oculta en terminales de menos de 92 columnas.

La columna derecha muestra además los contadores de la sesión: **tokens
estimados**, **tiempo trabajando** y **sueldo** a 100 €/hora. Con
`/proyecto <nombre>` el tiempo y los tokens se acumulan en ese proyecto (se
guardan en `.agent/projects.json` y el total se valora igual).

El tamaño de letra no lo fija el programa: TUI ocupa la terminal completa, así
que se cambia con el zoom de la terminal (`Ctrl++`/`Ctrl+-` en la mayoría, o
`Ctrl` + rueda) hasta que la letra mida unos 18 px.

| Tecla | Acción |
|---|---|
| `Enter` | envía la petición o el comando |
| `PgUp` / `PgDn` | desplazan el historial |
| `Ctrl+W` / `Ctrl+U` | borran una palabra / toda la línea |
| `Ctrl+B` | muestra u oculta el panel de recursos |
| `Ctrl+R` | relee MCP, skills y agenda del disco |
| `/log` | actividad reciente (Esc cierra) |
| `/proyecto <nombre>` | activa el proyecto de tiempo y sueldo |
| `/music <url|fichero>` | música de fondo (mp3, ogg, flac, wav); `/music stop` la para |
| `/opciones` | opciones guardadas para el próximo arranque |
| `Ctrl+C` / `Ctrl+D` | salen |

La columna derecha muestra los agentes (`.agent/agents` y los que aparecen en
señales) con su estado (`en_curso`, `pendiente`, `terminada`, `fallida` o
`inactivo`), coloreado por estado, además de las tareas. Entre la conversación
y la entrada hay un recuadro **Subagente activo** con la tarea en curso y su
objetivo; si no hay ninguna, lo dice. En terminales bajas (< 15 filas) el
recuadro se oculta para no quitar sitio al chat.

Las opciones del binario se pueden fijar desde el TUI: `/max-steps N`,
`/max-depth N`, `/max-agents N`, `/goal-attempts N`, `/reflect on|off` y
`/token-key <clave>`. Se guardan en `.agent/options.json` y valen al reiniciar;
un flag de la línea de comandos sigue mandando sobre lo guardado.

## Reglas de proyecto

Al arrancar se cargan `AGENTS.md` (raíz del workspace) y `.agent/rules.md` en el
prompt de sistema, cada uno recortado a 6000 caracteres para no comerse la
ventana de un modelo local. `/code` los recarga desde disco y añade la orden de
aplicarlos al generar código.

Si el workspace no tiene `AGENTS.md`, el arranque lo crea con una plantilla y lo
lee siempre. Si tampoco tiene `.gitignore`, crea uno con `.*`, `*.json`, `*.toml`
y `*.yaml`. Ninguno de los dos se pisa si ya existe.

## Qué hace

### RAG (recuperación aumentada)
- Memoria en `.agent/memory.json` con **BM25** léxico (acentos normalizados) **+ embeddings**
  (`nomic-embed-text` vía Ollama) con similitud coseno. Sin embeddings configurados, sigue
  funcionando en modo léxico.
- `rag_index` indexa ficheros de texto del workspace en fragmentos solapados (`kind=doc`).
- En cada turno se recuperan los 5 recuerdos más relevantes y se inyectan en el prompt.
- Herramientas: `memory_search`, `memory_save`, `memory_list`, `memory_forget`,
  `memory_feedback` (sube/baja el peso de lo que sirve), `rag_index`.

### Buscador web gratuito y sin clave
- `web_search` usa **DuckDuckGo → Brave → Bing** a través del Chrome ya controlado por CDP
  (sin API key y sin TLS propio: el registro de crates disponible no resuelve `rustls`).
- **Cortesía con el servicio**: pausa mínima de 2 s entre búsquedas
  (`AGENT_WEB_MIN_INTERVAL_MS`), caché de 10 minutos y máximo 10 resultados.
- `web_fetch` abre una URL y devuelve su texto visible.

### Memoria persistente entre sesiones
- JSON versionado en `.agent/`, con `id` estable (mismo texto+tipo ⇒ no se duplica),
  contador de usos, utilidad e historial de versiones sustituidas.
- Tipos: `fact`, `lesson`, `skill`, `doc`. Límite configurable (`AGENT_MEMORY_MAX`, 500).
- Si el fichero se corrompe, se aparta como `memory.json.corrupto-*` en vez de perderse.

### Auto-mejora recursiva (RSI), acotada y auditable
El estado del arte a noviembre de 2026 es claro: la auto-mejora **acotada** es práctica de
ingeniería (memoria, skills, harness, evaluadores), mientras que la RSI **abierta** no está
demostrada y sigue limitada por evaluación, colapso y cómputo (survey RSI 2026; METR 2026;
IEEE Spectrum 2026; IBM 2026). Este proyecto implementa la parte sólida:

1. Tras un turno con herramientas, **cada agente y subagente** hace una llamada extra a
   **sí mismo** con un registro reducido a `memory_*`: extrae 0-3 `lesson`/`skill`/`fact`
   reutilizables. La memoria es compartida, así que lo aprendido por un subagente queda
   disponible para el coordinador y los siguientes subagentes.
2. Cada mejora puede sustituir una anterior (`replaces`), subiendo versión y **archivando**
   la vieja en `superseded` (reversible con git o `memory_forget`).
3. `memory_feedback` ajusta el peso de lo que demostró ser útil.
4. Las `skill` se inyectan como índice en el prompt de los siguientes turnos.

La RSI de este proyecto se queda en las capas externas al modelo, que son las que hoy
demuestran mejoras medibles:

- **Memoria y contexto evolutivos**: la RSI busca antes de guardar, sustituye recuerdos
  obsoletos con `replaces`, poda con `memory_forget` (reversible, queda archivado) y ajusta
  pesos con `memory_feedback`. Un recuerdo marcado como inútil baja en el ranking para
  evitar el arrastre de contexto.
- **Síntesis y poda de herramientas**: `tool_create` autoprueba el script antes de aceptarlo,
  `tool_list` muestra el inventario y `tool_remove` lo poda; las skills se crean con
  `skill_create`.
- **Evaluación objetiva**: los cambios de memoria se auditan en `.agent/memory.json`
  (`superseded`) y la verificación de código son los tests y `cargo check`.

Riesgos conocidos y cómo se frenan:

- **Falsos positivos / reward hacking**: el cierre de un objetivo exige al menos una tarea
  completada y verificada por `goal_verify` con comandos permitidos y exit 0; la evidencia
  textual no basta. La RSI solo cuenta cambios reales de memoria (`memory_save`,
  `memory_forget`, `memory_feedback`), no búsquedas ni listados.
- **Arrastre de contexto**: la RSI busca antes de guardar, sustituye con `replaces`, poda con
  `memory_forget` y ajusta pesos con `memory_feedback`; un recuerdo marcado como inútil cinco
  veces sale del ranking (sigue archivado y se puede recuperar). La sesión y los ciclos
  tienen topes de tamaño e historial.
- **Deriva de objetivo y bucles**: `pursue` aplica presupuesto de ciclos por hora y total,
  pausa tras tres respuestas idénticas, y el bucle del agente corta llamadas repetidas
  (`bucle detectado`).

Lo que **no** hace y por qué: no reescribe su propio código, sus prompts ni sus pesos, no
cambia su evaluador ni se auto-entrena. La RSI completa (modificar arquitectura y pesos de
forma autónoma) sigue siendo investigación y hoy depende de supervisión humana para definir
el objetivo y la rúbrica. Las mejoras son datos, no código, y se revisan.

### Subagentes en varios niveles
- `delegate` (uno) y `delegate_many` (varios en paralelo, con `thread::scope`).
- Cada subagente tiene su **propio modelo según rol** (`planner`, `worker`, `coder`, `fast`)
  y su propio juego de herramientas (el `fast` no puede escribir ni borrar).
- Límites: `--max-depth` (3), `--max-agents` (12), y paralelismo real derivado del hardware.
- El hardware se **mide en cada arranque** (`/proc/meminfo`, núcleos, `nvidia-smi`):
  presupuesto = RAM·0.5 + VRAM·0.85; de ahí salen el nivel (Small/Medium/Large),
  los subagentes simultáneos y el tamaño máximo de modelo. En este equipo (24 núcleos,
  32 GB, RTX 4060 8 GB) salen 2 en paralelo y modelos ≤ ~19B.
- **Máximo 3 descargas de modelos por proyecto**, con registro persistente en
  `.agent/models.json` y validación antes de descargar (`--pull`, `model_pull`).

### Agentes propios (coordinadores y subagentes)

Aparte de los roles fijos (`planner`, `worker`, `coder`, `fast`), el agente puede
crear coordinadores y subagentes con nombre propio en `.agent/agents/<name>.md`.
`agent_create` los guarda, `agent_list` los lista y `delegate` / `delegate_many`
los aceptan por nombre. El prompt de sistema los anuncia y cada uno usa su rol
base para elegir modelo y herramientas; `write`, `shell` y `delegate` restringen
lo que puede hacer.

```markdown
---
name: reviewer
role: worker
when: cuando haya que revisar un diff
write: false
shell: true
delegate: false
---

Instrucciones del agente...
```

Flujo de coordinación de ejemplo incluido en `.agent/agents/`:

| Fichero | Quién lo usa | Qué SÍ hace | Qué NO hace |
|---|---|---|---|
| `.agent/agents/orchestrator.md` | coordinador | Lee el objetivo, divide tareas, escribe `.agent/handoff/task.md`, lee `.agent/handoff/report.md` y `.agent/handoff/review.md`, y vuelve a delegar en el mismo subagente lo que esté incompleto hasta que quede completo y aprobado. | No edita código. |
| `.agent/agents/implementer.md` | implementador (`.agent/wt-implementer`) | Lee `.agent/handoff/task.md`, edita código solo en su worktree y guarda resumen + diff en `.agent/handoff/report.md`. | No toca `main` ni hace merge. |
| `.agent/agents/reviewer.md` | revisor (`.agent/wt-reviewer`) | Ejecuta `git diff main...feat/implementer`, busca bugs/regresiones y escribe `APROBADO` o fallos en `.agent/handoff/review.md`. | No edita código de producción. |

Los handoffs y los worktrees viven dentro del workspace para que el sandbox de
rutas los acepte. Crear los worktrees una vez:

```bash
git worktree add .agent/wt-implementer -b feat/implementer
git worktree add .agent/wt-reviewer -b feat/reviewer
```

Después pide el flujo al agente raíz: delega en `orchestrator` (o directamente en
`implementer` y `reviewer`).

Cada delegador verifica el resultado de sus subagentes antes de darlo por bueno: si
una tarea queda incompleta o falla, la vuelve a delegar en el mismo subagente con
la lista concreta de lo que falta, y repite hasta que esté completa y comprobada.

### Web generada: `llms.txt` para agentes

Cuando el encargo produce una web o servicio web, los prompts (coordinador, rol
`coder` y agentes de ejemplo) exigen crear en la raíz pública un `llms.txt`
(plural, no `llm.txt`) siguiendo la propuesta [llmstxt.org](https://llmstxt.org)
v2.1: H1 con el nombre, cita con un resumen, línea `Base URL:`, y secciones H2
con enlaces markdown y una nota breve (documentación, servicios, API, páginas
clave). Conviene ofrecer versiones `.md` de las páginas importantes, enlazarlas
con `rel="alternate" type="text/markdown"` y apuntar al archivo con
`rel="describedby"`. Si la web recibe eventos externos (pagos, CI, formularios),
los webhooks se implementan con verificación de firma y se documentan en
`llms.txt` (ruta, método, cabecera y eventos). No es un estándar oficial como
`robots.txt`: Google Search dice ignorarlo, pero ayuda a los agentes que lean la
web a encontrar lo que importa sin recorrerla entera.

### Señales de coordinación

Cada `delegate` avisa del ciclo de vida de la tarea sin intervención del modelo:
`pendiente` al asignarla, `en_curso` al arrancar el subagente y `terminada` (con
la solución) o `fallida` (con el error) al acabar. El coordinador y los
subagentes tienen además:

- `signal_send`: envía una señal manual a otro involucrado (por defecto al
  coordinador) con tarea, estado y mensaje.
- `signal_list`: lista las señales, filtradas por tarea si se indica.
- `signal_wait`: espera una señal nueva (filtros por tarea, estado y `after`,
  con plazo en segundos).

En la TUI (`--tui`), la columna derecha muestra el grupo «Tareas» con el último
estado de cada tarea delegada (`pendiente`, `en_curso`, `terminada`, `fallida`).

### Detección de bucles en agentes

Si un agente o subagente repite la misma llamada con los mismos argumentos (tres veces
seguidas, o tres veces con el mismo resultado dentro de la ventana reciente), se corta el
turno con el error «bucle detectado … la tarea queda sin completar». En un subagente la
señal de la tarea pasa a `fallida` con ese aviso, y el coordinador la ve y puede relanzarla
con una variante (otro enfoque, más contexto o dividida). `signal_wait` está exento porque
repetirlo es un sondeo legítimo.

### Memoria de sesión del coordinador

El coordinador recibe en cada turno, dentro del prompt de sistema, las peticiones
del usuario de la sesión y el encargo y la respuesta de cada tarea delegada
(incluidos los reintentos y fallos). Así sigue recordándolas aunque se recorte el
historial de mensajes. Los subagentes reciben la petición del usuario en su
prompt. `/new` limpia el historial, las señales y esta memoria. El historial se
recorta por presupuesto de 120 000 caracteres (la ventana configurada es de
121k tokens).

### Objetivo persistente y ejecución prolongada (`/goal`, `--goal`, `--daemon`)
- El objetivo raíz y el historial de ciclos se guardan en `.agent/goal.json`; repetir el
  mismo `--goal` reanuda el estado, no lo reinicia. Un objetivo activo impide sustituirlo
  silenciosamente por otro.
- `--goal-attempts` define el tamaño de cada lote de trabajo, no el límite total de la misión.
- `--goal "objetivo" --daemon` inicia y persigue el objetivo en lotes sucesivos; el daemon
  también reanuda un objetivo activo al reiniciarse. Los resultados se anexan a
  `.agent/runs/goal.log`.
- `--daemon-once` ejecuta un lote y sale; `--daemon` mantiene el proceso vivo.
- Supervisor de usuario systemd disponible en `contrib/systemd/agent-goal.service`.
  Ajusta la ruta del binario y workspace; después instala con:
  `mkdir -p ~/.config/systemd/user && cp contrib/systemd/agent-goal.service ~/.config/systemd/user/`
  `systemctl --user daemon-reload && systemctl --user enable --now agent-goal.service`.
  Para mantenerlo activo tras cerrar sesión y arrancarlo al iniciar el equipo:
  `loginctl enable-linger "$USER"` (puede requerir autorización del sistema).
  Consulta el estado con `systemctl --user status agent-goal.service` y logs con
  `journalctl --user -u agent-goal.service -f`.
- El daemon adquiere un bloqueo exclusivo del workspace (`.agent/daemon.lock`) mediante `flock`; una segunda instancia falla sin tocar el objetivo. El kernel libera el bloqueo al morir el proceso, por lo que no quedan locks obsoletos tras un crash.
- Los resúmenes de los últimos 500 ciclos se conservan para continuidad; el contador total
  es acumulativo. Se archivan hasta 100 objetivos completados.
- Solo el agente raíz puede cerrar el objetivo global mediante `goal_done`. Los subagentes
  devuelven resultados al agente raíz.
- El agente raíz dispone de `goal_task` para crear/actualizar tareas, dependencias y checks
  de aceptación, iniciar tareas, aportar evidencia y consultar el plan. El plan descompone la
  petición en SER (rol, criterios y comportamiento), TENER (recursos y entregables), HACER
  (acciones y resultado final) y VALOR (qué extra aportar además de lo pedido que encantaría
  al usuario); esas tareas también se delegan, revisan y verifican como el
  resto. Si el entregable necesita recursos que el modelo no genera (música, imágenes,
  vídeos, fuentes), el prompt exige buscar y descargar uno con licencia libre o copyleft
  compatible (dominio público, CC0, CC-BY, GPL/CC-BY-SA…), comprobar que no está vacío y
  anotar su origen y licencia, en vez de crear un fichero vacío. Si el entregable es una
  web, añade un `llms.txt` en la raíz pública (ver «Web generada: `llms.txt` para
  agentes»). El grafo se guarda en `.agent/goal.json`; rechaza dependencias inexistentes/cíclicas
  y no permite saltárselas.
- `goal_verify` es un evaluador determinista separado: ejecuta los checks de aceptación de cada tarea
  (cualquier comando de shell, con atajos estrictos para cargo test/clippy/check/fmt, git diff --check,
  pytest, npm test, go test y make test, y comandos libres como `blood build` o `test -f entrega.md`).
  Una tarea no queda verificada por una declaración textual; los checks deben terminar con exit 0.
  Cambiar el título, las dependencias o los checks invalida la verificación anterior.
- `goal_done` no permite cerrar el objetivo mientras haya tareas pendientes, en curso o no verificadas, y exige al menos una tarea verificada con `goal_verify`.
- Cada ciclo recibe el plan y el diario de fallos para reanudar el trabajo tras una interrupción.
- El governor pausa el objetivo tras tres resultados consecutivos idénticos (incluidos errores
  del proveedor), registra el motivo y evita quemar ciclos sin progreso. Para reanudar, vuelve
  a pasar el mismo objetivo con `--goal`; un objetivo pausado no se sustituye por otro.
- Presupuesto por defecto: 120 ciclos por hora y 50.000 ciclos acumulados por objetivo.
  Ajustable con `AGENT_GOAL_MAX_CYCLES_PER_HOUR` y `AGENT_GOAL_MAX_CYCLES_TOTAL`; al
  agotarse, el objetivo se pausa y solo se reanuda explícitamente tras revisar el consumo.
- **Ensayo prolongado de persistencia (manual)**
- Ejecuta un harness sintético de larga duración que reabre `.agent/goal.json`, completa ciclos y simula una interrupción cada 17 iteraciones entre la intención y el resultado de una herramienta.
- El harness reconcilia únicamente operaciones sintéticas; no llama a proveedores, red ni herramientas externas.
- Por defecto dura 48 horas y registra cada minuto duración, iteraciones, recuperaciones, tamaño del estado y pico de RSS en Linux.
- Ejecutar: `bash scripts/goal-soak.sh` (el script no requiere permiso de ejecución). Ajustar con `AGENT_GOAL_SOAK_SECONDS` y `AGENT_GOAL_SOAK_INTERVAL_MS`.
- El test es ignorado por CI de forma deliberada. Una ejecución corta valida el harness, pero **no** satisface el criterio de soak de varios días. Registrar duración y resultado real antes de cerrar la issue.

El diario causal conserva hasta 200 fallos con fingerprint, categoría, síntoma y estrategia
  probada. `goal_failure` bloquea repetir el mismo fingerprint+estrategia salvo que el agente
  declare y describa un cambio de condiciones; los últimos fallos se inyectan en los ciclos
  siguientes para reducir bucles de ensayo idéntico.
- **Criterios no ejecutables:** el evaluador ejecuta comandos de shell y usa su exit code; los
  criterios cualitativos deben traducirse a un comando o script verificable en el workspace.

### Webhooks y eventos

Dos direcciones, sin dependencias nuevas (HTTP con `std::net` y salida con `curl`):

- **Entrada (`agent --webhook`)**: escucha en `AGENT_WEBHOOK_ADDR` (defecto
  `127.0.0.1:8787`) y ofrece `GET /health` y `POST /hook` (también `/webhook`).
  Exige `AGENT_WEBHOOK_SECRET` en `X-Webhook-Secret` o `Authorization: Bearer`.
  El cuerpo es texto plano (objetivo, rol `worker`) o JSON
  `{"goal": "...", "role": "worker|coder|planner|fast|<agente propio>"}`.
  Responde `202 {"ok":true,"id":"..."}` y ejecuta la tarea en un subagente
  en cola (tope 32, `429` si se llena); el resultado se anexa a
  `.agent/runs/events.log`. Límites: cabeceras 16 KiB y cuerpo 32 KiB (`413`).
- **Idempotencia**: si el emisor manda `X-Webhook-Id` o `Idempotency-Key`, el
  id se guarda en `.agent/webhook_events.json` (últimos 500). Un reintento por
  corte de conexión devuelve `200 {"ok":true,"duplicate":true}` y no repite la
  tarea. Sin id, cada entrega se ejecuta. Un evento solo se encola tras leer el
  cuerpo completo; si la conexión se corta antes, no se ejecuta nada.
- **Salida**: si existe `AGENT_WEBHOOK_URL`, el agente envía por `curl` un JSON
  `{"event": "...", "text": "...", "at": ...}` (con `Authorization: Bearer`
  si hay `AGENT_WEBHOOK_TOKEN`). Eventos: `goal_batch` (cada lote del daemon),
  `schedule_task` (tarea de la agenda), `goal_completed` y `goal_paused`. Es
  best-effort: un fallo se avisa por stderr y no detiene el agente; no se
  reintenta solo para no duplicar efectos.

Ejemplo:

```bash
AGENT_WEBHOOK_SECRET=s3creta cargo run -- --webhook
curl -X POST http://127.0.0.1:8787/hook \
  -H 'X-Webhook-Secret: s3creta' -H 'X-Webhook-Id: github-push-123' \
  -H 'Content-Type: application/json' \
  -d '{"goal":"revisa el último push y pasa los tests","role":"coder"}'
```

### Agenda de tareas
- `schedule_add` / `schedule_list` / `schedule_remove` y `--every 30m --task "..."`.
- `--daemon` ejecuta lo vencido cada 20 s con un subagente, guarda log en
  `.agent/runs/<id>.log` y actualiza la próxima ejecución. `--daemon-once` ejecuta
  los vencimientos una vez y sale.
- Intervalos: `30s`, `5m`, `2h`, `1d`; mínimo 10 s.

### Autoextensión en Python
- **Tools**: `tool_create` escribe `.agent/tools/<name>.py` (+ `.json` con el esquema).
  El script lee los argumentos JSON por **stdin** y escribe el resultado por **stdout**.
  Se **autoprueba** antes de registrarse; si falla, se borra y se devuelve el error.
  `tool_list`, `tool_remove`.
- **Skills**: `skill_create` guarda procedimientos en `.agent/skills/<name>.md` con su
  condición de uso; `skill_list`, `skill_read`. Aparecen en el prompt automáticamente.
- **Agentes**: `agent_create` guarda coordinadores y subagentes en
  `.agent/agents/<name>.md`; `agent_list` los lista. `delegate` los acepta por nombre.
- **MCP**: dos transportes. `mcp_add` conecta un servidor **stdio** (`command`,
  `args`, `env`) o **remoto** (`url`, `headers`) y lo guarda en `.agent/mcp.json`;
  `mcp_create` genera un servidor MCP en Python o instala el código dado, lo arranca
  y verifica el `initialize` + `tools/list`. `mcp_servers`, `mcp_tools`, `mcp_call`.
  Los `.py` de `.agent/mcp` siguen funcionando como servidores stdio. Un proceso por
  llamada, con timeout de 30 s; el remoto usa Streamable HTTP (JSON o SSE).

  ```json
  { "servers": {
      "files":  { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "."] },
      "remoto": { "url": "https://ejemplo.com/mcp", "headers": { "Authorization": "Bearer ..." } }
  } }
  ```

### Sistema
| Área | Herramienta | Requisitos |
|---|---|---|
| Shell / ficheros | `shell`, `fs_read`, `fs_write`, `fs_list`, `fs_mkdir`, `fs_delete` | — |
| Navegador | `browser` (open/text/click/type/eval/screenshot) | Chrome/Chromium |
| Música y cine | `media` (status/play/pause/next/volume/open) | `playerctl` + `mpv`/`vlc` |
| Escritorio | `gui` (windows/focus/click/type/key/scroll/screenshot) | `xdotool` (+`wmctrl`), `ffmpeg` |
| Visión | `vision` (capture/look): captura con `spectacle` en `.sandbox/<imagen>` y la lee un modelo con visión (`qwen4-vision` o `AGENT_VISION_MODEL`) | `spectacle` (o `grim`/`scrot`/`import`/`ffmpeg`) |
| Correo | `mail` (folders/list/read/send) | `himalaya` configurado |
| Telegram | `telegram` (send/poll) y `--telegram` | `curl` + `TELEGRAM_BOT_TOKEN` |
| Voz | `voice` (say/listen) y `--voice` | `piper` (voz femenina) o `espeak-ng`; `whisper-cli` + `arecord` |
| Agenda | `schedule_*` | — |
| Modelos | `model_pull`, `system_info` | Ollama |

Voz: TTS prioriza **Piper** (`AGENT_PIPER_MODEL=/ruta/voz.onnx`, p. ej. `es_ES-davefx-medium`
o una voz femenina `es_ES-*`); si no está, usa `espeak-ng -v es+f3`. STT con **whisper.cpp**
(`AGENT_WHISPER_MODEL=/ruta/ggml-base.bin`) grabando con `arecord`.

## Diseño (patrones + KISS)

Crate plano de un solo contexto: sin `contracts.rs`, `domain/` ni `adapters/`. La
tabla separa las cuatro capas por lo que hacen, no por directorios.

### Arranque y CLI

| Módulo | Qué hace | Patrón |
|---|---|---|
| `main.rs` | cablea dependencias y despacha el modo | Composition root |
| `cli.rs` | banderas, `Config` y `--help` | Parse + ayuda |
| `startup.rs` | elección de backend al arrancar | Selección |
| `app.rs` | construcción del agente raíz | Builder |
| `repl.rs` | bucle interactivo y comandos `/` | REPL |
| `daemon.rs` | daemon, agenda y canales Telegram/voz | Runner de bucles |
| `daemon_lock.rs` | `flock`: un solo daemon por workspace | Guard |

### Agente y orquestación

| Módulo | Qué hace | Patrón |
|---|---|---|
| `agent.rs` | RAG → pensar → actuar → observar → RSI | Template Method |
| `orchestra/mod.rs` | subagentes en varios niveles | Mediator |
| `orchestra/limits.rs` | límites fijos y mandato repartido | Value object |
| `orchestra/slots.rs` | reserva de huecos y presupuesto | Pool |
| `orchestra/spawn.rs` | crear y ejecutar un subagente | Spawn |
| `tools.rs` | `Tool` + registro por rol | Command + Registry |
| `ext.rs` | tools Python y skills | Plugin (stdin→stdout) |
| `agents.rs` | agentes propios en `.agent/agents/` | Registro + Command |
| `mcp/mod.rs` | config `.agent/mcp.json` y despacho por transporte | Ports |
| `mcp/stdio.rs` | servidor local por stdin/stdout | Adapter |
| `mcp/remote.rs` | Streamable HTTP (JSON o SSE) | Adapter |
| `mcp/tools.rs`, `mcp/manage.rs` | tools MCP: usar y dar de alta | Command |

### Proveedores y modelos

| Módulo | Qué hace | Patrón |
|---|---|---|
| `provider.rs` | `LlmProvider` para tres backends + `Embedder` | Strategy + Adapter |
| `models.rs` | catálogo, elección por rol y descargas | Policy + registro |
| `profiles.rs` | endpoints con nombre (`.agent/providers.json`) | Registro |
| `switching.rs` | cambio en caliente de backend y modelo | Hot swap |
| `session.rs` | último provider/modelo en `.agent/session.json` | Persistencia de sesión |
| `hardware.rs` | detección y presupuesto de RAM/VRAM | Probe |

### Capacidades y estado

| Módulo | Qué hace | Patrón |
|---|---|---|
| `memory.rs` | BM25 + coseno + memoria persistente | Repository |
| `web.rs` | DDG/Brave/Bing por CDP | Strategy + caché/throttle |
| `browser.rs` | Chrome por CDP sobre WebSocket | Adapter |
| `media.rs` | audio/vídeo, escritorio y correo | Adapter de herramientas |
| `scheduler.rs` | tareas periódicas persistentes | Scheduler |
| `goals.rs` | metas con evidencia y verificación | State + retry |
| `rules.rs` | `AGENTS.md` y `.agent/rules.md` al prompt | Carga de reglas |
| `info.rs` | bloque de estado de `/info` | Presentación |

## Seguridad y límites reales

- Rutas confinadas al workspace (se rechazan `..` y absolutas externas); **no** resuelve
  symlinks y `sh` puede escribir fuera si el comando lo pide: no es un sandbox de seguridad.
- El navegador solo acepta `http(s)://` y `file://`; comparte una pestaña entre subagentes.
- Las tools Python se ejecutan con los permisos del usuario: revísalas antes de confiar.
- Telegram/voz requieren credenciales y binarios externos; sin ellos las herramientas
  responden con un error explicativo, no se cae el agente.

## Verificación

```bash
cargo test                # 94 tests en verde, 3 ignorados
cargo check               # sin warnings
cargo test -- --ignored   # los 3 de la tabla, cada uno con su motivo
```

Los 3 ignorados no fallan por CI: se ejecutan a mano y cada uno lo dice en su
atributo `#[ignore = "..."]`.

| Test | Por qué está ignorado |
|---|---|
| `browser.rs` | abre Chrome headless de verdad |
| `goals.rs` | soak de 48 h; se lanza con `scripts/goal-soak.sh` |
| `memory.rs` | es un banco de medida, no una aserción |

Estado comprobado en este equipo: `cargo check` y `cargo test` en verde
(99 passed, 0 failed, 3 ignored); elección de modelo excluyendo embeddings;
tools Python y servidor MCP creados y ejecutados de verdad en tests; el backend
PolyStrata autodetectado y usado de verdad contra un motor en marcha.
