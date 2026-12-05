//! Datos iniciales: se cargan solo si la base de datos está vacía.

use rusqlite::{params, Connection};

use crate::commands::exams::insert_question;
use crate::db::{insert_card, sha256};
use crate::error::AppResult;
use crate::models::{CardDraft, QuestionInput};

struct SeedNote {
    title: &'static str,
    topic: &'static str,
    kind: &'static str,
    language: &'static str,
    content: &'static str,
}

struct SeedModule {
    name: &'static str,
    description: &'static str,
    color: &'static str,
    notes: &'static [SeedNote],
}

// ───────────────────────────── Acceso a Datos ─────────────────────────────

const AD_JDBC: &str = r##"# JDBC y el patrón DAO

> [!NOTE]
> **JDBC** (*Java Database Connectivity*) es la API estándar de Java para trabajar con bases de datos relacionales. Todo lo de este tema está en `java.sql`.

## Conexión con DriverManager

`DriverManager.getConnection()` abre una conexión física con la base de datos a partir de una URL JDBC, usuario y contraseña. Usa siempre *try-with-resources* para cerrarla.

```java
String url = "jdbc:mysql://localhost:3306/instituto";
try (Connection conn = DriverManager.getConnection(url, "dam", "dam")) {
    System.out.println("Conectado a " + conn.getMetaData().getDatabaseProductName());
}
```

## Statement vs PreparedStatement

| Característica      | Statement        | PreparedStatement          |
|---------------------|------------------|----------------------------|
| Parámetros          | Concatenación    | Marcadores `?`             |
| Inyección SQL       | Vulnerable       | Protegido                  |
| Rendimiento en bucle| Recompila        | Precompilada y reutilizable|

`PreparedStatement` precompila la sentencia y envía los parámetros por separado, por lo que **evita la inyección SQL**.

```java
String sql = "SELECT id, nombre, nota FROM alumno WHERE curso = ?";
try (PreparedStatement ps = conn.prepareStatement(sql)) {
    ps.setString(1, "2DAM");
    try (ResultSet rs = ps.executeQuery()) {
        while (rs.next()) {
            System.out.println(rs.getString("nombre") + " → " + rs.getDouble("nota"));
        }
    }
}
```

> [!WARNING]
> Nunca construyas SQL concatenando datos del usuario: `"... WHERE nombre = '" + nombre + "'"` es una puerta abierta a la inyección.

## Transacciones

Por defecto JDBC está en modo *autocommit*. Para agrupar varias operaciones de forma atómica se desactiva y se confirma o deshace manualmente.

```java
conn.setAutoCommit(false);
try {
    restarSaldo(conn, origen, importe);
    sumarSaldo(conn, destino, importe);
    conn.commit();
} catch (SQLException e) {
    conn.rollback();
    throw e;
}
```

## Patrón DAO

El **DAO** (*Data Access Object*) encapsula todo el acceso a datos de una entidad detrás de una interfaz, de modo que la lógica de negocio no conoce SQL ni JDBC.

- Una interfaz `AlumnoDao` con operaciones CRUD.
- Una implementación `AlumnoDaoJdbc` (otra podría ser JPA o un fichero).
- Los servicios dependen de la interfaz, no de la implementación.

## Glosario

- **ResultSet**: cursor con las filas devueltas por una consulta; se avanza con `next()`.
- **ORM**: mapeo objeto-relacional que traduce clases a tablas (Hibernate, JPA).
- **Pool de conexiones**: conjunto de conexiones reutilizables que evita abrir una por petición (HikariCP).

Q: ¿Qué método de `Connection` deshace una transacción?
A: `rollback()`, normalmente en el bloque `catch`.

Q: ¿Qué devuelve `executeUpdate()`?
A: Un `int` con el número de filas afectadas por un INSERT, UPDATE o DELETE.
"##;

const AD_DAO_JAVA: &str = r##"package dam.ad.dao;

import java.sql.*;
import java.util.ArrayList;
import java.util.List;

/**
 * Implementación JDBC del DAO de alumnos.
 */
public class AlumnoDaoJdbc implements AlumnoDao {

    private final Connection conn;

    public AlumnoDaoJdbc(Connection conn) {
        this.conn = conn;
    }

    /**
     * Inserta un alumno y devuelve la clave autogenerada.
     * @param alumno datos del alumno a guardar
     * @return id generado por la base de datos
     * @throws SQLException si la inserción falla
     */
    @Override
    public int insertar(Alumno alumno) throws SQLException {
        String sql = "INSERT INTO alumno (nombre, curso, nota) VALUES (?, ?, ?)";
        // Pedimos a JDBC que nos devuelva las claves generadas
        try (PreparedStatement ps = conn.prepareStatement(sql, Statement.RETURN_GENERATED_KEYS)) {
            ps.setString(1, alumno.getNombre());
            ps.setString(2, alumno.getCurso());
            ps.setDouble(3, alumno.getNota());
            ps.executeUpdate();
            // La clave está en la primera columna del ResultSet de claves
            try (ResultSet keys = ps.getGeneratedKeys()) {
                return keys.next() ? keys.getInt(1) : -1;
            }
        }
    }

    /**
     * Lista los alumnos de un curso ordenados por nota descendente.
     * @param curso código del curso, por ejemplo 2DAM
     * @return lista (posiblemente vacía) de alumnos
     */
    @Override
    public List<Alumno> listarPorCurso(String curso) throws SQLException {
        List<Alumno> lista = new ArrayList<>();
        String sql = "SELECT id, nombre, curso, nota FROM alumno WHERE curso = ? ORDER BY nota DESC";
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setString(1, curso);
            try (ResultSet rs = ps.executeQuery()) {
                // Mapeamos cada fila a un objeto del dominio
                while (rs.next()) {
                    lista.add(new Alumno(rs.getInt("id"), rs.getString("nombre"), rs.getString("curso"), rs.getDouble("nota")));
                }
            }
        }
        return lista;
    }
}
"##;

const AD_SQL: &str = r##"-- Tabla de alumnos con restricciones de integridad
CREATE TABLE alumno (
    id     INT AUTO_INCREMENT PRIMARY KEY,
    nombre VARCHAR(80) NOT NULL,
    curso  VARCHAR(10) NOT NULL,
    nota   DECIMAL(4,2) CHECK (nota BETWEEN 0 AND 10) -- nota media
);

-- Nota media por curso, solo cursos con más de 5 alumnos
SELECT curso, ROUND(AVG(nota), 2) AS media, COUNT(*) AS total
FROM alumno
GROUP BY curso -- agrupa por curso
HAVING COUNT(*) > 5 -- filtra grupos, no filas
ORDER BY media DESC;

-- Alumnos con el nombre de su tutor: LEFT JOIN conserva alumnos sin tutor
SELECT a.nombre, t.nombre AS tutor
FROM alumno a
LEFT JOIN tutor t ON t.curso = a.curso;

-- Registra en auditoría cualquier cambio de nota
CREATE TRIGGER trg_auditoria_nota
AFTER UPDATE ON alumno
FOR EACH ROW
BEGIN
    INSERT INTO auditoria (alumno_id, nota_antes, nota_despues, fecha)
    VALUES (OLD.id, OLD.nota, NEW.nota, NOW());
END;
"##;

// ─────────────────────────── Desarrollo de Interfaces ───────────────────────────

const DI_MVVM: &str = r##"# MVVM y data binding en WPF

## Patrón MVVM

**Model-View-ViewModel** separa la interfaz (View, XAML) de la lógica de presentación (ViewModel) y de los datos (Model). La vista no tiene lógica en el *code-behind*: todo se comunica mediante **enlaces de datos** y **comandos**.

- **Model**: entidades y reglas de negocio.
- **View**: XAML declarativo, sin lógica.
- **ViewModel**: expone propiedades y comandos que la vista enlaza.

## INotifyPropertyChanged

Para que la vista se actualice cuando cambia una propiedad, el ViewModel implementa `INotifyPropertyChanged` y lanza el evento `PropertyChanged`.

```csharp
public class AlumnoViewModel : INotifyPropertyChanged
{
    private string _nombre = "";
    public string Nombre
    {
        get => _nombre;
        set { _nombre = value; OnPropertyChanged(); }
    }

    public event PropertyChangedEventHandler? PropertyChanged;
    protected void OnPropertyChanged([CallerMemberName] string? prop = null)
        => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(prop));
}
```

## Modos de binding

```xml
<TextBox Text="{Binding Nombre, Mode=TwoWay, UpdateSourceTrigger=PropertyChanged}" />
<TextBlock Text="{Binding Nombre, Mode=OneWay}" Foreground="#FF6366F1" />
```

| Modo           | Dirección                  | Uso típico            |
|----------------|----------------------------|-----------------------|
| OneWay         | Origen → Vista             | Etiquetas             |
| TwoWay         | Origen ↔ Vista             | Formularios           |
| OneTime        | Solo al inicializar        | Datos estáticos       |
| OneWayToSource | Vista → Origen             | Casos especiales      |

> [!TIP]
> `UpdateSourceTrigger=PropertyChanged` actualiza el ViewModel en cada pulsación; por defecto un `TextBox` lo hace al perder el foco.

## Comandos con ICommand

Los botones no usan eventos `Click` sino comandos (`ICommand`) enlazados a la propiedad `Command`. Una implementación habitual es `RelayCommand`, que recibe un `Action` y un `Func<bool>` para `CanExecute`.

## Usabilidad y accesibilidad

- **Heurísticas de Nielsen**: visibilidad del estado, coherencia, prevención de errores...
- **Atajos de teclado** y orden de tabulación lógico (`TabIndex`).
- **Contraste** suficiente (WCAG AA: 4.5:1 para texto normal).

Q: ¿Qué interfaz implementa un ViewModel para notificar cambios a la vista?
A: `INotifyPropertyChanged`, lanzando el evento `PropertyChanged`.
"##;

const DI_VM_CS: &str = r##"using System;
using System.ComponentModel;
using System.Windows.Input;

namespace Dam.Di.ViewModels
{
    /// <summary>
    /// Comando reutilizable que delega en un <see cref="Action"/>.
    /// </summary>
    public class RelayCommand : ICommand
    {
        private readonly Action _execute;
        private readonly Func<bool>? _canExecute;

        public RelayCommand(Action execute, Func<bool>? canExecute = null)
        {
            _execute = execute;
            _canExecute = canExecute;
        }

        /// <summary>
        /// Indica si el comando puede ejecutarse en el estado actual.
        /// </summary>
        /// <param name="parameter">Parámetro opcional del binding</param>
        /// <returns>true si el botón debe estar habilitado</returns>
        public bool CanExecute(object? parameter)
        {
            // Sin condición, el comando siempre está disponible
            return _canExecute?.Invoke() ?? true;
        }

        public void Execute(object? parameter) => _execute();

        public event EventHandler? CanExecuteChanged
        {
            add => CommandManager.RequerySuggested += value;
            remove => CommandManager.RequerySuggested -= value;
        }
    }
}
"##;

// ─────────────────────── Programación Multimedia y Móviles ───────────────────────

const PM_ANDROID: &str = r##"# Ciclo de vida de una Activity y corrutinas

## Ciclo de vida de una Activity

Android llama a una serie de *callbacks* a medida que la Activity se crea, se muestra, pasa a segundo plano o se destruye: `onCreate → onStart → onResume → onPause → onStop → onDestroy`.

```kotlin
class MainActivity : AppCompatActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
    }

    override fun onPause() {
        super.onPause()
        // Guarda el estado ligero o detén animaciones
    }
}
```

> [!IMPORTANT]
> Al **girar la pantalla** la Activity se destruye y se recrea. Guarda el estado en un `ViewModel` (sobrevive a los cambios de configuración) en lugar de en la Activity.

## ViewModel y StateFlow

El `ViewModel` de Jetpack conserva el estado de la UI entre recreaciones. Se combina con `StateFlow` para exponer un estado observable e inmutable desde fuera.

```kotlin
class ContadorViewModel : ViewModel() {
    private val _cuenta = MutableStateFlow(0)
    val cuenta: StateFlow<Int> = _cuenta.asStateFlow()

    fun incrementar() { _cuenta.update { it + 1 } }
}
```

## Corrutinas

Las **corrutinas** permiten escribir código asíncrono de forma secuencial. Una función `suspend` puede pausarse sin bloquear el hilo. `viewModelScope` cancela automáticamente las corrutinas cuando el ViewModel se destruye.

- `Dispatchers.Main`: hilo de UI.
- `Dispatchers.IO`: red y disco.
- `Dispatchers.Default`: cálculo intensivo.

## Multimedia

Para reproducir audio o vídeo se usa **ExoPlayer / Media3**, que gestiona el *buffering* y los formatos. Libera siempre el reproductor en `onStop()` con `player.release()`.

Q: ¿Qué scope cancela las corrutinas al destruirse el ViewModel?
A: `viewModelScope`.
"##;

const PM_KT: &str = r##"package dam.pmdm.notas

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** ViewModel de la pantalla de notas, expone el estado como StateFlow. */
class NotasViewModel(private val repo: NotaRepository) : ViewModel() {

    private val _notas = MutableStateFlow<List<Nota>>(emptyList())
    val notas: StateFlow<List<Nota>> = _notas

    /**
     * Carga las notas desde Room sin bloquear el hilo principal.
     * @param asignatura filtro opcional por asignatura
     */
    fun cargar(asignatura: String?) {
        viewModelScope.launch {
            // La consulta a la base de datos se hace en el dispatcher de IO
            val datos = withContext(Dispatchers.IO) { repo.buscar(asignatura) }
            // Publicamos el resultado en el hilo principal
            _notas.value = datos
        }
    }

    // Calcula la media de las notas cargadas, 0.0 si no hay ninguna
    fun media(): Double = _notas.value.map { it.valor }.average().takeIf { !it.isNaN() } ?: 0.0
}
"##;

// ─────────────────────── Programación de Servicios y Procesos ───────────────────────

const PSP_HILOS: &str = r##"# Hilos, sincronización y ExecutorService

## Proceso vs hilo

Un **proceso** es un programa en ejecución con su propio espacio de memoria. Un **hilo** es una unidad de ejecución dentro de un proceso que **comparte memoria** con los demás hilos del mismo proceso.

## Crear hilos en Java

Se puede heredar de `Thread` o, mejor, implementar `Runnable` (o usar una lambda) y pasárselo a un `Thread`.

```java
Thread t = new Thread(() -> System.out.println("Hola desde " + Thread.currentThread().getName()));
t.start();   // ¡start(), no run()!
t.join();    // espera a que termine
```

> [!CAUTION]
> Llamar a `run()` directamente **no crea un hilo nuevo**: ejecuta el código en el hilo actual.

## Condiciones de carrera y synchronized

Si varios hilos modifican la misma variable sin coordinación se produce una **condición de carrera**. `synchronized` garantiza exclusión mutua sobre el monitor de un objeto.

```java
public class Contador {
    private int valor = 0;
    public synchronized void incrementar() { valor++; }
    public synchronized int get() { return valor; }
}
```

## wait / notify

`wait()` libera el monitor y suspende el hilo hasta que otro llama a `notify()`/`notifyAll()` sobre el mismo objeto. Siempre dentro de un bloque `synchronized` y comprobando la condición en un `while`.

## ExecutorService

Un **pool de hilos** reutiliza un número fijo de hilos para ejecutar muchas tareas. Con `Future` se obtiene el resultado de una tarea `Callable`.

```java
ExecutorService pool = Executors.newFixedThreadPool(4);
Future<Integer> f = pool.submit(() -> calcularPrimos(1_000_000));
System.out.println("Primos: " + f.get());
pool.shutdown();
```

## Procesos con ProcessBuilder

`ProcessBuilder` lanza procesos del sistema operativo y permite redirigir su entrada/salida.

```java
Process p = new ProcessBuilder("git", "--version").redirectErrorStream(true).start();
String salida = new String(p.getInputStream().readAllBytes());
int codigo = p.waitFor();
```

Q: ¿Qué diferencia hay entre `notify()` y `notifyAll()`?
A: `notify()` despierta a un único hilo en espera (arbitrario); `notifyAll()` despierta a todos los que esperan en ese monitor.
"##;

const PSP_JAVA: &str = r##"package dam.psp.concurrencia;

import java.util.LinkedList;
import java.util.Queue;

/**
 * Buffer acotado para el problema productor-consumidor.
 */
public class BufferAcotado<T> {

    private final Queue<T> cola = new LinkedList<>();
    private final int capacidad;

    public BufferAcotado(int capacidad) {
        this.capacidad = capacidad;
    }

    /**
     * Añade un elemento esperando si el buffer está lleno.
     * @param elemento dato producido
     * @throws InterruptedException si el hilo se interrumpe mientras espera
     */
    public synchronized void producir(T elemento) throws InterruptedException {
        // Se usa while y no if para protegerse de despertares espurios
        while (cola.size() == capacidad) {
            wait();
        }
        cola.add(elemento);
        // Avisamos a los consumidores que puedan estar esperando
        notifyAll();
    }

    /**
     * Extrae un elemento esperando si el buffer está vacío.
     * @return el elemento más antiguo
     */
    public synchronized T consumir() throws InterruptedException {
        while (cola.isEmpty()) {
            wait();
        }
        T dato = cola.poll();
        notifyAll();
        return dato;
    }
}
"##;

const MODULES: &[SeedModule] = &[
    SeedModule {
        name: "Acceso a Datos",
        description: "JDBC, DAO, transacciones, ORM y SQL avanzado",
        color: "#6366f1",
        notes: &[
            SeedNote { title: "JDBC y el patrón DAO", topic: "UT1 · JDBC", kind: "markdown", language: "markdown", content: AD_JDBC },
            SeedNote { title: "AlumnoDaoJdbc.java", topic: "UT1 · JDBC", kind: "code", language: "java", content: AD_DAO_JAVA },
            SeedNote { title: "instituto.sql", topic: "UT2 · SQL", kind: "code", language: "sql", content: AD_SQL },
        ],
    },
    SeedModule {
        name: "Desarrollo de Interfaces",
        description: "WPF, XAML, MVVM, usabilidad y accesibilidad",
        color: "#ec4899",
        notes: &[
            SeedNote { title: "MVVM y data binding en WPF", topic: "UT2 · MVVM", kind: "markdown", language: "markdown", content: DI_MVVM },
            SeedNote { title: "RelayCommand.cs", topic: "UT2 · MVVM", kind: "code", language: "csharp", content: DI_VM_CS },
        ],
    },
    SeedModule {
        name: "Programación Multimedia y Móviles",
        description: "Android con Kotlin, ciclo de vida, Jetpack y multimedia",
        color: "#22c55e",
        notes: &[
            SeedNote { title: "Ciclo de vida de una Activity y corrutinas", topic: "UT3 · Android", kind: "markdown", language: "markdown", content: PM_ANDROID },
            SeedNote { title: "NotasViewModel.kt", topic: "UT3 · Android", kind: "code", language: "kotlin", content: PM_KT },
        ],
    },
    SeedModule {
        name: "Programación de Servicios y Procesos",
        description: "Procesos, hilos, sincronización, sockets y servicios",
        color: "#f59e0b",
        notes: &[
            SeedNote { title: "Hilos, sincronización y ExecutorService", topic: "UT2 · Hilos", kind: "markdown", language: "markdown", content: PSP_HILOS },
            SeedNote { title: "BufferAcotado.java", topic: "UT2 · Hilos", kind: "code", language: "java", content: PSP_JAVA },
        ],
    },
];

/// (módulo, anverso, reverso, lenguaje, tipo)
const CARDS: &[(usize, &str, &str, &str, &str)] = &[
    // Acceso a Datos
    (0, "**PreparedStatement**\n\n¿Por qué es preferible a `Statement`?",
        "Precompila la sentencia y envía los parámetros (`?`) por separado:\n\n- Evita la **inyección SQL**.\n- Es más eficiente si se ejecuta varias veces.\n\n```java\nPreparedStatement ps = conn.prepareStatement(\"SELECT * FROM alumno WHERE id = ?\");\nps.setInt(1, id);\n```",
        "markdown", "concept"),
    (0, "**Java** · método de `AlumnoDaoJdbc`\n\n> Inserta un alumno y devuelve la clave autogenerada.\n\nEscribe su firma e implementación.",
        "```java\npublic int insertar(Alumno alumno) throws SQLException {\n    String sql = \"INSERT INTO alumno (nombre, curso, nota) VALUES (?, ?, ?)\";\n    try (PreparedStatement ps = conn.prepareStatement(sql, Statement.RETURN_GENERATED_KEYS)) {\n        ps.setString(1, alumno.getNombre());\n        ps.setString(2, alumno.getCurso());\n        ps.setDouble(3, alumno.getNota());\n        ps.executeUpdate();\n        try (ResultSet keys = ps.getGeneratedKeys()) {\n            return keys.next() ? keys.getInt(1) : -1;\n        }\n    }\n}\n```\n\n**Devuelve:** id generado por la base de datos",
        "java", "doc_to_code"),
    (0, "¿Qué hace esta sentencia SQL (SQL)?\n\n```sql\nSELECT curso, ROUND(AVG(nota), 2) AS media, COUNT(*) AS total\nFROM alumno\nGROUP BY curso\nHAVING COUNT(*) > 5\nORDER BY media DESC;\n```",
        "Calcula la nota media por curso, solo para cursos con más de 5 alumnos.\n\n**Pasos clave:**\n- `GROUP BY` agrupa por curso\n- `HAVING` filtra **grupos**, no filas (a diferencia de `WHERE`)",
        "sql", "code_to_purpose"),
    // Desarrollo de Interfaces
    (1, "**INotifyPropertyChanged**\n\n¿Para qué sirve en MVVM?",
        "Permite que el ViewModel **notifique a la vista** que una propiedad cambió, para que el binding se refresque.\n\n```csharp\nprotected void OnPropertyChanged([CallerMemberName] string? prop = null)\n    => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(prop));\n```",
        "markdown", "concept"),
    (1, "**C#** · método de `RelayCommand`\n\n> Indica si el comando puede ejecutarse en el estado actual.\n\nEscribe su firma e implementación.",
        "```csharp\npublic bool CanExecute(object? parameter)\n{\n    return _canExecute?.Invoke() ?? true;\n}\n```\n\n**Parámetros:**\n- `parameter`: Parámetro opcional del binding\n\n**Devuelve:** true si el botón debe estar habilitado",
        "csharp", "doc_to_code"),
    (1, "Define: **Binding TwoWay**",
        "Enlace bidireccional: los cambios en el ViewModel se reflejan en la vista **y** lo que escribe el usuario se copia al ViewModel. Típico en formularios (`TextBox`).",
        "markdown", "definition"),
    // Programación Multimedia y Móviles
    (2, "¿Qué pasa con una Activity al **girar la pantalla** y cómo se conserva el estado?",
        "La Activity se **destruye y se recrea** (cambio de configuración). El estado de UI se guarda en un `ViewModel` de Jetpack, que sobrevive a la recreación; para estado mínimo tras la muerte del proceso, `SavedStateHandle`.",
        "markdown", "qa"),
    (2, "¿Qué hace esta función Kotlin (Kotlin)?\n\n```kotlin\nfun cargar(asignatura: String?) {\n    viewModelScope.launch {\n        val datos = withContext(Dispatchers.IO) { repo.buscar(asignatura) }\n        _notas.value = datos\n    }\n}\n```",
        "Carga las notas desde Room sin bloquear el hilo principal.\n\n**Pasos clave:**\n- La consulta se hace en `Dispatchers.IO`\n- El resultado se publica en el hilo principal actualizando el `StateFlow`\n- `viewModelScope` cancela la corrutina si se destruye el ViewModel",
        "kotlin", "code_to_purpose"),
    (2, "**Kotlin** · StateFlow\n\n> Expón un contador observable e inmutable desde un ViewModel.\n\nEscribe la implementación.",
        "```kotlin\nclass ContadorViewModel : ViewModel() {\n    private val _cuenta = MutableStateFlow(0)\n    val cuenta: StateFlow<Int> = _cuenta.asStateFlow()\n\n    fun incrementar() { _cuenta.update { it + 1 } }\n}\n```",
        "kotlin", "doc_to_code"),
    // Programación de Servicios y Procesos
    (3, "**Proceso vs hilo**\n\n¿Cuál es la diferencia clave?",
        "Un **proceso** tiene su propio espacio de memoria; los **hilos** de un mismo proceso **comparten memoria** (heap), por eso necesitan sincronización.",
        "markdown", "concept"),
    (3, "**Java** · método de `BufferAcotado`\n\n> Añade un elemento esperando si el buffer está lleno.\n\nEscribe su firma e implementación.",
        "```java\npublic synchronized void producir(T elemento) throws InterruptedException {\n    while (cola.size() == capacidad) {\n        wait();\n    }\n    cola.add(elemento);\n    notifyAll();\n}\n```\n\n**Pasos clave:**\n- `while` y no `if` para protegerse de despertares espurios\n- `notifyAll()` avisa a los consumidores",
        "java", "doc_to_code"),
    (3, "Detecta el error:\n\n```java\nThread t = new Thread(() -> descargar(url));\nt.run();\nSystem.out.println(\"Descarga lanzada en segundo plano\");\n```",
        "`run()` ejecuta el `Runnable` **en el hilo actual**; no se crea ningún hilo nuevo. Debe llamarse a `t.start()`.\n\n```java\nt.start();\n```",
        "java", "spot_the_bug"),
];

fn q(module: usize, kind: &str, prompt: &str, code: Option<(&str, &str)>, options: &[&str], correct: i64, explanation: &str) -> (usize, QuestionInput) {
    (
        module,
        QuestionInput {
            module_id: 0,
            kind: kind.into(),
            prompt: prompt.into(),
            code: code.map(|(_, c)| c.to_string()),
            language: code.map(|(l, _)| l.to_string()),
            options: options.iter().map(|s| s.to_string()).collect(),
            correct_index: correct,
            explanation: explanation.into(),
        },
    )
}

fn questions() -> Vec<(usize, QuestionInput)> {
    vec![
        // Acceso a Datos (4)
        q(0, "mcq", "¿Qué interfaz JDBC protege frente a la inyección SQL usando parámetros `?`?", None,
          &["Statement", "PreparedStatement", "ResultSet", "DriverManager"], 1,
          "`PreparedStatement` envía la sentencia precompilada y los parámetros por separado, por lo que los datos nunca se interpretan como SQL."),
        q(0, "mcq", "¿Qué cláusula filtra **grupos** después de un `GROUP BY`?", None,
          &["WHERE", "ORDER BY", "HAVING", "LIMIT"], 2,
          "`WHERE` filtra filas antes de agrupar; `HAVING` filtra los grupos ya formados y puede usar funciones de agregado."),
        q(0, "code", "Detecta el error: el saldo queda inconsistente si falla la segunda operación.",
          Some(("java", "conn.setAutoCommit(false);\nrestarSaldo(conn, origen, 100);\nsumarSaldo(conn, destino, 100);\nconn.commit();")),
          &["Falta conn.rollback() en un catch si algo falla", "setAutoCommit debe ser true", "commit() debe ir antes de las operaciones", "No hay ningún error"], 0,
          "Sin un `try/catch` que haga `rollback()`, una excepción deja la transacción abierta y los cambios parciales pueden confirmarse después."),
        q(0, "code", "¿Qué devuelve este código si la tabla tiene 3 alumnos de 2DAM?",
          Some(("java", "PreparedStatement ps = conn.prepareStatement(\"UPDATE alumno SET nota = nota + 1 WHERE curso = ?\");\nps.setString(1, \"2DAM\");\nint n = ps.executeUpdate();\nSystem.out.println(n);")),
          &["true", "1", "3", "Un ResultSet"], 2,
          "`executeUpdate()` devuelve el número de filas afectadas: las 3 filas de 2DAM."),
        // Desarrollo de Interfaces (4)
        q(1, "mcq", "En MVVM, ¿dónde debe residir la lógica de presentación?", None,
          &["En el code-behind de la vista", "En el ViewModel", "En el Model", "En el App.xaml"], 1,
          "El ViewModel expone propiedades y comandos; la vista solo enlaza. Así la lógica es testeable sin UI."),
        q(1, "mcq", "¿Qué modo de binding copia los cambios en ambas direcciones?", None,
          &["OneWay", "OneTime", "TwoWay", "OneWayToSource"], 2,
          "`TwoWay` sincroniza origen ↔ destino; es el habitual en campos de formulario."),
        q(1, "code", "Detecta el error: la vista no se actualiza al cambiar `Nombre`.",
          Some(("csharp", "public string Nombre\n{\n    get => _nombre;\n    set { _nombre = value; }\n}")),
          &["Falta llamar a OnPropertyChanged() en el setter", "El getter debe ser privado", "Falta [Serializable]", "Debe ser un campo público"], 0,
          "Sin lanzar `PropertyChanged`, el motor de binding no sabe que el valor cambió."),
        q(1, "mcq", "¿Qué relación de contraste mínima exige WCAG AA para texto normal?", None,
          &["2:1", "3:1", "4.5:1", "7:1"], 2,
          "WCAG 2.x nivel AA: 4.5:1 para texto normal y 3:1 para texto grande. 7:1 corresponde a AAA."),
        // Programación Multimedia y Móviles (3)
        q(2, "mcq", "¿Qué callback se ejecuta siempre al crear una Activity?", None,
          &["onStart()", "onResume()", "onCreate()", "onRestart()"], 2,
          "`onCreate()` es donde se infla el layout (`setContentView`) e inicializa la Activity."),
        q(2, "code", "Detecta el error: la app se congela al cargar datos.",
          Some(("kotlin", "fun cargar() {\n    val datos = repo.buscarEnRed() // llamada de red bloqueante\n    _estado.value = datos\n}")),
          &["La llamada de red bloquea el hilo principal: usar viewModelScope.launch + Dispatchers.IO", "Falta @Composable", "StateFlow no admite listas", "Debe usarse lateinit"], 0,
          "Las operaciones de red/disco en el hilo de UI provocan ANR. Deben ejecutarse en una corrutina con `Dispatchers.IO`."),
        q(2, "mcq", "¿Qué componente de Jetpack sobrevive a los cambios de configuración?", None,
          &["Activity", "Fragment", "ViewModel", "Intent"], 2,
          "El `ViewModel` se conserva al rotar la pantalla; la Activity y sus vistas se recrean."),
        // Programación de Servicios y Procesos (4)
        q(3, "code", "¿Qué imprime este programa?",
          Some(("java", "Thread t = new Thread(() -> System.out.print(\"A\"));\nt.run();\nSystem.out.print(\"B\");")),
          &["AB siempre", "BA siempre", "AB o BA, según el planificador", "Error de compilación"], 0,
          "`run()` no crea un hilo: el lambda se ejecuta de forma síncrona en el hilo principal, así que siempre se imprime `AB`."),
        q(3, "mcq", "¿Por qué `wait()` debe comprobarse dentro de un `while` y no de un `if`?", None,
          &["Por rendimiento", "Por los despertares espurios y porque otro hilo puede cambiar la condición", "Porque if no compila con wait()", "No importa"], 1,
          "Un hilo puede despertar sin que la condición se cumpla (despertar espurio o competencia con otros hilos); el `while` la vuelve a comprobar."),
        q(3, "mcq", "¿Qué método de `ExecutorService` deja de aceptar tareas pero termina las pendientes?", None,
          &["shutdownNow()", "shutdown()", "close()", "interrupt()"], 1,
          "`shutdown()` inicia un cierre ordenado; `shutdownNow()` intenta interrumpir las tareas en curso."),
        q(3, "code", "Detecta el error: el contador final a veces es menor que 2000.",
          Some(("java", "class Contador {\n    private int valor = 0;\n    public void incrementar() { valor++; }\n}\n// dos hilos llaman 1000 veces a incrementar()")),
          &["valor++ no es atómico: falta synchronized o AtomicInteger", "Falta volatile en la clase", "Debe usarse long", "Los hilos deben llamar a run()"], 0,
          "`valor++` es leer-sumar-escribir; dos hilos pueden intercalarse y perder incrementos (condición de carrera)."),
    ]
}

/// Inserta los datos iniciales si no hay módulos. Devuelve `true` si sembró.
pub fn seed_if_empty(conn: &mut Connection) -> AppResult<bool> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM modules", [], |r| r.get(0))?;
    if count > 0 {
        return Ok(false);
    }
    let tx = conn.transaction()?;
    let mut module_ids = Vec::new();
    for m in MODULES {
        tx.execute(
            "INSERT INTO modules (name, description, color) VALUES (?1, ?2, ?3)",
            params![m.name, m.description, m.color],
        )?;
        let module_id = tx.last_insert_rowid();
        module_ids.push(module_id);
        for n in m.notes {
            tx.execute(
                "INSERT INTO notes (module_id, title, topic, kind, language, content, source_path, content_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7)",
                params![module_id, n.title, n.topic, n.kind, n.language, n.content, sha256(&[n.content])],
            )?;
        }
    }
    for (module, front, back, language, card_type) in CARDS {
        let card = CardDraft {
            front: front.to_string(),
            back: back.to_string(),
            language: language.to_string(),
            card_type: card_type.to_string(),
        };
        insert_card(&tx, module_ids[*module], None, &card, "seed")?;
    }
    for (module, mut input) in questions() {
        input.module_id = module_ids[module];
        insert_question(&tx, &input)?;
    }
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn seeds_once_with_expected_counts() {
        let mut conn = db::open_in_memory().unwrap();
        assert!(seed_if_empty(&mut conn).unwrap());
        assert!(!seed_if_empty(&mut conn).unwrap(), "no debe volver a sembrar");
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM modules"), 4);
        assert_eq!(count("SELECT COUNT(*) FROM flashcards"), 12);
        assert_eq!(count("SELECT COUNT(*) FROM questions"), 15);
        assert_eq!(count("SELECT COUNT(DISTINCT module_id) FROM notes WHERE kind = 'markdown'"), 4);
        assert_eq!(count("SELECT COUNT(DISTINCT language) FROM flashcards"), 5);
    }

    #[test]
    fn seed_code_notes_produce_cards() {
        use crate::importer::code_parser::{extract_cards, Lang};
        for (lang, src) in [(Lang::Java, AD_DAO_JAVA), (Lang::Sql, AD_SQL), (Lang::CSharp, DI_VM_CS), (Lang::Kotlin, PM_KT), (Lang::Java, PSP_JAVA)] {
            assert!(extract_cards(lang, src).len() >= 2, "{lang:?} debería generar tarjetas");
        }
        for md in [AD_JDBC, DI_MVVM, PM_ANDROID, PSP_HILOS] {
            assert!(crate::importer::markdown::extract_cards(md).len() >= 4);
        }
    }
}
