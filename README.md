# FontMaster Pro

FontMaster Pro is an independent, local-first Windows font manager. It is free
to use, with no account, ads, or telemetry. The app scans only folders that you
choose; it does not automatically list Windows-installed fonts.

## Current status

- React and TypeScript desktop shell using Tauri 2.
- Native folder picker and recursive scan of explicitly added font folders.
- TTF, OTF, TTC, and OTC parsing (WOFF/WOFF2 are not supported yet).
- OpenType metadata and Arabic/Latin glyph-coverage inspection.
- SQLite storage for folders, indexed font faces, collections, and activation records.
- List and grid specimen views, active/inactive and language filters, search,
  multiselect, favorites, and adjustable custom preview text.
- Settings for managed font folders, default preview size, scroll speed, family
  grouping, editable text samples, and light/dark/black/system appearance.
- Searchable Google Fonts catalog with family-level activation and deactivation
  and open-source TTF files and licenses cached in the app-managed Google Fonts folder.
- Copyright notice and installer metadata for AMSA ISMAIL.
- Local collections and tags can be assigned to selected fonts and imported or
  exported as JSON. Adobe folders can be recorded for future integration.
- Windows system-tray behavior, optional startup registration, hidden startup,
  and optional font deactivation when the app exits.
- Adobe desktop-app discovery from Windows uninstall registrations and the
  standard Adobe folders under Program Files.
- Per-user Windows activation/deactivation for fonts selected from added folders,
  with live batch progress and clear active-state indicators.
- Bulk activation/deactivation broadcasts the Windows font-change notification
  once after processing the batch, rather than once per progress chunk.
- Large font lists render only visible rows, and activation/deactivation reuse a
  database connection for each batch.
- Active/inactive counts follow the current folder, language, and search filters.
- The default desktop window is 70% of its previous width and height.

Activation copies selected font files to the current user's Windows Fonts
directory, registers and broadcasts them for that user. By default, activation skips faces
whose family and style are already registered in either the current user's or
the system Windows Fonts registry; this behavior can be changed in App behavior
settings. It never modifies or removes the source file. TTC/OTC files activate
as a single unit: activating any face registers all indexed faces and loads the
collection resource once, and deactivating any face releases the entire
collection. The library marks collection faces so this behavior is clear.
TTC/OTC collection-face preview is not yet available. Collections, tags, and
their font assignments are stored locally in app settings, not in the font database.
FontMaster-managed fonts remain registered and available after the app closes
or Windows restarts. Their activation state is saved in the local database and
shown as active when FontMaster is reopened. Deactivate fonts explicitly from
the app when they are no longer needed. Favorite fonts are saved locally and
can be filtered and activated as a group.
The Google Fonts catalog connects to Google Fonts and the Google Fonts GitHub
repository when the catalog is opened or a family is activated for the first
time. Downloaded font files and licenses remain in the app's local Google Fonts
folder when deactivated, so the family can be reactivated without downloading
again. Activated faces remain installed after FontMaster closes and can be
deactivated explicitly from the app.
Adobe auto-activation is not implemented: discovering Adobe applications does
not inspect open documents, and missing-font detection still requires an Adobe
integration. Automatic updates remain unavailable until a signed update feed
is configured.

## Development setup

On Windows 10/11, install Node.js (LTS), Rust (stable), the Microsoft C++ Build
Tools, and the WebView2 runtime. From this directory run:

```powershell
npm install
npm install-scripts approve esbuild
npm run tauri dev
```

Create a production build with `npm run tauri build`.

## Data location

The SQLite database is stored in the per-user Tauri application data directory.
Native app behavior preferences are saved beside it in `app-behavior.json`.
The library stores paths and metadata, not copies of source fonts. Copies made
for per-user activation are stored in `%LOCALAPPDATA%\Microsoft\Windows\Fonts`
and removed only when deactivated and no longer referenced by another active
face.

## Design and roadmap

See [docs/architecture.md](docs/architecture.md) for the architecture, data
model, decisions, limitations, and staged implementation roadmap.

## Code Signing Policy
Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## License & Brand Notice
RUSUM FONTS is licensed under the **GNU General Public License v3.0 (GPL-3.0)**.
The **Rusum Studio** name, logo (`رُسُومْ`), and brand identity assets remain the exclusive trademark of Rusum Studio (https://rusumstudio.com).
