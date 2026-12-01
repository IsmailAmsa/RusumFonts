# Architecture and implementation roadmap

## Product principles

- Local-first: SQLite and the user's own font files are authoritative; no
  account, telemetry, ads, or cloud dependency.
- Non-destructive: scanning only reads font files. Deactivation removes only
  app-managed copies and registrations, never source font files.
- Evidence-based classification: language buckets come from cmap glyph
  coverage, not file or family names. Visual categories remain uncertain
  unless supported by reliable metadata or user correction.
- Explicit behavior: online synchronization, startup behavior, and file
  changes require visible settings and useful error reporting.
- Incremental delivery: incomplete capabilities are not presented as working.

## Technology decision

Use **Tauri 2 + React + TypeScript + Rust + SQLite**.

The Windows app shell and UI use Tauri/WebView2; Rust owns filesystem access,
font parsing, persistence, and Windows integration. This keeps
platform-specific code out of the UI and avoids an always-on server or account.
SQLite fits a single-user local library. A Chromium/WebView text stack should
provide Arabic shaping through Windows text services, but that must be verified
with real Arabic/Persian/Urdu fonts before claiming preview fidelity. If its
results are insufficient, evaluate a native DirectWrite/HarfBuzz preview path.

The public-site review below is limited to the marketing overview, not an
inspection of every desktop workflow. The supplied brief remains the
requirements baseline; no proprietary assets, code, or branding are to be used.

## Reference review and feature breakdown

The public [FontBase homepage](https://fontba.se/) was reviewed on
2026-11-05. Its public feature overview describes collections and watched
folders, instant search, one-click activation, Google Fonts, a styled preview
playground, glyph/specimen views, OpenType controls, and auto-activation. The
page also shows library sections for All, Recent, Favorites, Active, Inactive,
and folders, plus settings for tray behavior and startup. This is a marketing
overview, not a hands-on inspection of every desktop workflow; details not
visible publicly should be validated during UX research rather than treated as
confirmed behavior. FontMaster Pro uses these workflows as a functional
reference while retaining an independent identity and architecture.

| Capability | Owning component | Planned behavior |
|---|---|---|
| Discovery and indexing | Font inventory | Scan only explicitly selected roots recursively; parse family/style/weight/version and collection faces; keep source files in place. |
| Language separation | Classifier | Use cmap coverage thresholds for Arabic and Latin; distinguish both; expose uncertain coverage honestly and allow correction later. |
| Organization | Library repository and UI | Fast search/filtering, smart views, custom collections, favorites, tags, and notes. |
| Preview | Preview engine and UI | Render editable sample text and size for selected TTF/OTF files without activation; Arabic shaping QA, TTC/OTC preview, variable axes, and comparison remain. |
| Activation | Windows integration | Per-user registration of selected fonts from added roots, with app-managed copies, registry-state tracking, batch operations, and protected source files. System-wide activation and recovery UI remain. |
| Google Fonts | Catalog/download service | Official metadata and assets only; explicit download action, checksums, cancellation/retry, and license-file retention. |
| Windows lifecycle | Windows integration | User-controlled startup/tray settings and notifications; no hidden service or startup process. |
| Data protection | Backup/recovery | Transactional database updates, backups, restore, export/import, integrity checks, and diagnostics. |

## Component boundaries

```text
React UI
  └── typed Tauri commands
       ├── Font inventory: discovery, metadata, cmap coverage
       ├── Classification: language now; explainable style heuristics later
       ├── Library repository: SQLite schema and migrations
       ├── Windows integration: activation, notifications, startup, tray
       ├── Google Fonts: official catalog metadata, explicit downloads/licenses
       └── Backup/recovery: consistent database and collection export/restore
```

Commands should return typed results or surfaced errors. Heavy scans and
downloads should later report progress and support cancellation; UI work should
not block on them.

## Initial SQLite model

The initial schema bootstrap creates:

| Table | Purpose |
|---|---|
| `font_roots` | Explicitly selected library folders. Only font faces linked to a root are returned to the UI. |
| `fonts` | One record per face found under an added root: path, face index, names, format, weight, version, variable flag, language flags, scan timestamps. File paths are unique with face index. |
| `collections` | User-created collections; smart collections are defined by application queries, not duplicated membership rows. |
| `collection_fonts` | Many-to-many membership for custom collections. |
| `font_activations` | User-level registry value and app-managed destination for each active face; source paths are never deactivated or deleted. |

Planned additive tables:

| Table | Purpose |
|---|---|
| `font_tags`, `font_notes`, `favorites` | User annotations and favorites. |
| `font_activations` | Managed activation state and exact installed destination/registration; never infer state only from the library row. |
| `google_families`, `google_files` | Official catalog metadata, file variants, checksums, and license references. |
| `scan_roots`, `scan_runs` | User-selected roots and resumable scan status. |
| `schema_migrations` | Ordered, transactional schema changes. |

The schema bootstrap idempotently adds `root_id` to databases created by the
earlier inventory build. Data writes use parameterized SQL; versioned migration
tracking remains planned. Font content is not copied into the database.

## Classification contract

The initial language classifier tests representative Unicode code points
against the font's cmap. Arabic coverage includes Arabic, Supplement,
Extended-A/B, and presentation forms; Latin coverage includes Basic Latin,
Latin-1, and Latin Extended ranges. Coverage requires multiple script glyphs
and representative letters so a font with only a stray glyph is not called
Arabic or Latin. A font with both kinds of coverage is `Arabic + Latin`.
Fonts without sufficient Arabic or Latin evidence are grouped as
`Other / unclassified`; this first slice does not yet distinguish other scripts
from insufficient metadata. Coverage indicates that glyphs exist, not that a
script is complete or that shaping is correct. The UI should not overstate
that signal.

Serif/sans/display/Arabic calligraphic categories require separate, confidence-
aware heuristics and must allow corrections. Names alone are not sufficient
evidence.

## Windows activation constraints

Activation is not just copying a file. Windows registration scope, font cache
behavior, duplicate family names, protected system fonts, running applications,
and per-user versus system-wide permissions all matter. The current slice registers selected TTF/OTF files for the current user only:
it copies into the user's Windows Fonts directory, adds the font resource,
creates a per-user registry entry, broadcasts `WM_FONTCHANGE`, and records
ownership in SQLite. Deactivation verifies that the registry entry still
points to the app-managed file before releasing/removing it. TTC/OTC activation
is disabled because activating a collection face could expose all faces.
System-wide activation, cache repair, restart/recovery UI, and thorough testing
with applications that keep fonts open remain.

## Roadmap and status

1. **Foundation — implemented slice:** app shell, SQLite, explicitly added
   folders, metadata scanning, language filters, and search.
2. **Folder and preview workflow — implemented slice:** root management,
   select all/individual faces, editable TTF/OTF preview text and size, and
   multi-select activation controls. TTC/OTC preview remains.
3. **Activation — implemented slice, further QA required:** per-user
   registration and app-managed copies; verify behavior across Windows 10/11
   and apps that hold font files open before release.
4. **Inventory reliability:** collections, favorites, tags/notes, hashing,
   duplicate groups, corrupt-file handling, database migration tests, and
   backup/restore.
5. **Preview completion:** Arabic/Persian/Urdu shaping QA, TTC/OTC preview,
   variable axes, and font comparison.
6. **Google Fonts:** official catalog and metadata sync, explicit downloads,
   integrity checks, cancellation/retry, and license preservation.
7. **Windows UX:** startup opt-in, tray lifecycle, notifications, and
   accessibility/theme polish.
8. **Release readiness:** performance tests with 10,000+ files, automated
   coverage, Windows 10/11 QA, installer/portable builds, privacy review, and
   user documentation.

Each phase needs tests and a clear statement of unsupported behavior before
being marked complete. The current workspace has no Node or Rust toolchain, so
the initial source must be built and tested after those prerequisites are
installed.
