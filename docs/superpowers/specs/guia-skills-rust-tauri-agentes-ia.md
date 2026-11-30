# Guía de ingeniería: Rust + Tauri 2 para aplicaciones de escritorio

> **Objetivo:** establecer un stack mantenible y un conjunto de skills para agentes de IA que desarrollen una aplicación de escritorio Windows x64 con Rust, Tauri 2, React y SQLite.
>
> **Perfil de aplicación:** sistema de gestión empresarial con clientes, contratos, operaciones de empeño, pagos/abonos, inventario, ventas, caja, informes y auditoría.
>
> **Última revisión de enlaces y comandos:** noviembre de 2026. Verifica las versiones y los requisitos de cada repositorio antes de actualizar el proyecto.

---

## 1. Decisiones de arquitectura

### Stack recomendado

| Capa | Tecnología | Responsabilidad |
|---|---|---|
| Desktop runtime | Tauri 2 | Ventanas, ciclo de vida, IPC, integración con el SO |
| Backend | Rust stable | Casos de uso, reglas de negocio y operaciones nativas |
| Frontend | React + TypeScript | Interfaz de usuario |
| Bundler | Vite | Desarrollo y compilación del frontend |
| UI | Tailwind CSS + shadcn/ui | Diseño y componentes |
| Estado frontend | Zustand | Estado de interfaz compartido |
| Formularios | React Hook Form + Zod | Formularios y validación de entrada |
| Tablas | TanStack Table | Listados y tablas de operaciones |
| Fechas | `chrono` | Fechas, vencimientos y periodos |
| Dinero | `rust_decimal` | Cálculos monetarios exactos |
| Persistencia | SQLite | Base de datos local |
| Acceso a datos | SQLx | Consultas, transacciones y migraciones |
| Errores | `thiserror` | Errores tipados en dominio e infraestructura |
| Logging | `tracing` | Diagnóstico y trazabilidad |
| Identificadores | `uuid` | Identificadores cuando sean necesarios |
| Testing frontend | Vitest + Testing Library | Pruebas de UI y lógica TypeScript |
| Testing Rust | `cargo test` | Pruebas unitarias e integración |
| E2E | WebdriverIO (integración Tauri) | Pruebas de la aplicación empaquetada |
| Calidad | Clippy + rustfmt + TypeScript strict | Análisis estático y formato |
| CI/CD | GitHub Actions | Validación y compilación reproducible |

### Reglas de arquitectura

1. **El frontend no contiene reglas financieras.** React presenta datos y captura acciones; Rust valida y ejecuta las operaciones.
2. **No exponer SQL al frontend.** Evitar que la UI construya o ejecute consultas. Todas las operaciones pasan por comandos Tauri y casos de uso Rust.
3. **Separar dominio e infraestructura.** Los cálculos de intereses, saldos, abonos, vencimientos, cancelaciones y reversos pertenecen al dominio.
4. **Usar transacciones para operaciones compuestas.** Por ejemplo, registrar un abono y actualizar el saldo debe ser una operación atómica.
5. **Dinero con precisión decimal.** No usar `f32` ni `f64` para importes monetarios. Definir explícitamente reglas de redondeo, escala y moneda.
6. **Fechas y zona horaria explícitas.** No asumir que una fecha de negocio equivale a un timestamp UTC. Documentar la zona horaria operativa.
7. **Migraciones versionadas.** No modificar manualmente el esquema de una base de datos ya instalada sin una migración reproducible.
8. **Auditoría de cambios sensibles.** Registrar quién, cuándo, qué operación y qué entidad fueron modificadas; evitar guardar secretos o datos sensibles innecesarios en logs.
9. **Mínimo privilegio en Tauri.** Habilitar solo los comandos, plugins y permisos que cada ventana realmente necesite.
10. **Diseñar backups y restauración.** Un backup no se considera válido hasta probar que puede restaurarse.

### Estructura sugerida

```text
project/
├── AGENTS.md
├── README.md
├── docs/
│   ├── architecture.md
│   ├── domain-rules.md
│   ├── database.md
│   ├── security.md
│   └── release.md
├── src/                         # React + TypeScript
│   ├── app/
│   ├── components/
│   ├── features/
│   │   ├── clients/
│   │   ├── contracts/
│   │   ├── pawn-operations/
│   │   ├── payments/
│   │   ├── inventory/
│   │   ├── sales/
│   │   ├── cash/
│   │   └── reports/
│   ├── hooks/
│   ├── lib/
│   ├── stores/
│   └── types/
├── src-tauri/
│   ├── capabilities/
│   ├── migrations/
│   ├── src/
│   │   ├── commands/
│   │   ├── application/
│   │   ├── domain/
│   │   ├── infrastructure/
│   │   ├── state/
│   │   ├── error.rs
│   │   └── lib.rs
│   ├── Cargo.toml
│   └── tauri.conf.json
└── tests/
    ├── e2e/
    └── fixtures/
```

Esta estructura es una guía inicial, no una obligación de crear carpetas vacías. Mantener cada módulo pequeño y agregar estructura cuando exista una responsabilidad real.

---

## 2. Skills principales de Tauri

### Fuente recomendada: `fxckcode/tauri-skills`

Repositorio: https://github.com/fxckcode/tauri-skills  
Catálogo: https://skills.sh/fxckcode/tauri-skills

Es el paquete principal recomendado para este proyecto. El repositorio declara nueve skills específicas de Tauri 2, con documentación enfocada en tareas concretas y referencias a la documentación oficial.

| Skill | Cuándo debe activarse | Prioridad |
|---|---|---|
| `tauri-setup` | Crear el proyecto, configurar Tauri 2 o migrar desde otra versión | Alta |
| `tauri-architecture` | Definir límites entre React, IPC, Rust, plugins y persistencia | Crítica |
| `tauri-rust` | Crear comandos, manejar estado, errores y pruebas Rust | Crítica |
| `tauri-frontend` | Integrar React/TypeScript con comandos Tauri | Alta |
| `tauri-security` | Revisar capabilities, permisos, CSP y límites de confianza | Crítica |
| `tauri-plugins` | Evaluar, configurar o desarrollar plugins Tauri | Media |
| `tauri-testing` | Probar frontend, backend, IPC y aplicación empaquetada | Alta |
| `tauri-release` | Compilar, firmar, actualizar y distribuir instaladores | Alta |
| `tauri-mobile` | Solo si el producto incorpora Android o iOS | Baja / futura |

### Instalación recomendada

Instalar desde la raíz del proyecto:

```bash
npx skills add fxckcode/tauri-skills
```

Para dirigir la instalación a Codex explícitamente:

```bash
npx skills add fxckcode/tauri-skills --agent codex
```

Para instalar en Claude Code:

```bash
npx skills add fxckcode/tauri-skills --agent claude-code
```

Para instalar en Cursor:

```bash
npx skills add fxckcode/tauri-skills --agent cursor
```

El CLI puede detectar agentes compatibles. Comprueba los nombres de agente admitidos por la versión instalada con:

```bash
npx skills add --help
```

**No instalar simultáneamente varios paquetes completos de Tauri sin revisar duplicados.** Elegir este paquete como fuente principal de conocimiento Tauri.

---

## 3. Skills de Rust

La colección de Tauri cubre el trabajo específico del framework, pero no reemplaza una guía profunda del lenguaje Rust.

### Fuente complementaria: Rust Skills

Repositorio de referencia: https://github.com/leonardomso/rust-skills

Explorar el contenido y seleccionar las skills relevantes para:

- Ownership, borrowing y lifetimes.
- Traits, generics y tipos.
- Manejo de errores y diseño de APIs.
- Concurrencia y asincronía.
- Testing y organización de crates.
- Rendimiento y seguridad de memoria.

Antes de instalar, revisar los nombres reales de las carpetas `skills/` del repositorio. No asumir que el nombre de una skill coincide con el nombre de una tecnología.

El CLI permite buscar skills disponibles:

```bash
npx skills find rust
```

Si se desea evaluar un paquete más integrado de Rust + Tauri + TypeScript, revisar también:

https://github.com/the-long-ride/rtas

Ese proyecto ofrece un paquete y un comando propios (`rtas`). Es una alternativa a ensamblar manualmente varias guías; no es necesario instalarlo además de todos los paquetes anteriores. Revisar su README, alcance, licencia y comandos antes de adoptarlo.

---

## 4. Skills de frontend y diseño

No se recomienda instalar una colección genérica enorme de frontend. Buscar skills especializadas y escoger solo las que aporten una metodología que el equipo vaya a utilizar.

### Búsqueda de skills

```bash
npx skills find react
npx skills find typescript
npx skills find frontend-design
npx skills find accessibility
npx skills find testing
```

### Capacidades que debe cubrir el conjunto

| Área | Qué debe enseñar al agente |
|---|---|
| React architecture | Componentes por funcionalidad, hooks, composición y límites de estado |
| TypeScript | `strict`, tipos explícitos, evitar `any`, contratos entre UI y backend |
| UI design | Jerarquía visual, consistencia, estados vacíos, carga y error |
| Accessibility | Navegación por teclado, foco, contraste y etiquetas |
| Forms | Validación de UX en frontend sin sustituir validación de negocio en Rust |
| Data tables | Filtros, ordenamiento, paginación y estados de selección |
| Frontend testing | Pruebas de comportamiento, no snapshots indiscriminados |

### Fuente general para descubrir e instalar

- Catálogo: https://skills.sh/
- CLI: https://github.com/vercel-labs/skills
- Documentación CLI: https://www.skills.sh/docs/cli

Ejemplo de instalación de una skill concreta, una vez confirmado su nombre y repositorio:

```bash
npx skills add <owner>/<repository> --skill <exact-skill-name>
```

No ejecutar el ejemplo literal: reemplazar ambos marcadores por valores verificados en el catálogo.

---

## 5. Base de datos y persistencia

Para una aplicación de escritorio de un solo equipo o una instalación local, SQLite es una opción razonable. Si varios equipos deben operar simultáneamente sobre la misma información, hay que evaluar una arquitectura cliente-servidor; compartir un archivo SQLite por una carpeta de red no debe asumirse como solución multiusuario segura.

### Herramientas y documentación

| Tecnología | Recurso |
|---|---|
| SQLite | https://www.sqlite.org/docs.html |
| SQLx | https://github.com/launchbadge/sqlx |
| Documentación SQLx | https://docs.rs/sqlx/latest/sqlx/ |
| Tauri SQL plugin | https://v2.tauri.app/plugin/sql/ |

**Decisión de arquitectura:** usar SQLx desde Rust si encaja con la versión de Rust y el flujo de compilación del proyecto. El plugin SQL de Tauri existe, pero para este dominio se recomienda no exponer consultas SQL al frontend: centralizar acceso a datos, reglas, transacciones y auditoría en Rust.

### Reglas de persistencia

- Activar y comprobar `PRAGMA foreign_keys = ON` en cada conexión.
- Evaluar WAL según el patrón de concurrencia y el soporte del entorno.
- Definir `busy_timeout` y política de reintentos de forma consciente.
- Usar transacciones para operaciones de negocio compuestas.
- Versionar migraciones y probar migración desde bases reales de versiones anteriores.
- Diseñar backups consistentes y probar restauración.
- No guardar contraseñas en texto plano.
- No registrar datos personales o secretos en logs.
- Definir índices a partir de consultas reales y medir antes de optimizar.

---

## 6. Seguridad, dinero y auditoría

Estas reglas deben prevalecer sobre cualquier sugerencia de una skill genérica.

### Seguridad Tauri

- Revisar `src-tauri/capabilities/` y conceder permisos mínimos.
- No habilitar APIs de filesystem, shell, HTTP o SQL de forma global sin justificación.
- Validar todos los argumentos recibidos desde IPC en Rust.
- Tratar los datos del frontend como entrada no confiable.
- Mantener CSP restrictiva y revisar dependencias de plugins.
- No incrustar claves privadas, tokens o secretos en el frontend ni en el binario.
- Firmar los instaladores y artefactos de actualización cuando se habilite distribución/actualización automática.

Documentación oficial:

- Tauri v2: https://v2.tauri.app/
- Security: https://v2.tauri.app/security/
- Capabilities: https://v2.tauri.app/security/capabilities/
- Plugins: https://v2.tauri.app/plugin/

### Reglas monetarias y de dominio

- Definir moneda, escala decimal y redondeo en un documento de dominio.
- Usar `rust_decimal` o una representación decimal equivalente; nunca `f64` para importes.
- Documentar si el interés se calcula por día, mes, periodo vencido u otra regla contractual.
- Definir cómo se tratan pagos parciales, mora, anticipos, redondeos y cancelaciones.
- Evitar recalcular silenciosamente operaciones históricas cuando cambien las reglas.
- Registrar reversos como eventos auditables; no borrar movimientos financieros confirmados sin una política explícita.
- Cubrir cálculos con pruebas de límites, fechas y casos históricos aprobados.

Documentación:

- `rust_decimal`: https://docs.rs/rust_decimal/latest/rust_decimal/
- `chrono`: https://docs.rs/chrono/latest/chrono/
- `thiserror`: https://docs.rs/thiserror/latest/thiserror/
- `tracing`: https://docs.rs/tracing/latest/tracing/

---

## 7. Cómo instalar y administrar skills para agentes IA

### CLI común

El ecosistema `skills` permite instalar skills desde repositorios compatibles para distintos agentes.

Requisito indicado por la versión actual del CLI: Node.js 22.20 o posterior. Confirmar el requisito vigente en el README/npm antes de instalar.

```bash
# Instalar una colección desde GitHub
npx skills add <owner>/<repository>

# Instalar una skill concreta
npx skills add <owner>/<repository> --skill <skill-name>

# Seleccionar el agente
npx skills add <owner>/<repository> --agent codex

# Instalar globalmente (disponibilidad entre proyectos)
npx skills add <owner>/<repository> --global

# Ver skills instaladas
npx skills list

# Buscar skills
npx skills find <query>

# Revisar actualizaciones
npx skills check

# Actualizar
npx skills update
```

La instalación local al proyecto es la opción recomendada para mantener las instrucciones versionadas y reproducibles junto al código. La instalación global es útil si se desea reutilizar una skill en varios proyectos.

### Agentes y documentación

| Agente | Recurso |
|---|---|
| Codex | https://developers.openai.com/codex/ |
| Claude Code | https://docs.anthropic.com/en/docs/claude-code/overview |
| Cursor | https://docs.cursor.com/ |
| OpenCode | https://opencode.ai/docs/ |
| GitHub Copilot | https://docs.github.com/en/copilot |
| Skills CLI | https://github.com/vercel-labs/skills |
| Agent Skills specification | https://agentskills.io/ |

Los directorios y mecanismos de descubrimiento varían por agente y versión. Preferir el CLI con `--agent` en lugar de copiar manualmente skills a una ruta supuesta. Si se realiza una instalación manual, consultar la documentación del agente y conservar cada skill como su propia carpeta con su `SKILL.md`.

---

## 8. Instrucciones del proyecto para el agente: `AGENTS.md`

Crear este archivo en la raíz del repositorio. Es el contrato de trabajo del agente; las skills aportan procedimientos especializados y `AGENTS.md` establece las reglas permanentes del proyecto.

```markdown
# AGENTS.md — Rust + Tauri 2 Desktop Application

## Project mission
Build a maintainable Windows x64 desktop application using Rust, Tauri 2,
React, TypeScript and SQLite. The application manages customers, contracts,
pawn operations, payments, inventory, sales, cash operations and reports.

## Before changing code
1. Inspect the existing repository, package versions and current architecture.
2. Read the relevant project documentation and the applicable skill files.
3. Identify the business rule and affected modules before editing.
4. Do not assume legacy behavior: inspect source code, database schema,
   sample records and approved business rules.
5. If a financial rule is ambiguous, document the ambiguity and ask before
   implementing a guessed calculation.

## Architecture
- React is the presentation layer; Rust owns business rules.
- Tauri commands are IPC adapters, not places for complex business logic.
- Keep domain logic independent from Tauri and SQLite where practical.
- Use application services/use cases to coordinate domain operations.
- Keep database access behind repository/infrastructure boundaries.
- Do not expose arbitrary SQL execution to the frontend.
- Keep modules cohesive and avoid oversized files or global mutable state.

## Rust
- Use stable Rust and follow the toolchain pinned by the repository.
- Run rustfmt and Clippy; resolve warnings introduced by the change.
- Prefer explicit types, small functions and typed errors.
- Avoid unwrap/expect in production paths unless the invariant is documented.
- Use Decimal types for money; never f32/f64 for monetary calculations.
- Use transactions for multi-step business operations.
- Do not block the async runtime with long synchronous work.

## Tauri
- Use Tauri 2 APIs and verify version-sensitive APIs against official docs.
- Validate every command input on the Rust side.
- Keep capabilities and permissions least-privilege.
- Do not add a plugin without explaining its need, permissions and risk.
- Never expose filesystem, shell, SQL or network access unnecessarily.
- Keep secrets out of source code, frontend bundles and logs.

## Frontend
- Use TypeScript strict mode; avoid `any`.
- Organize UI by business feature.
- Keep components focused and reusable.
- Use shared schemas/types for IPC contracts where practical.
- Validate forms for user experience, but repeat authoritative validation in Rust.
- Handle loading, empty, success and error states.
- Support keyboard navigation and accessible labels.

## Database and data integrity
- All schema changes must use versioned migrations.
- Preserve referential integrity and enable SQLite foreign keys.
- Use parameterized queries.
- Never silently delete confirmed financial history.
- Record sensitive state transitions in an audit trail.
- Backups must be restorable; test restore procedures.
- Test upgrades using a copy of a prior-version database.

## Financial domain
- Document currency, decimal scale, rounding and interest rules.
- Test partial payments, overdue cases, early settlement, reversals and boundaries.
- Never rewrite historical results when a rule changes without an explicit migration
  and an approved business decision.
- Keep calculations in the domain layer, not in React components or SQL triggers
  unless explicitly justified and documented.

## Testing and verification
For every change, run the relevant checks:
- Frontend: typecheck, lint and targeted Vitest tests.
- Rust: cargo fmt --check, cargo clippy and cargo test.
- Database: migration tests and transaction/integrity tests.
- Critical workflows: end-to-end tests against a disposable test database.
- Release: build and smoke-test the packaged Windows x64 application.

Do not claim a check passed unless it was actually run. Report skipped checks.

## Change discipline
- Make the smallest coherent change.
- Do not introduce dependencies without explaining why.
- Do not modify unrelated files.
- Update docs and tests when behavior changes.
- Never fabricate sample business rules or production data.
- Summarize files changed, design decisions, tests run and remaining risks.
```

---

## 9. Flujo de trabajo recomendado para el agente

| Tipo de tarea | Skills a cargar |
|---|---|
| Crear proyecto / configurar entorno | `tauri-setup` + `tauri-architecture` |
| Diseñar módulos y límites | `tauri-architecture` |
| Implementar caso de uso Rust | `tauri-rust` + skill Rust pertinente |
| Crear pantalla React | `tauri-frontend` + skill React/UI pertinente |
| Crear comando IPC | `tauri-rust` + `tauri-frontend` |
| Agregar plugin o permiso | `tauri-plugins` + `tauri-security` |
| Cambiar esquema de datos | `tauri-rust` + guía SQLx/SQLite |
| Implementar cálculos financieros | skill Rust + documentación de dominio + pruebas |
| Revisar seguridad | `tauri-security` |
| Crear pruebas | `tauri-testing` |
| Preparar instalador | `tauri-release` |

No cargar todas las skills en cada tarea. Activar solo las necesarias para reducir instrucciones redundantes y mantener el contexto enfocado.

---

## 10. Orden de adopción

1. Revisar el código fuente y la base de datos existentes para extraer reglas reales.
2. Crear `AGENTS.md` y `docs/domain-rules.md`.
3. Instalar `fxckcode/tauri-skills`.
4. Configurar el esqueleto Tauri 2 + React + TypeScript.
5. Implementar persistencia, migraciones y estrategia de backup.
6. Construir un módulo vertical de extremo a extremo (por ejemplo, clientes).
7. Implementar operaciones financieras con reglas aprobadas y pruebas.
8. Incorporar auditoría, restauración y pruebas de actualización de base de datos.
9. Preparar instalador Windows x64 y validar en una máquina limpia.

**Criterio de éxito:** el agente no solo debe generar código que compile; debe preservar reglas de negocio, integridad de datos, seguridad, trazabilidad y capacidad de mantenimiento.

---

## 11. Enlaces oficiales y fuentes

- Tauri 2: https://v2.tauri.app/
- Tauri prerequisites: https://v2.tauri.app/start/prerequisites/
- Tauri security: https://v2.tauri.app/security/
- Tauri capabilities: https://v2.tauri.app/security/capabilities/
- Tauri plugins: https://v2.tauri.app/plugin/
- Rust: https://www.rust-lang.org/learn
- The Rust Book: https://doc.rust-lang.org/book/
- Rust API Guidelines: https://rust-lang.github.io/api-guidelines/
- React: https://react.dev/learn
- TypeScript: https://www.typescriptlang.org/docs/
- Vite: https://vite.dev/guide/
- Tailwind CSS: https://tailwindcss.com/docs
- shadcn/ui: https://ui.shadcn.com/docs
- SQLite: https://www.sqlite.org/docs.html
- SQLx: https://github.com/launchbadge/sqlx
- Vitest: https://vitest.dev/guide/
- TanStack Table: https://tanstack.com/table/latest/docs/introduction
- WebdriverIO: https://webdriver.io/docs/
- Agent Skills CLI: https://github.com/vercel-labs/skills
- Skills CLI docs: https://www.skills.sh/docs/cli
- Tauri skills pack: https://github.com/fxckcode/tauri-skills
- Alternative Tauri skills pack: https://github.com/full-stack-skills/tauri-skills
- Rust + Tauri agent skills alternative: https://github.com/the-long-ride/rtas

