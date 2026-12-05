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
npm run build                 # tsc --noEmit + vite build
cd src-tauri && cargo check   # backend
cd src-tauri && cargo test    # 27 tests: parsers md/java/kt/cs/sql, SRS, importador, exámenes, seed
```

## Atajos de teclado

| Atajo | Acción |
|---|---|
| `Ctrl+1…5` | Dashboard, Apuntes, Flashcards, Exámenes, Importar |
| `Espacio` | Voltear flashcard |
| `1` / `2` / `3` | Difícil / Bien / Fácil (tras voltear) |
| `1…n`, `←`/`→`, `Enter` | Elegir opción y navegar en un examen |
| `Ctrl+S` | Guardar apunte en el editor |
| `Esc` | Cerrar modal |

## Arquitectura

```
src-tauri/src/
├─ lib.rs              Builder, setup() (migraciones + seed), registro de comandos
├─ db.rs               SQLite (WAL, foreign_keys), migraciones con PRAGMA user_version, SHA-256
├─ error.rs            AppError (thiserror) serializado como { kind, message }
├─ models.rs           DTOs serde camelCase
├─ srs.rs              Repetición espaciada (SM-2 de 3 botones)
├─ seed.rs             Datos iniciales
├─ commands/           modules · notes · flashcards · exams · dashboard · import · settings
└─ importer/
   ├─ mod.rs           walkdir + mapeo subcarpeta→módulo + persistencia transaccional con dedupe
   ├─ markdown.rs      Extractor sobre el AST de pulldown-cmark
   ├─ code_parser.rs   Extractor regex para .java .kt .cs .sql
   ├─ git.rs           git clone --depth 1 / git pull --ff-only (tokio::process)
   └─ ai.rs            Ollama /api/generate o API OpenAI /v1/chat/completions (reqwest + rustls)
src/
├─ lib/                api.ts (invoke tipado), types.ts, languages.ts
├─ context/            AppContext: módulo activo, Pomodoro global, toasts
├─ components/         Sidebar, Markdown (GFM + callouts), CodeBlock (highlight.js), Modal, ui
└─ pages/              Dashboard, Notes (+ cheatsheet), Flashcards, Exams, Import
```

**Tablas SQLite:** `modules`, `notes` (hash SHA-256 único), `flashcards` (estado SRS + hash único), `reviews`, `questions` (opciones JSON), `exam_attempts`, `exam_answers`, `study_sessions`, `settings`.

**Repetición espaciada:** *Difícil* reinicia la tarjeta (vuelve mañana y se repite una vez al final de la sesión). *Bien* aplica intervalos 1 → 3 → intervalo × facilidad. *Fácil* sube la facilidad y aplica un bonus ×1.3 (máx. 365 días). El **dominio** de un módulo es la media de `min(intervalo, 21) / 21`.

**Permisos (capabilities):** `src-tauri/capabilities/default.json` concede solo `core:default` y `dialog:default`; git y HTTP se ejecutan en Rust, no desde el webview.

## Importador y convenciones de comentarios recomendadas

Se recorren las carpetas recursivamente ignorando `.git`, `target`, `bin`, `obj`, `build`, `.gradle`, `.idea`, `node_modules` (y carpetas ocultas). Cada **subcarpeta de primer nivel** se convierte en un módulo (o todo va a un módulo existente). Los archivos idénticos (SHA-256) no se duplican, así que reimportar es seguro.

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

Se reconocen `SELECT`/`WITH` (con detección de `JOIN`), `CREATE TABLE/VIEW/INDEX/TRIGGER/PROCEDURE/FUNCTION` (bloques `BEGIN … END`), `INSERT`, `UPDATE`, `DELETE` y `ALTER`.

Por cada declaración documentada se generan dos tarjetas: **comentario → firma/implementación** y **código → propósito** (el anverso muestra el código *sin* comentarios).

### Enriquecimiento con IA (opcional)

Marca «Enriquecer con Ollama» al importar. Con `ollama serve` escuchando en `http://localhost:11434` se envían hasta 8 archivos nuevos para generar tarjetas conceptuales y de «detecta el error» en JSON. Para una API compatible con OpenAI usa un endpoint terminado en `/v1` (la API key no se guarda en disco). Si no hay servicio, la importación continúa con la generación determinista.

## Nota sobre Windows con toolchain GNU

El `crate-type` no incluye `cdylib`: solo lo necesitan las builds móviles, y con `x86_64-pc-windows-gnu` un cdylib de Tauri supera el límite de 65 535 exports del linker. El aviso de linker `.rsrc merge failure: multiple non-default manifests` que puede aparecer con GNU es inocuo. Con el toolchain MSVC no aparece ninguno de los dos.
