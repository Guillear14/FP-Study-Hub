# FP Study Hub

Aplicación de escritorio **nativa, offline-first** para estudiar los módulos de un ciclo de FP de desarrollo (DAM/DAW): apuntes Markdown + código, flashcards con repetición espaciada, simulador de exámenes, dashboard de progreso y Pomodoro.

Construida con **Tauri v2** (backend Rust + SQLite embebido) y **React + TypeScript + Vite + Tailwind CSS**. Sin servidores: el frontend habla con Rust únicamente mediante `invoke()`.

## Requisitos previos

| Herramienta | Versión | Notas |
|---|---|---|
| Rust | ≥ 1.80 (`rustup`) | Toolchain MSVC (recomendado) o GNU en Windows |
| Node.js | ≥ 20 | incluye `npm` |
| Git | cualquiera | solo para importar repositorios |
| WebView2 | — | ya incluido en Windows 10/11 |
| Ollama | opcional | `ollama pull llama3.2` para el enriquecimiento IA |

Dependencias de sistema por plataforma: <https://v2.tauri.app/start/prerequisites/>
(Windows: *Microsoft C++ Build Tools*; Linux: `libwebkit2gtk-4.1-dev`, `build-essential`, `libssl-dev`, `librsvg2-dev`; macOS: Xcode CLT).

## Ejecutar en desarrollo

```bash
npm install
npm run tauri dev
```

La primera compilación de Rust tarda unos minutos. Al arrancar, `setup()` crea la base de datos en el directorio de datos de la app, aplica las migraciones y, si está vacía, carga los **datos semilla** (4 módulos DAM, 9 apuntes, 12 flashcards y 15 preguntas).

| SO | Base de datos | Repos clonados |
|---|---|---|
| Windows | `%APPDATA%\com.fpstudyhub.app\fp_study_hub.db` | `…\com.fpstudyhub.app\repos\` |
| macOS | `~/Library/Application Support/com.fpstudyhub.app/` | idem `/repos` |
| Linux | `~/.local/share/com.fpstudyhub.app/` | idem `/repos` |

## Empaquetar el ejecutable nativo

```bash
npm run tauri build
```

Instaladores en `src-tauri/target/release/bundle/` (`.msi`/`.exe` NSIS en Windows, `.dmg`/`.app` en macOS, `.deb`/`.AppImage` en Linux).

## Verificación

```bash
npm run build                                     # tsc --noEmit + vite build
cd src-tauri && cargo clippy --all-targets -- -D warnings
cd src-tauri && cargo test                        # parsers md/java/kt/cs/sql (casos reales y límite), SRS con fechas fijas, migración v2, reimportación, git, exámenes, seed
```

## Atajos de teclado

| Atajo | Acción |
|---|---|
| `Ctrl+1…5` | Dashboard, Apuntes, Flashcards, Exámenes, Importar (con un examen en curso pide confirmación) |
| `Espacio` | Voltear flashcard |
| `1` / `2` / `3` | Difícil / Bien / Fácil (tras voltear) |
| `1…n`, `←`/`→`, `Enter` | Elegir opción y navegar en un examen (se ignoran con Ctrl/Alt, en campos de texto o con un modal abierto) |
| `Ctrl+S` | Guardar apunte en el editor |
| `Esc` | Cerrar modal |

## Arquitectura

```
src-tauri/src/
├─ lib.rs              Builder, setup() (migraciones + seed), registro de comandos
├─ db.rs               SQLite (WAL, foreign_keys), migraciones con PRAGMA user_version, SHA-256,
│                      Db::run → toda consulta se ejecuta en spawn_blocking, nunca en el hilo de la UI
├─ error.rs            AppError (thiserror) serializado como { kind, message }
├─ models.rs           DTOs serde camelCase
├─ srs.rs              Repetición espaciada (SM-2 de 3 botones)
├─ seed.rs             Datos iniciales
├─ commands/           modules · notes · flashcards · exams · dashboard · import · settings
└─ importer/
   ├─ mod.rs           walkdir + mapeo subcarpeta→módulo + persistencia transaccional con dedupe
   ├─ markdown.rs      Extractor sobre el AST de pulldown-cmark
   ├─ code_parser.rs   Lexer con estado (cadenas, text blocks, verbatim, comentarios anidados) + regex
   │                   para .java .kt .cs; escáner SQL con BEGIN…END, DELIMITER, $$ y GO
   ├─ git.rs           git clone --depth 1 / git pull --ff-only (tokio::process, timeout 5 min, cancelable)
   └─ ai.rs            Ollama /api/generate o API OpenAI /v1/chat/completions (reqwest + rustls)
src/
├─ lib/                api.ts (invoke tipado), types.ts, languages.ts
├─ context/            AppContext: módulo activo, Pomodoro global (por hora de fin), importación en curso, toasts
├─ components/         Sidebar, Markdown (GFM + callouts), CodeBlock (highlight.js), Modal, ui
└─ pages/              Dashboard, Notes (+ cheatsheet), Flashcards, Exams, Import
```

**Tablas SQLite:** `modules`, `notes` (hash SHA-256 único por módulo + `source_key`/`source_hash`/`edited_locally` para reimportar), `flashcards` (estado SRS + hash único por módulo + `stale`), `reviews`, `questions` (opciones JSON), `exam_attempts`, `exam_answers`, `study_sessions`, `settings`.

**Migraciones:** la v2 reconstruye `notes` y `flashcards` (unicidad por módulo, columnas de reimportación) conservando ids, repasos y referencias; se comprueba con `PRAGMA foreign_key_check` antes de confirmar. Se aplica sola al abrir una base de datos existente.

**Repetición espaciada:** *Difícil* reinicia la tarjeta (vuelve mañana y se repite una vez al final de la sesión **como práctica**: esa segunda respuesta no se envía al SM-2, así que no penaliza dos veces). *Bien* aplica intervalos 1 → 3 → intervalo × facilidad. *Fácil* sube la facilidad y aplica un bonus ×1.3 (máx. 365 días). Los días que muestra cada botón los calcula el backend (`srs::preview`), con la misma fórmula que se aplica al responder. El **dominio** de un módulo es la media de `min(intervalo, 21) / 21`.

**Permisos (capabilities):** `src-tauri/capabilities/default.json` concede solo `core:default`, `dialog:allow-open` (selector de carpeta) y `opener:allow-open-url` limitado a `http(s)://*` (los enlaces de los apuntes se abren en el navegador del sistema). git y HTTP se ejecutan en Rust, no desde el webview.

## Importador y convenciones de comentarios recomendadas

Se recorren las carpetas recursivamente ignorando `.git`, `target`, `bin`, `obj`, `build`, `.gradle`, `.idea`, `node_modules` (y carpetas ocultas). Cada **subcarpeta de primer nivel** se convierte en un módulo (o todo va a un módulo existente). Los archivos idénticos (SHA-256) no se duplican dentro de un módulo, así que reimportar es seguro.

**Reimportar** (misma carpeta o misma URL; cada archivo se identifica por origen + ruta relativa):

- Archivo sin cambios → se omite.
- Archivo modificado → se actualiza el apunte; las tarjetas generadas **sin repasar** se sustituyen por las nuevas y las que ya tienen historial se conservan marcadas como **«origen modificado»** (al editarlas deja de mostrarse la marca).
- Apunte editado en la app → no se sobrescribe; se avisa en el resumen.

**Progreso y cancelación:** la importación informa de cada fase (git, análisis, IA, guardado) y se puede cancelar; sigue en segundo plano si cambias de vista. Solo puede haber una a la vez. Un clon cancelado o fallido se borra para no dejar carpetas a medias.

**Límites y codificación:** máx. 5 000 archivos, 64 MB en total y 512 KB por archivo (lo que se omite aparece en los avisos). Se detectan BOM UTF-8/UTF-16 y los archivos que no son UTF-8 se leen como Windows-1252 (avisando); los binarios se ignoran.

**Carpetas de repositorios:** cada URL se clona en `repos/<owner>-<repo>-<hash8>`, así `github.com/a/b` y `gitlab.com/a/b` no comparten carpeta. Git nunca pide credenciales de forma interactiva: los repos privados necesitan credenciales ya configuradas (SSH o gestor de credenciales). Las carpetas clonadas con versiones anteriores (`<owner>-<repo>`) ya no se usan y pueden borrarse.

### Markdown

```markdown
## Concepto                      ← cada ## / ### + su párrafo/código = 1 tarjeta
Explicación del concepto…

- **Término**: definición          ← tarjeta de definición
Término
: definición                       ← también vale

Q: ¿Pregunta?                      ← tarjeta pregunta/respuesta (también P:/R:)
A: Respuesta

> [!TIP]                           ← callouts NOTE / TIP / IMPORTANT / WARNING / CAUTION
> Se muestran destacados en el visor.
```

### Java / Kotlin

```java
/**
 * Busca un alumno por su id.          ← descripción (anverso de "comentario → firma")
 * @param id clave primaria            ← parámetros y retorno van al reverso
 * @return el alumno o null
 */
public Alumno findById(int id) {
    // Consulta parametrizada           ← comentarios internos = "pasos clave"
    ...
}
```

Un comentario `//` justo encima de una clase/función también vale. Las anotaciones (`@Override`) entre el comentario y la declaración se ignoran.

### C#

```csharp
/// <summary>Notifica a la vista que una propiedad cambió.</summary>
/// <param name="name">Nombre de la propiedad</param>
/// <returns>…</returns>
protected void OnPropertyChanged(string name) { … }
```

### SQL

```sql
-- Nota media por curso (comentario JUSTO encima, sin línea en blanco)
SELECT curso, AVG(nota) FROM alumno
GROUP BY curso   -- comentario interno = paso clave
HAVING COUNT(*) > 5;
```

Se reconocen `SELECT`/`WITH` (con detección de `JOIN`), `CREATE TABLE/VIEW/INDEX/TRIGGER/PROCEDURE/FUNCTION/EVENT` (bloques `BEGIN … END` anidados con `END IF`/`END LOOP`, `DELIMITER` de MySQL, `$$` de PostgreSQL y `GO` de SQL Server), `INSERT`, `UPDATE`, `DELETE`, `MERGE` y `ALTER`. Valen comentarios `--`, `#` y `/* … */`.

Por cada declaración documentada se generan dos tarjetas: **comentario → firma/implementación** y **código → propósito** (el anverso muestra el código *sin* comentarios).

### Enriquecimiento con IA (opcional)

Marca «Enriquecer con Ollama» al importar. Con `ollama serve` escuchando en `http://localhost:11434` se envían hasta 8 archivos nuevos para generar tarjetas conceptuales y de «detecta el error» en JSON. Para una API compatible con OpenAI usa un endpoint terminado en `/v1` (la API key no se guarda en disco). Si no hay servicio, la importación continúa con la generación determinista.

## Nota sobre Windows con toolchain GNU

El `crate-type` no incluye `cdylib`: solo lo necesitan las builds móviles, y con `x86_64-pc-windows-gnu` un cdylib de Tauri supera el límite de 65 535 exports del linker. El aviso de linker `.rsrc merge failure: multiple non-default manifests` que puede aparecer con GNU es inocuo. Con el toolchain MSVC no aparece ninguno de los dos.
